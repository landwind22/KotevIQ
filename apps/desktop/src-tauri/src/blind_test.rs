//! The blind test of a released bid (FR-100, ADR-0094): one pack for each of two evaluators, and the sheet that comes
//! back. A pack holds the bid as the leads wrote it and as it went out. Only this PC knows which is which.

use std::fs::File;
use std::io::Read as _;
use std::path::Path;
use std::sync::PoisonError;

use kotev_app::ports::AuditLog as _;
use kotev_domain::ids::WorkpackId;
use kotev_domain::org::Department;
use kotev_domain::readiness::{Criterion, ScoreLine, TenderReadiness};
use kotev_domain::state::TenderState;
use kotev_domain::suggestion::Insertion;
use kotev_domain::tender::{Approval, Requirement, Score, TenderStatus};
use kotev_readiness::blind::{self, SheetProblem, SheetRow, SheetWords};
use kotev_store::{BlindPack, BlindScore};
use kotev_worker_client::{DocxParagraph, MAX_DOCX_PARAGRAPHS};
use serde::Serialize;

use crate::app::App;
use crate::bid_pack::{
    BidPackSavedView, DraftContent, LatestDraft, MAX_INLINE_TEXT, file_name_from, plain, standing_approval, text_of,
    zip_of,
};
use crate::error::{CommandError, ErrorCode};
use crate::files::write_atomically;
use crate::lead_passage::DraftParts;
use crate::reminders::department_words;

const INVALID: CommandError = CommandError::new(ErrorCode::Invalid);
const NOT_ALLOWED: CommandError = CommandError::new(ErrorCode::NotAllowed);
const NOT_FOUND: CommandError = CommandError::new(ErrorCode::NotFound);
const REFUSED: CommandError = CommandError::new(ErrorCode::Refused);
const UNAVAILABLE: CommandError = CommandError::new(ErrorCode::Unavailable);

/// A clause has at most 2,000 characters of four bytes, and an evaluator can write beside it.
const MAX_BYTES_OF_A_LINE: u64 = 20 << 10;
/// What a sheet can hold besides its lines.
const MAX_BYTES_BESIDE_THE_LINES: u64 = 4 << 20;
/// The letters and digits that nobody takes for another one.
const CODE_LETTERS: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";

/// The language of the evaluators. The two versions keep the language of the bid.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PackLanguage {
    En,
    Fr,
}

struct PackWords {
    sheet: SheetWords,
    sheet_file: &'static str,
    read_me_file: &'static str,
    read_me: &'static str,
    versions: [&'static str; 2],
    page: &'static str,
}

const EN: PackWords = PackWords {
    sheet: SheetWords {
        title: "KotevIQ blind test",
        how: "Give each version 0, 1 or 2 for each requirement: 0 = no answer, 1 = a part of the answer, 2 = the whole answer.",
        columns: [
            "No.",
            "Clause",
            "Requirement",
            "First version",
            "Second version",
            "Notes (the app does not read them)",
        ],
        separator: ',',
    },
    sheet_file: "Score sheet.csv",
    read_me_file: "Read me first.txt",
    read_me: include_str!("blind_test/read-me.en.txt"),
    versions: ["1 First version", "2 Second version"],
    page: "page",
};

const FR: PackWords = PackWords {
    sheet: SheetWords {
        title: "Test à l’aveugle KotevIQ",
        how: "Donnez à chaque version 0, 1 ou 2 pour chaque exigence : 0 = aucune réponse, 1 = une partie de la réponse, 2 = la réponse entière.",
        columns: [
            "N°",
            "Clause",
            "Exigence",
            "Première version",
            "Deuxième version",
            "Notes (l’application ne les lit pas)",
        ],
        separator: ';',
    },
    sheet_file: "Feuille de notes.csv",
    read_me_file: "A lire en premier.txt",
    read_me: include_str!("blind_test/read-me.fr.txt"),
    versions: ["1 Première version", "2 Deuxième version"],
    page: "page",
};

impl PackLanguage {
    const fn words(self) -> &'static PackWords {
        match self {
            Self::En => &EN,
            Self::Fr => &FR,
        }
    }
}

