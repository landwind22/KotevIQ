//! The bid pack: the one file a release makes, and the only way a finished bid leaves the app
//! (FR-35, FR-36, ADR-0065).
//!
//! A lead may publish any file as a section. Text goes into `Bid.docx`. A Word, PDF or other file
//! travels beside it, byte for byte, because reading it as text would destroy it.

use std::io::{Cursor, Read as _, Write as _};
use std::path::Path;

use kotev_app::ports::AuditLog as _;
use kotev_domain::audit::AuditEntry;
use kotev_domain::ids::{SectionId, VersionId, WorkpackId};
use kotev_domain::org::Department;
use kotev_domain::state::TenderState;
use kotev_domain::tender::{Approval, NonEmptyText, OutputFile, OutputKind, Sha256Hex, TenderStatus};
use kotev_domain::time::UtcMillis;
use kotev_store::{StoredReleaseFile, StoredSuggestion};
use kotev_worker_client::{DocxInsertion, DocxParagraph, DocxRun};
use serde::Serialize;
use sha2::{Digest as _, Sha256};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

use crate::app::App;
use crate::error::{CommandError, ErrorCode};
use crate::files::write_atomically;
use crate::reminders::department_words;

const INVALID: CommandError = CommandError::new(ErrorCode::Invalid);
const CORRUPT: CommandError = CommandError::new(ErrorCode::Corrupt);
const NOT_ALLOWED: CommandError = CommandError::new(ErrorCode::NotAllowed);
const NOT_FOUND: CommandError = CommandError::new(ErrorCode::NotFound);
const UNAVAILABLE: CommandError = CommandError::new(ErrorCode::Unavailable);

/// A longer text travels as a file of its own. The worker takes requests of at most 4 MiB, and one
/// long draft must not stop a release.
pub(crate) const MAX_INLINE_TEXT: usize = 128 * 1024;
const MAX_TITLE_CHARS: usize = 80;

/// What a published draft holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum DraftContent {
    Text(String),
    /// Not plain text, with the extension that opens it.
    File(&'static str),
}

impl DraftContent {
    pub(crate) fn of(bytes: &[u8]) -> Self {
        if let Some(extension) = file_extension(bytes) {
            return Self::File(extension);
        }
        if let Some(text) = utf16_text(bytes) {
            return Self::Text(text);
        }
        match std::str::from_utf8(bytes) {
            Ok(text) if !text.contains('\0') => Self::Text(text.trim_start_matches('\u{feff}').to_owned()),
            // Text in an older encoding still opens as a text file.
            _ if !bytes.contains(&0) => Self::File("txt"),
            _ => Self::File("bin"),
        }
    }

    pub(crate) fn extension(&self) -> &'static str {
        match self {
            Self::Text(_) => "txt",
            Self::File(extension) => extension,
        }
    }
}

/// The latest published draft of one section.
pub(crate) struct LatestDraft {
    pub(crate) section_id: SectionId,
    pub(crate) version_id: VersionId,
    pub(crate) department: Department,
    seq: u32,
    /// None when the draft has not reached this PC.
    pub(crate) bytes: Option<Vec<u8>>,
}

/// The published drafts of a tender, read as text where they are text.
pub(crate) struct DraftTexts {
    pub(crate) texts: Vec<String>,
    /// The sections whose draft is a file that the core cannot read.
    pub(crate) unread: Vec<Department>,
}

fn file_extension(bytes: &[u8]) -> Option<&'static str> {
    const STARTS: [(&[u8], &str); 5] =
        [(b"%PDF", "pdf"), (b"{\\rtf", "rtf"), (b"\x89PNG", "png"), (b"\xff\xd8\xff", "jpg"), (b"PK\x05\x06", "zip")];
    if bytes.starts_with(b"PK\x03\x04") {
        return Some(office_extension(bytes));
    }
    if bytes.starts_with(b"\xd0\xcf\x11\xe0\xa1\xb1\x1a\xe1") {
        return Some(old_office_extension(bytes));
    }
    STARTS.iter().find(|(start, _)| bytes.starts_with(start)).map(|(_, extension)| *extension)
}