/// Whether the tender can be tested.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum BlindTestState {
    NotReleased,
    /// Final Polish answered no line of the score sheet, so both versions would get the same marks.
    Unchanged,
    Ready,
}

/// Where the blind test of the latest release stands.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct BlindTestView {
    pub state: BlindTestState,
    /// Set with the first pack, before anybody can know a score.
    pub agreed_gap_bp: Option<u16>,
    /// The evaluators whose sheet was read in.
    pub scored: Vec<u8>,
    /// Whether a sheet of this tender can come back, also from a round before this one.
    pub has_packs: bool,
}

/// What one evaluator found, beside what the Compliance Rail said on the day of the release.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct BlindScoreView {
    pub tender_id: WorkpackId,
    pub title: String,
    pub round: u32,
    pub evaluator: u8,
    pub original_bp: u16,
    pub polished_bp: u16,
    pub rail_bp: u16,
    pub agreed_gap_bp: u16,
    pub is_within_gap: bool,
    pub no_answer_found: u32,
}

impl From<BlindScore> for BlindScoreView {
    fn from(score: BlindScore) -> Self {
        Self {
            is_within_gap: score.rail_bp.abs_diff(score.polished_bp) <= score.agreed_gap_bp,
            tender_id: score.tender_id,
            title: score.title,
            round: score.round,
            evaluator: score.evaluator,
            original_bp: score.original_bp,
            polished_bp: score.polished_bp,
            rail_bp: score.rail_bp,
            agreed_gap_bp: score.agreed_gap_bp,
            no_answer_found: score.no_answer_found,
        }
    }
}

/// What the app made of a sheet that came back.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "outcome", rename_all = "snake_case")]
pub enum BlindSheetView {
    Recorded {
        evaluator: u8,
    },
    /// It belongs to another tender, or it is no score sheet.
    NotOurs,
    /// These lines lack a 0, 1 or 2.
    Unfinished {
        rows: Vec<u32>,
    },
}

/// The release that went out or can. A bid that was closed before it was handed in may have been sent back first, and
/// its drafts are then not the released ones.
fn released(state: &TenderState) -> Option<&Approval> {
    let tender = state.tender.as_ref()?;
    standing_approval(state).filter(|_| tender.status != TenderStatus::Closed || tender.submitted_at.is_some())
}

/// The requirements of a pack in the order of the bid: section by section, and then as the tender has them.
fn in_bid_order(state: &TenderState, mut criteria: Vec<Criterion>) -> Vec<Criterion> {
    criteria.sort_by_cached_key(|criterion| {
        let requirement = state.requirements.get(&criterion.req_id);
        let department = requirement.and_then(|r| state.sections.get(&r.section_id)).map(|s| s.department);
        (department, requirement.map(|r| (r.doc_id, r.page)), criterion.req_id)
    });
    criteria
}

fn sheet_row(requirement: &Requirement, page: &str) -> SheetRow {
    let page = format!("{page} {}", requirement.page);
    SheetRow {
        place: requirement.clause_ref.iter().cloned().chain([page]).collect::<Vec<_>>().join(", "),
        quote: requirement.quote.to_string(),
    }
}

/// A file inside the pack: its name and its bytes.
type Part = (String, Vec<u8>);

/// Whether the line `at` begins a paragraph. A lead can break a sentence over several lines, and a text between those
/// would show which version is which.
fn begins_a_paragraph(lines: &[&str], at: usize) -> bool {
    let ends_a_sentence = |line: &str| {
        let end = line.trim_end_matches(|c: char| c.is_whitespace() || "\"'”’»)]".contains(c));
        end.is_empty() || end.ends_with(['.', '!', '?'])
    };
    // "6.2 The plan", and not "45.5 tonnes".
    let opens_a_clause = |line: &str| {
        let (number, rest) = line.trim().split_once(char::is_whitespace).unwrap_or_default();
        let parts: Vec<&str> = number.trim_end_matches(['.', ')']).split('.').collect();
        let is_number = |part: &&str| !part.is_empty() && part.chars().all(|c| c.is_ascii_digit());
        number.contains(['.', ')']) && parts.iter().all(is_number) && rest.trim_start().starts_with(char::is_uppercase)
    };
    let before = at.checked_sub(1).and_then(|at| lines.get(at));
    before.is_none_or(|before| ends_a_sentence(before)) || lines.get(at).is_some_and(|line| opens_a_clause(line))
}

/// The lines of a text, each as a paragraph of its own.
fn by_line(text: &str) -> impl Iterator<Item = DocxParagraph> {
    text.lines().filter(|line| !line.trim().is_empty()).map(|line| plain(line.trim_end().to_owned()))
}

/// One section of the bid, with what Final Polish put in it.
struct Section<'a> {
    department: Department,
    name: String,
    /// The text of the lead, or the path of a file that travels beside both versions.
    draft: Result<String, String>,
    insertions: Vec<(&'a Insertion, Option<&'a Requirement>)>,
}

impl Section<'_> {
    /// The paragraphs of the section. An inserted text stands behind the part that is closest to its clause, and looks
    /// like the rest, so that nobody can tell who wrote it.
    fn paragraphs(&self, is_polished: bool) -> Vec<DocxParagraph> {
        let insertions = if is_polished { self.insertions.as_slice() } else { &[] };
        let mut paragraphs = vec![plain(self.name.clone())];
        let text = match &self.draft {
            Ok(text) => text,
            Err(path) => {
                paragraphs.push(plain(path.clone()));
                ""
            }
        };
        let parts = DraftParts::of(text);
        let lines: Vec<&str> = text.lines().collect();
        let place = |requirement: Option<&Requirement>| {
            let behind = requirement.and_then(|r| parts.line_behind(r.clause_ref.as_deref(), r.quote.as_str()))?;
            (behind..lines.len()).find(|at| begins_a_paragraph(&lines, *at))
        };
        let placed: Vec<_> = insertions.iter().map(|(made, requirement)| (place(*requirement), made)).collect();
        let inserted = |at: Option<usize>| {
            let here = placed.iter().filter(move |(place, _)| *place == at);
            here.flat_map(|(_, made)| by_line(made.text.as_str()))
        };
        for (at, line) in lines.iter().enumerate() {
            paragraphs.extend(inserted(Some(at)));
            paragraphs.extend(by_line(line));
        }
        paragraphs.extend(inserted(None));
        paragraphs
    }
}

impl App {
    pub(crate) fn blind_test_view(
        &self,
        tender_id: WorkpackId,
        state: &TenderState,
    ) -> Result<BlindTestView, CommandError> {
        let packs = self.store.blind_packs(tender_id)?;
        let now = match released(state) {
            Some(approval) => blind_test_state(approval, &self.history(tender_id)?.readiness(self.clock.now())),
            None => BlindTestState::NotReleased,
        };
        let mut view =
            BlindTestView { state: now, agreed_gap_bp: None, scored: Vec::new(), has_packs: !packs.is_empty() };
        if let Some(approval) = released(state).filter(|_| view.state == BlindTestState::Ready) {
            let of_this_round = |s: &&BlindScore| (s.tender_id, s.round) == (tender_id, approval.round);
            view.agreed_gap_bp = packs.iter().find(|pack| pack.round == approval.round).map(|pack| pack.agreed_gap_bp);
            view.scored = self.store.blind_scores()?.iter().filter(of_this_round).map(|s| s.evaluator).collect();
        }
        Ok(view)
    }

    /// A tender whose release evaluators can score, and the score that the Compliance Rail gave that release. Both come from
    /// one look at the history: an owner can send the release back at any moment, and the score is another one then.
    fn testable(&self, tender_id: WorkpackId) -> Result<(TenderState, TenderReadiness), CommandError> {
        self.tender(tender_id)?;
        let history = self.history(tender_id)?;
        let rail = history.readiness(self.clock.now());
        let is_ready = |approval| blind_test_state(approval, &rail) == BlindTestState::Ready;
        if released(&history.state).is_some_and(is_ready) { Ok((history.state, rail)) } else { Err(REFUSED) }
    }