/// `.docx`, `.xlsx` and `.pptx` files are all zip files, and Office refuses one with the wrong name.
fn office_extension(bytes: &[u8]) -> &'static str {
    let Ok(archive) = ZipArchive::new(Cursor::new(bytes)) else { return "zip" };
    let has = |part: &str| archive.index_for_name(part).is_some();
    if has("word/document.xml") {
        if has("word/vbaProject.bin") { "docm" } else { "docx" }
    } else if has("xl/workbook.bin") {
        "xlsb"
    } else if has("xl/workbook.xml") {
        if has("xl/vbaProject.bin") { "xlsm" } else { "xlsx" }
    } else if has("ppt/presentation.xml") {
        if has("ppt/vbaProject.bin") { "pptm" } else { "pptx" }
    } else {
        "zip"
    }
}

/// The formats before 2007 name their main stream in UTF-16.
fn old_office_extension(bytes: &[u8]) -> &'static str {
    let holds = |name: &str| {
        let wide: Vec<u8> = name.encode_utf16().flat_map(u16::to_le_bytes).collect();
        bytes.windows(wide.len()).any(|window| window == wide)
    };
    if holds("WordDocument") {
        "doc"
    } else if holds("Workbook") {
        "xls"
    } else if holds("PowerPoint Document") {
        "ppt"
    } else {
        "bin"
    }
}

/// Text that Notepad saved as "Unicode".
fn utf16_text(bytes: &[u8]) -> Option<String> {
    let decode = |body: &[u8], unit: fn([u8; 2]) -> u16| {
        let (pairs, rest) = body.as_chunks::<2>();
        if rest.is_empty() {
            String::from_utf16(&pairs.iter().map(|p| unit(*p)).collect::<Vec<_>>()).ok()
        } else {
            None
        }
    };
    let text = match bytes {
        [0xff, 0xfe, body @ ..] => decode(body, u16::from_le_bytes),
        [0xfe, 0xff, body @ ..] => decode(body, u16::from_be_bytes),
        _ => None,
    }?;
    (!text.contains('\0')).then_some(text)
}

/// The bid pack of the latest release, as Final Polish shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct BidPackView {
    pub file_name: String,
    pub size_bytes: u32,
    /// Sections that travel as files of their own beside the bid document.
    pub section_files: u32,
    pub released_at: UtcMillis,
}

/// A bid pack that was written to the place the Authority chose. The path stays in Rust (C-19).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct BidPackSavedView {
    pub file_name: String,
}

/// A bid pack before it is stored, with what the signed approval says about it.
pub(crate) struct BidPack {
    pub(crate) bytes: Vec<u8>,
    pub(crate) outputs: Vec<OutputFile>,
}

/// The approval whose bid pack still stands. A release that a section owner sent back does not count.
pub(crate) fn standing_approval(state: &TenderState) -> Option<&Approval> {
    let status = state.tender.as_ref()?.status;
    let stands = matches!(status, TenderStatus::Approved | TenderStatus::Submitted | TenderStatus::Closed);
    state.approvals.last().filter(|_| stands)
}

pub(crate) fn pack_file_name(title: &str, round: u32) -> String {
    file_name_from(title, &format!("round {round}"))
}