    /// The name that the save dialog starts with. Refuses before a dialog opens when there is nothing to test.
    pub fn blind_pack_file_name(&self, tender_id: WorkpackId, evaluator: u8) -> Result<String, CommandError> {
        if !self.actor()?.is_authority() {
            return Err(NOT_ALLOWED);
        }
        let (state, _) = self.testable(tender_id)?;
        let title = &state.tender.as_ref().ok_or(NOT_FOUND)?.title;
        Ok(file_name_from(title.as_str(), &format!("evaluator {evaluator}")))
    }

    /// Writes the pack of one evaluator (1 or 2) to a file that the Authority chose. Both packs of a release are drawn
    /// together: the evaluators read in opposite order, and the agreed gap is fixed before anybody can know a score.
    pub fn save_blind_pack(
        &self,
        tender_id: WorkpackId,
        evaluator: u8,
        agreed_gap_bp: u16,
        language: PackLanguage,
        to: &Path,
    ) -> Result<BidPackSavedView, CommandError> {
        if !self.actor()?.is_authority() {
            return Err(NOT_ALLOWED);
        }
        if !(1..=2).contains(&evaluator) || !(1..=10_000).contains(&agreed_gap_bp) {
            return Err(INVALID);
        }
        let (state, rail) = self.testable(tender_id)?;
        let approval = released(&state).ok_or(REFUSED)?;
        let (sections, files) = sections_of(&state, approval, self.latest_drafts(tender_id, &state)?)?;
        let _turn = self.blind_draw.lock().unwrap_or_else(PoisonError::into_inner);
        let mut packs = self.store.blind_packs(tender_id)?;
        packs.retain(|pack| pack.round == approval.round);
        let drawn =
            if packs.is_empty() { Some(self.draw_blind_packs(&state, approval, &rail, agreed_gap_bp)?) } else { None };
        let pack = packs.iter().chain(drawn.iter().flatten()).find(|pack| pack.evaluator == evaluator);
        let pack = pack.ok_or(NOT_FOUND)?;

        let words = language.words();
        let title = state.tender.as_ref().ok_or(NOT_FOUND)?.title.as_str();
        let version = |is_polished: bool| {
            let mut paragraphs = vec![plain(title.to_owned())];
            paragraphs.extend(sections.iter().flat_map(|section| section.paragraphs(is_polished)));
            paragraphs
        };
        let mut parts = vec![(words.read_me_file.to_owned(), words.read_me.replace('\n', "\r\n").into_bytes())];
        let versions = [pack.polished_first, !pack.polished_first].map(version);
        // Both versions are the same kind of file, or the kind would tell them apart.
        let fits = versions.iter().all(|paragraphs| paragraphs.len() <= MAX_DOCX_PARAGRAPHS);
        for (name, paragraphs) in words.versions.into_iter().zip(&versions) {
            parts.push(match self.worker_client().filter(|_| fits) {
                Some(worker) => (format!("{name}.docx"), worker.build_docx(paragraphs)?.bytes),
                None => (format!("{name}.txt"), text_of(paragraphs).into_bytes()),
            });
        }
        let rows: Vec<SheetRow> = pack
            .criteria
            .iter()
            .map(|criterion| Ok(sheet_row(state.requirements.get(&criterion.req_id).ok_or(REFUSED)?, words.page)))
            .collect::<Result<_, CommandError>>()?;
        let sheet = blind::write_sheet(&pack.code, &words.sheet, &rows);
        parts.push((words.sheet_file.to_owned(), sheet.into_bytes()));
        parts.extend(files);

        let bytes = zip_of(&parts)?;
        let name = to.file_name().ok_or(INVALID)?;
        let folder = to.parent().ok_or(INVALID)?.canonicalize().map_err(|_| UNAVAILABLE)?;
        let entry = self.entry_over("BlindPackMade", &tender_id.to_string(), &bytes)?;
        // The draw is kept first, because nobody could read the sheet of a pack that this PC does not know.
        if let Some(drawn) = &drawn {
            self.store.keep_blind_packs(drawn)?;
        }
        // The log comes before the file, so that no pack leaves without an entry.
        let logged = self.store.append(entry);
        let file = folder.join(name);
        // A save can fail after its last step, and the pack is out then.
        let is_out = || std::fs::read(&file).is_ok_and(|held| held == bytes);
        if logged.is_err() || (write_atomically(&file, &bytes).is_err() && !is_out()) {
            // A draw counts from its first pack on. Without one, the agreed difference stays open.
            if drawn.is_some() {
                self.store.forget_blind_packs(tender_id, approval.round)?;
            }
            return Err(UNAVAILABLE);
        }
        Ok(BidPackSavedView { file_name: name.to_string_lossy().into_owned() })
    }