/// The name of a zip file about a tender. Windows refuses some characters that a title can hold.
pub(crate) fn file_name_from(title: &str, what: &str) -> String {
    let clean: String = title
        .chars()
        .map(|c| if c.is_control() || r#"<>:"/\|?*"#.contains(c) { ' ' } else { c })
        .take(MAX_TITLE_CHARS)
        .collect();
    let clean = clean.split_whitespace().collect::<Vec<_>>().join(" ");
    let clean = clean.trim_matches('.').trim();
    format!("{} - {what}.zip", if clean.is_empty() { "Bid" } else { clean })
}

pub(crate) fn sha256_of(bytes: &[u8]) -> Result<Sha256Hex, CommandError> {
    Sha256Hex::parse(&hex::encode(Sha256::digest(bytes))).map_err(|_| INVALID)
}

pub(crate) fn plain(text: String) -> DocxParagraph {
    DocxParagraph { runs: vec![DocxRun { text, inserted: None }] }
}

/// Every part is stored as it is: Word and PDF files are compressed already.
pub(crate) fn zip_of(parts: &[(String, Vec<u8>)]) -> Result<Vec<u8>, CommandError> {
    let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
    let options = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
    for (name, bytes) in parts {
        writer.start_file(name.as_str(), options).map_err(|_| INVALID)?;
        writer.write_all(bytes).map_err(|_| INVALID)?;
    }
    Ok(writer.finish().map_err(|_| INVALID)?.into_inner())
}

/// Whether the stored file holds exactly the files that the signed approval names.
fn matches_approval(file: &StoredReleaseFile, approval: &Approval) -> Result<bool, CommandError> {
    let mut found = Vec::new();
    if file.format == "zip" {
        let mut archive = ZipArchive::new(Cursor::new(&file.content)).map_err(|_| CORRUPT)?;
        for index in 0..archive.len() {
            let mut bytes = Vec::new();
            archive.by_index(index).map_err(|_| CORRUPT)?.read_to_end(&mut bytes).map_err(|_| CORRUPT)?;
            found.push(sha256_of(&bytes)?);
        }
    } else {
        found.push(sha256_of(&file.content)?);
    }
    Ok(found.iter().eq(approval.outputs.iter().map(|output| &output.sha256)))
}

impl App {
    /// The latest published draft of each section, in the order of the departments.
    pub(crate) fn latest_drafts(
        &self,
        tender_id: WorkpackId,
        state: &TenderState,
    ) -> Result<Vec<LatestDraft>, CommandError> {
        let mut drafts = Vec::new();
        for section in state.sections.values() {
            let Some(version) = section.versions.last() else { continue };
            let bytes = self.section_draft(tender_id, version.version_id)?;
            let (section_id, version_id, department) = (section.section_id, version.version_id, section.department);
            drafts.push(LatestDraft { section_id, version_id, department, seq: version.seq, bytes });
        }
        drafts.sort_by_key(|draft| draft.department);
        Ok(drafts)
    }

    pub(crate) fn draft_texts(&self, tender_id: WorkpackId, state: &TenderState) -> Result<DraftTexts, CommandError> {
        let mut read = DraftTexts { texts: Vec::new(), unread: Vec::new() };
        for LatestDraft { version_id, department, bytes, .. } in self.latest_drafts(tender_id, state)? {
            match bytes.as_deref().and_then(|b| self.extract_draft_text(tender_id, version_id, b)) {
                Some(text) if text.trim().is_empty() => {}
                Some(text) => read.texts.push(text),
                None => read.unread.push(department),
            }
        }
        Ok(read)
    }

    /// Puts the accepted insertions and the latest draft of each section into one bid pack. A draft
    /// that has not reached this PC stops the release, because the bid would go out without it.
    pub(crate) fn assemble_bid_pack(
        &self,
        tender_id: WorkpackId,
        state: &TenderState,
        title: &str,
        round: u32,
        accepted: &[StoredSuggestion],
    ) -> Result<BidPack, CommandError> {
        let at = jiff::Timestamp::from_millisecond(self.clock.now().get()).map_err(|_| INVALID)?.to_string();
        let mut paragraphs = vec![plain(format!("{title} — Final Polish Release (Round {round})"))];
        for item in accepted {
            paragraphs.push(DocxParagraph {
                runs: vec![
                    DocxRun { text: format!("[{}] ", item.anchor), inserted: None },
                    DocxRun {
                        text: item.text.to_string(),
                        inserted: Some(DocxInsertion { author: "Authority".to_owned(), at: at.clone() }),
                    },
                ],
            });
        }
        let mut files = Vec::new();
        for LatestDraft { department, seq, bytes, .. } in self.latest_drafts(tender_id, state)? {
            let name = department_words(department).replace('/', "-");
            let bytes = bytes.ok_or(UNAVAILABLE)?;
            match DraftContent::of(&bytes) {
                DraftContent::Text(text) if text.trim().is_empty() => {}
                DraftContent::Text(text) if text.len() <= MAX_INLINE_TEXT => {
                    paragraphs.extend([plain(name), plain(text)]);
                }
                content => {
                    let path = format!("Sections/{name} - version {seq}.{}", content.extension());
                    paragraphs.push(plain(format!("{name}: {path}")));
                    files.push((path, bytes));
                }
            }
        }
        let (kind, document) = match self.worker_client() {
            Some(worker) => (OutputKind::TrackedDocx, ("Bid.docx".to_owned(), worker.build_docx(&paragraphs)?.bytes)),
            None => (OutputKind::ChangeLog, ("Bid.txt".to_owned(), text_of(&paragraphs).into_bytes())),
        };
        let parts: Vec<_> = std::iter::once(document).chain(files).collect();
        let kinds = std::iter::once(kind).chain(std::iter::repeat(OutputKind::Attachment));
        let outputs = parts
            .iter()
            .zip(kinds)
            .map(|((_, bytes), kind)| Ok(OutputFile { kind, sha256: sha256_of(bytes)? }))
            .collect::<Result<_, CommandError>>()?;
        Ok(BidPack { bytes: zip_of(&parts)?, outputs })
    }

    pub(crate) fn store_bid_pack(
        &self,
        tender_id: WorkpackId,
        title: &str,
        round: u32,
        pack: BidPack,
    ) -> Result<(), CommandError> {
        self.store.save_release_file(&StoredReleaseFile {
            tender_id,
            round,
            format: "zip".to_owned(),
            filename: pack_file_name(title, round),
            sha256: sha256_of(&pack.bytes)?.as_str().to_owned(),
            content: pack.bytes,
            created_at: self.clock.now(),
        })?;
        Ok(())
    }

    /// The bid pack of the release that stands, when this PC holds it. Only the PC that released
    /// the bid does.
    pub(crate) fn bid_pack_view(
        &self,
        tender_id: WorkpackId,
        state: &TenderState,
    ) -> Result<Option<BidPackView>, CommandError> {
        let Some(approval) = standing_approval(state) else { return Ok(None) };
        let Some((file_name, size)) = self.store.release_file_name_and_size(tender_id, approval.round)? else {
            return Ok(None);
        };
        Ok(Some(BidPackView {
            file_name,
            size_bytes: u32::try_from(size).map_err(|_| INVALID)?,
            section_files: u32::try_from(approval.outputs.len().saturating_sub(1)).map_err(|_| INVALID)?,
            released_at: approval.approved_at,
        }))
    }

    /// The name the save dialog starts with. Refuses before a dialog opens when there is nothing to save.
    pub fn bid_pack_file_name(&self, tender_id: WorkpackId) -> Result<String, CommandError> {
        if !self.actor()?.is_authority() {
            return Err(NOT_ALLOWED);
        }
        let (_, state) = self.tender(tender_id)?;
        Ok(self.bid_pack_view(tender_id, &state)?.ok_or(NOT_FOUND)?.file_name)
    }

    /// Writes the released bid to a file the Authority chose, and records it in the audit log
    /// (FR-35, FR-36, FR-73).
    pub fn save_bid_pack(&self, tender_id: WorkpackId, to: &Path) -> Result<BidPackSavedView, CommandError> {
        let actor = self.actor()?;
        if !actor.is_authority() {
            return Err(NOT_ALLOWED);
        }
        let (_, state) = self.tender(tender_id)?;
        let approval = standing_approval(&state).ok_or(NOT_FOUND)?;
        let file = self.store.release_file(tender_id, approval.round)?.ok_or(NOT_FOUND)?;
        if !matches_approval(&file, approval)? {
            return Err(CORRUPT);
        }
        let name = to.file_name().ok_or(INVALID)?;
        let folder = to.parent().ok_or(INVALID)?.canonicalize().map_err(|_| UNAVAILABLE)?;
        write_atomically(&folder.join(name), &file.content).map_err(|_| UNAVAILABLE)?;
        self.store.append(AuditEntry {
            ts: self.clock.now(),
            actor_key_id: actor.key_id,
            event_type: NonEmptyText::new("BidPackSaved").map_err(|_| INVALID)?,
            object_id: Some(tender_id.to_string()),
            payload_hash: Sha256Hex::parse(&file.sha256).map_err(|_| CORRUPT)?,
        })?;
        Ok(BidPackSavedView { file_name: name.to_string_lossy().into_owned() })
    }
}

/// The bid document when this PC has no worker to build a Word file.
pub(crate) fn text_of(paragraphs: &[DocxParagraph]) -> String {
    let lines = paragraphs.iter().map(|p| p.runs.iter().map(|run| run.text.as_str()).collect::<String>());
    lines.collect::<Vec<_>>().join("\n\n")
}

#[cfg(test)]
#[allow(clippy::unwrap_used, reason = "a panic in a test is a failed assertion")]
mod tests {
    use kotev_testkit::fixtures::{id, ts};

    use super::*;

    fn office(parts: &[&str]) -> Vec<u8> {
        zip_of(&parts.iter().map(|part| ((*part).to_owned(), Vec::new())).collect::<Vec<_>>()).unwrap()
    }

    fn old_office(stream: &str) -> Vec<u8> {
        let name = stream.encode_utf16().flat_map(u16::to_le_bytes);
        b"\xd0\xcf\x11\xe0\xa1\xb1\x1a\xe1".iter().copied().chain(name).collect()
    }

    #[test]
    fn a_draft_is_named_after_what_it_holds() {
        let named = [
            (office(&["[Content_Types].xml", "word/document.xml"]), "docx"),
            (office(&["word/document.xml", "word/vbaProject.bin"]), "docm"),
            (office(&["xl/workbook.xml"]), "xlsx"),
            (office(&["xl/workbook.xml", "xl/vbaProject.bin"]), "xlsm"),
            (office(&["xl/workbook.bin"]), "xlsb"),
            (office(&["ppt/presentation.xml"]), "pptx"),
            (office(&["ppt/presentation.xml", "ppt/vbaProject.bin"]), "pptm"),
            (office(&["photos/site.jpg"]), "zip"),
            (b"PK\x03\x04 cut short".to_vec(), "zip"),
            (old_office("WordDocument"), "doc"),
            (old_office("Workbook"), "xls"),
            (old_office("PowerPoint Document"), "ppt"),
            (old_office("Mail"), "bin"),
            (b"%PDF-1.7".to_vec(), "pdf"),
            (b"{\\rtf1 text}".to_vec(), "rtf"),
            (b"r\xe9sum\xe9 in an older encoding".to_vec(), "txt"),
            (b"\x01\x00\x02".to_vec(), "bin"),
        ];
        for (bytes, extension) in named {
            assert_eq!(DraftContent::of(&bytes), DraftContent::File(extension));
        }
    }

    #[test]
    fn plain_text_is_read_with_and_without_a_byte_order_mark() {
        let utf16: Vec<u8> =
            [0xff, 0xfe].into_iter().chain("Plan é".encode_utf16().flat_map(u16::to_le_bytes)).collect();
        for bytes in ["Plan é".as_bytes(), "\u{feff}Plan é".as_bytes(), &utf16] {
            assert_eq!(DraftContent::of(bytes), DraftContent::Text("Plan é".to_owned()));
        }
        assert_eq!(DraftContent::of(b"").extension(), "txt");
    }

    #[test]
    fn a_file_name_holds_no_character_that_windows_refuses() {
        assert_eq!(pack_file_name("Lot 2: A/B \"North\"\n?", 3), "Lot 2 A B North - round 3.zip");
        assert_eq!(pack_file_name("../..", 1), "Bid - round 1.zip");
        assert_eq!(pack_file_name(&"x".repeat(500), 1).len(), MAX_TITLE_CHARS + " - round 1.zip".len());
    }

    #[test]
    fn a_stored_file_that_the_signed_approval_does_not_name_is_not_handed_out() {
        let parts = [("Bid.docx".to_owned(), b"bid".to_vec()), ("Sections/HSE.pdf".to_owned(), b"hse".to_vec())];
        let content = zip_of(&parts).unwrap();
        let output = |bytes: &[u8]| OutputFile { kind: OutputKind::Attachment, sha256: sha256_of(bytes).unwrap() };
        let mut approval = Approval {
            approval_id: id(1),
            round: 1,
            approved_by: id(9),
            imported_at: ts("2027-02-01T09:00:00Z"),
            approved_at: ts("2027-02-01T10:00:00Z"),
            change_count: 0,
            acknowledged_gaps: std::collections::BTreeSet::new(),
            outputs: vec![output(b"bid"), output(b"hse")],
            reviews: std::collections::BTreeMap::new(),
            insertions: Vec::new(),
            inserted_in: std::collections::BTreeMap::new(),
        };
        let mut file = StoredReleaseFile {
            tender_id: WorkpackId::from_bytes([2; 32]),
            round: 1,
            format: "zip".to_owned(),
            filename: "bid.zip".to_owned(),
            sha256: String::new(),
            content,
            created_at: ts("2027-02-01T10:00:00Z"),
        };
        assert!(matches_approval(&file, &approval).unwrap());
        approval.outputs.truncate(1);
        assert!(!matches_approval(&file, &approval).unwrap());
        // A release from before the bid pack is one plain file.
        "docx".clone_into(&mut file.format);
        file.content = b"bid".to_vec();
        assert!(matches_approval(&file, &approval).unwrap());
        file.content = b"other".to_vec();
        assert!(!matches_approval(&file, &approval).unwrap());
    }
}