    /// Draws the packs of both evaluators, and keeps nothing yet.
    fn draw_blind_packs(
        &self,
        state: &TenderState,
        approval: &Approval,
        rail: &TenderReadiness,
        agreed_gap_bp: u16,
    ) -> Result<[BlindPack; 2], CommandError> {
        let tender_id = state.tender.as_ref().ok_or(NOT_FOUND)?.tender_id;
        let lines = rail.sections.iter().flat_map(|section| &section.lines);
        let criteria = lines
            .map(|line| Criterion {
                req_id: line.req_id,
                weight: line.weight,
                counted_in_full: line.score == Score::Full,
            })
            .collect();
        let criteria = in_bid_order(state, criteria);
        let rail_bp = rail.score.all.basis_points().ok_or(REFUSED)?;
        let mut random = [0u8; 17];
        self.entropy.fill(&mut random)?;
        let [coin, codes @ ..] = random;
        let polished_first = coin & 1 == 1;
        let draw = |evaluator: u8, random: &[u8]| {
            let letters = random.iter().map(|byte| char::from(CODE_LETTERS[usize::from(byte & 31)]));
            BlindPack {
                tender_id,
                round: approval.round,
                evaluator,
                code: format!("BT-{}", letters.collect::<String>()),
                polished_first: polished_first == (evaluator == 1),
                agreed_gap_bp,
                rail_bp,
                criteria: criteria.clone(),
                made_at: self.clock.now(),
            }
        };
        Ok([draw(1, &codes[..8]), draw(2, &codes[8..])])
    }

    /// Reads a sheet that came back, and adds it up when every line has its two marks.
    pub fn read_blind_sheet(&self, tender_id: WorkpackId, path: &Path) -> Result<BlindSheetView, CommandError> {
        if !self.actor()?.is_authority() {
            return Err(NOT_ALLOWED);
        }
        let (_, state) = self.tender(tender_id)?;
        let packs = self.store.blind_packs(tender_id)?;
        let most_bytes = most_sheet_bytes(packs.iter().map(|pack| pack.criteria.len()).max().unwrap_or(0));
        let mut bytes = Vec::new();
        let file = File::open(path).map_err(|_| INVALID)?;
        file.take(most_bytes + 1).read_to_end(&mut bytes).map_err(|_| INVALID)?;
        if bytes.len() as u64 > most_bytes {
            return Ok(BlindSheetView::NotOurs);
        }
        // An older encoding spoils letters in the words of the tender, and nothing here reads those.
        let sheet = String::from_utf8_lossy(&bytes);
        let codes: Vec<&str> = packs.iter().map(|pack| pack.code.as_str()).collect();
        let code = blind::code_on_sheet(&sheet, &codes);
        let Some(pack) = packs.iter().find(|pack| Some(pack.code.as_str()) == code) else {
            return Ok(BlindSheetView::NotOurs);
        };
        let marks = match blind::read_marks(&sheet, pack.criteria.len()) {
            Ok(marks) => marks,
            Err(SheetProblem::Unfinished(rows)) => return Ok(BlindSheetView::Unfinished { rows }),
        };
        let found = blind::add_up(&pack.criteria, &marks, pack.polished_first).ok_or(INVALID)?;
        let score = BlindScore {
            tender_id,
            round: pack.round,
            evaluator: pack.evaluator,
            title: state.tender.as_ref().ok_or(NOT_FOUND)?.title.to_string(),
            original_bp: found.original_bp,
            polished_bp: found.polished_bp,
            rail_bp: pack.rail_bp,
            agreed_gap_bp: pack.agreed_gap_bp,
            no_answer_found: found.no_answer_found,
            scored_at: self.clock.now(),
        };
        self.store.record_blind_score(&score, self.entry_over("BlindSheetRead", &tender_id.to_string(), &bytes)?)?;
        Ok(BlindSheetView::Recorded { evaluator: pack.evaluator })
    }
}

/// Whether Final Polish answered a line that the evaluators score. `rail` is the score on the day of the release.
fn blind_test_state(approval: &Approval, rail: &TenderReadiness) -> BlindTestState {
    let answers = |line: &ScoreLine| approval.insertions.iter().any(|made| made.req_id == line.req_id);
    if rail.sections.iter().flat_map(|section| &section.lines).any(answers) {
        BlindTestState::Ready
    } else {
        BlindTestState::Unchanged
    }
}

/// The size of the largest sheet that this app can have written for so many clauses, with room for the evaluator's words.
fn most_sheet_bytes(clauses: usize) -> u64 {
    MAX_BYTES_BESIDE_THE_LINES + clauses as u64 * MAX_BYTES_OF_A_LINE
}

/// The sections of the released bid, and the files that both versions share.
fn sections_of<'a>(
    state: &'a TenderState,
    approval: &'a Approval,
    drafts: Vec<LatestDraft>,
) -> Result<(Vec<Section<'a>>, Vec<Part>), CommandError> {
    let insertions_of = |section_id| -> Vec<_> {
        approval.insertions_of(section_id).map(|made| (made, state.requirements.get(&made.req_id))).collect()
    };
    let (mut sections, mut files) = (Vec::new(), Vec::new());
    for LatestDraft { section_id, department, bytes, .. } in drafts {
        let bytes = bytes.ok_or(UNAVAILABLE)?;
        let name = department_words(department).to_owned();
        let draft = match DraftContent::of(&bytes) {
            DraftContent::Text(text) if text.len() <= MAX_INLINE_TEXT => Ok(text),
            content => {
                let path = format!("Sections/{}.{}", name.replace('/', "-"), content.extension());
                files.push((path.clone(), bytes));
                Err(path)
            }
        };
        sections.push(Section { department, name, draft, insertions: insertions_of(section_id) });
    }
    // A text can answer for a section that nobody drafted. The bid that went out holds it.
    let undrafted = state.sections.values().filter(|section| section.versions.is_empty());
    sections.extend(undrafted.filter_map(|section| {
        let insertions = insertions_of(section.section_id);
        let name = department_words(section.department).to_owned();
        let department = section.department;
        (!insertions.is_empty()).then(|| Section { department, name, draft: Ok(String::new()), insertions })
    }));
    sections.sort_by_key(|section| section.department);
    Ok((sections, files))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fr_100_the_largest_sheet_that_the_app_writes_can_come_back() {
        let longest = "\u{1D54F}".repeat(kotev_sectionalizer::extract::MAX_QUOTE_CHARS);
        let row = |n: usize| SheetRow { place: format!("{n}.1, page {n}"), quote: longest.clone() };
        let rows: Vec<SheetRow> = (0..700).map(row).collect();
        let sheet = blind::write_sheet("BT-00000000", &PackLanguage::Fr.words().sheet, &rows);
        assert!(sheet.len() > 4 << 20, "a limit that is the same for every tender would refuse it");
        assert!(sheet.len() as u64 <= most_sheet_bytes(rows.len()));
    }
}
