//! Real `App`s on real stores in temporary folders, one per key holder, sharing a Work Pack
//! folder. Only the clock, the IDs, the randomness and the secret store are fixed, so a run is
//! repeatable to the byte.
#![allow(dead_code, unreachable_pub, reason = "each test file uses a different part of this scaffolding")]

use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex};

use kotev_app::ports::{Clock, ParsedDocument, ParsedPage};
use kotev_crypto::directory::{DeviceStatus, Directory, DirectoryEntry};
use kotev_crypto::enrolment::RePin;
use kotev_crypto::entropy::SeededEntropy;
use kotev_crypto::recovery::{RecoveryKey, RecoveryShare};
use kotev_crypto::{SigningKey, VerifyingKey};
use kotev_desktop::offers::OffersView;
use kotev_desktop::secrets::{MemorySecretStore, SecretName, SecretStore as _};
use kotev_desktop::{App, CommandError, Config, Platform};
use kotev_domain::event::{
    DeadlineConfirmed, DocumentAdded, EventBody, ManifestEntry, ManifestPublished, RequirementOverridden, SectionSeed,
    TenderCreated,
};
use kotev_domain::ids::{DeviceId, DocId, KeyId, ReqId, SectionId, SuggestionId, Uuid7, VersionId, WorkpackId};
use kotev_domain::org::{Department, Package, Role};
use kotev_domain::suggestion::{Checks, Origin, Suggestion, SuggestionSource};
use kotev_domain::tender::{
    DocKind, NonEmptyText, PageNo, ReadabilityReport, Requirement, RequirementStatus, Score, Sha256Hex,
};
use kotev_domain::time::{Deadline, UtcMillis};
use kotev_licensing::{Library, LibrarySource, sign_library};
use kotev_store::{NewChunk, SourceFile};
use kotev_testkit::fakes::{ManualClock, SeqIds};
use kotev_testkit::fixtures::{date, evidence, id, sha, text, ts, tz};
use tempfile::TempDir;

/// A clock that does one thing the next time that somebody asks it for the time. So a test can put something in the
/// middle of a command.
pub struct NextTime {
    now: UtcMillis,
    then: Mutex<Option<Box<dyn FnOnce() + Send>>>,
}

impl NextTime {
    pub fn at(now: &str) -> Arc<Self> {
        Arc::new(Self { now: ts(now), then: Mutex::new(None) })
    }

    pub fn then(&self, does: impl FnOnce() + Send + 'static) {
        *self.then.lock().unwrap() = Some(Box::new(does));
    }

    pub fn is_done(&self) -> bool {
        self.then.lock().unwrap().is_none()
    }
}

impl Clock for NextTime {
    fn now(&self) -> UtcMillis {
        let then = self.then.lock().unwrap().take();
        if let Some(does) = then {
            does();
        }
        self.now
    }
}

/// The app of this PC, started again with a clock that can do something in the middle of a command.
pub fn started_with(pc: &Pc, clock: &Arc<NextTime>) -> Arc<App> {
    Arc::new(App::open(&pc.config(), Platform { clock: clock.clone(), ..pc.platform() }).unwrap())
}

/// One key holder's PC. Dropping the `App` and opening it again is a restart: the folder,
/// the secret store, the clock and the ID counter carry over, as they do on a real PC.
pub struct Pc {
    pub app: Option<std::sync::Arc<App>>,
    pub key_id: KeyId,
    pub role: Role,
    pub data_dir: PathBuf,
    pub workpack_dir: PathBuf,
    pub secrets: Arc<MemorySecretStore>,
    clock: Arc<ManualClock>,
    ids: Arc<SeqIds>,
    entropy: Arc<SeededEntropy>,
}

impl Pc {
    pub fn new(root: &Path, name: &str, key_id: KeyId, role: Role, workpack_dir: &Path, n: u64) -> Self {
        let mut pc = Self {
            app: None,
            key_id,
            role,
            data_dir: root.join(name),
            workpack_dir: workpack_dir.to_path_buf(),
            secrets: Arc::new(MemorySecretStore::default()),
            clock: Arc::new(ManualClock::at(ts("2027-02-01T08:00:00Z"))),
            ids: Arc::new(SeqIds::from(1_000_000 * n)),
            entropy: Arc::new(SeededEntropy::new(n)),
        };
        pc.restart();
        pc
    }

    pub fn platform(&self) -> Platform {
        Platform {
            secrets: self.secrets.clone(),
            clock: self.clock.clone(),
            ids: self.ids.clone(),
            entropy: self.entropy.clone(),
            time_zone: tz("Africa/Lagos"),
        }
    }

    pub fn config(&self) -> Config {
        Config { data_dir: self.data_dir.clone(), workpack_dir: self.workpack_dir.clone() }
    }

    /// Closes the app, as quitting it does, and starts it again on the same folder.
    pub fn restart(&mut self) {
        self.app = None;
        self.app = Some(std::sync::Arc::new(App::open(&self.config(), self.platform()).unwrap()));
    }

    /// Restarts the app pointed at another Work Pack folder, as an unmounted share would be.
    pub fn restart_with_workpack_dir(&mut self, dir: &Path) {
        self.workpack_dir = dir.to_path_buf();
        self.restart();
    }

    pub fn app(&self) -> &App {
        self.app.as_ref().unwrap()
    }

    pub fn app_arc(&self) -> std::sync::Arc<App> {
        self.app.as_ref().unwrap().clone()
    }

    pub fn set_clock(&self, now: UtcMillis) {
        self.clock.set(now);
    }

    /// A second connection to this PC's store, for a state that an earlier version left behind.
    pub fn store(&self) -> kotev_store::Store {
        let key = self.secrets.load(SecretName::StoreKey).unwrap().unwrap();
        let key: [u8; 32] = key.as_slice().try_into().unwrap();
        kotev_store::Store::open(&self.data_dir.join("kotev.db"), &key, Arc::new(kotev_testkit::fakes::FakeDigest))
            .unwrap()
    }

    /// Makes this PC a copy of `other` under this PC's own identity, as a thief does with a
    /// stolen PC.
    pub fn become_a_copy_of(&mut self, other: &mut Pc) {
        self.app = None;
        other.app = None;
        std::fs::remove_dir_all(&self.data_dir).unwrap();
        copy_dir(&other.data_dir, &self.data_dir);
        let store_key = other.secrets.load(SecretName::StoreKey).unwrap().unwrap();
        self.secrets.store(SecretName::StoreKey, &store_key).unwrap();
        self.restart();
        other.restart();
    }
}

/// Copies a data folder. Close its app first: Windows refuses to read the locked `kotev.lock`.
pub fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap().map(Result::unwrap) {
        let target = to.join(entry.file_name());
        if entry.path().is_dir() {
            copy_dir(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), target).unwrap();
        }
    }
}

/// The organisation: the Authority, the Bid Manager and two department leads, each on their
/// own PC, all on one shared Work Pack folder.
pub struct Team {
    pub root: TempDir,
    pub workpack_dir: PathBuf,
    pub authority: Pc,
    pub bid_manager: Pc,
    pub hse_lead: Pc,
    pub finance_lead: Pc,
    pub directory: Vec<u8>,
    pub listed: Directory,
    /// The printed recovery kit: any two of its shares rebuild the organisation's recovery key.
    pub kit: [RecoveryShare; 3],
}

pub const RECOVERY_SEED: u64 = 99;

pub const HSE_SECTION: u64 = 30;
pub const FINANCE_SECTION: u64 = 31;

pub fn hse_section() -> SectionId {
    id(HSE_SECTION)
}

pub fn finance_section() -> SectionId {
    id(FINANCE_SECTION)
}

/// The tender `open_tender` opens: the name of the Bid Manager PC's creation event. The run
/// is the same every time, so its name is too, and `open_tender` checks it.
pub fn tender_id() -> WorkpackId {
    "59ff4ddfbedc312821f86819885417bc67251462c2fde60ebb783cf6c288a2e1".parse().unwrap()
}

pub fn itt() -> DocId {
    id(11)
}

impl Team {
    /// Every PC starts, the Authority signs the directory, and each team PC enrols by the code
    /// the Authority reads out (ADR-0015).
    pub fn enrolled() -> Self {
        let root = tempfile::tempdir().unwrap();
        let workpack_dir = root.path().join("workpack");
        std::fs::create_dir(&workpack_dir).unwrap();
        let pc = |name, key, role, n| Pc::new(root.path(), name, id(key), role, &workpack_dir, n);
        let authority = pc("authority", 1, Role::Authority, 1);
        let bid_manager = pc("bid-manager", 2, Role::BidManager, 2);
        let hse_lead = pc("hse-lead", 3, Role::DepartmentLead, 3);
        let finance_lead = pc("finance-lead", 4, Role::DepartmentLead, 4);
        let recovery = RecoveryKey::generate(&SeededEntropy::new(RECOVERY_SEED)).unwrap();
        let kit = recovery.split(&SeededEntropy::new(98)).unwrap();
        let listed = Directory {
            org_id: id(5),
            serial: 1,
            recovery_public: recovery.public().unwrap(),
            recovery_change: None,
            earlier_recovery_changes: Vec::new(),
            earlier_attested: None,
            devices: [&authority, &bid_manager, &hse_lead, &finance_lead]
                .iter()
                .map(|pc| DirectoryEntry {
                    device: pc.app().device_public().unwrap(),
                    key_id: pc.key_id,
                    role: pc.role,
                    status: DeviceStatus::Active,
                })
                .collect(),
        };
        let directory = authority.app().sign_directory(&listed, kotev_domain::org::Package::Core).unwrap();
        let code = authority.app().fingerprint_code().unwrap();
        for pc in [&bid_manager, &hse_lead, &finance_lead] {
            pc.app().enrol(&directory, &code, RePin::Refuse).unwrap();
        }
        Self { root, workpack_dir, authority, bid_manager, hse_lead, finance_lead, directory, listed, kit }
    }

    pub fn pcs(&self) -> [&Pc; 4] {
        [&self.authority, &self.bid_manager, &self.hse_lead, &self.finance_lead]
    }

    pub fn pcs_mut(&mut self) -> [&mut Pc; 4] {
        [&mut self.authority, &mut self.bid_manager, &mut self.hse_lead, &mut self.finance_lead]
    }

    pub fn set_clocks(&self, at: &str) {
        for pc in self.pcs() {
            pc.set_clock(ts(at));
        }
    }

    /// Every PC syncs twice, in a fixed order, so what any PC pushed reaches all the others.
    /// Asserts nothing was refused.
    pub fn sync_all(&self) {
        for pc in self.pcs().into_iter().chain(self.pcs()) {
            let report = pc.app().sync().unwrap();
            assert!(!report.raises_n_17() && !report.offline, "{report:?}");
        }
    }
}

pub fn sign_next(signer: &App, listed: &mut Directory) -> Vec<u8> {
    listed.serial += 1;
    signer.sign_directory(listed, Package::Core).unwrap()
}

/// The parsed invitation to tender: two pages of clauses for HSE and for Finance.
/// The Authority lost its PC, and lists a new one with the recovery kit.
pub fn replace_the_authority(team: &mut Team, old_directory: &[u8]) -> Pc {
    let lost = team.authority.app().device_id();
    let successor =
        Pc::new(team.root.path(), "successor", team.authority.key_id, Role::Authority, &team.workpack_dir, 5);
    successor.set_clock(ts("2027-02-01T10:30:00Z"));
    for entry in &mut team.listed.devices {
        if entry.device.device_id == lost {
            entry.status = DeviceStatus::Inactive;
        }
    }
    team.listed.devices.push(DirectoryEntry {
        device: successor.app().device_public().unwrap(),
        key_id: successor.key_id,
        role: Role::Authority,
        status: DeviceStatus::Active,
    });
    let signed = sign_next(successor.app(), &mut team.listed);
    let code = successor.app().fingerprint_code().unwrap();
    for pc in [&team.bid_manager, &team.hse_lead, &team.finance_lead] {
        pc.app().enrol(&signed, &code, RePin::Confirmed).unwrap();
    }
    let old_code = team.authority.app().fingerprint_code().unwrap();
    let app = successor.app();
    // The window syncs as it opens, before anyone types a share.
    app.sync().unwrap();
    assert!(
        app.recover_keys(tender_id(), old_directory, &code, &team.kit[0], &team.kit[2]).is_err(),
        "the old directory is checked against the code of the old key"
    );
    let recovered = app.recover_keys(tender_id(), old_directory, &old_code, &team.kit[0], &team.kit[2]).unwrap();
    assert!(recovered.epochs.starts_with(&[1]) && recovered.refused.is_empty(), "{recovered:?}");
    app.sync().unwrap();
    successor
}

pub fn itt_pages() -> ParsedDocument {
    let page = |n: u32, heading: &str, text: &str| ParsedPage {
        number: PageNo::new(n).unwrap(),
        text: text.to_owned(),
        heading_path: vec![heading.to_owned()],
        ocr_used: false,
        ocr_confidence: None,
        page_kind: kotev_app::ports::PageKind::Native,
        blocks: Vec::new(),
    };
    ParsedDocument {
        sha256: sha(11),
        pages: vec![
            page(
                1,
                "6 Health, Safety and Environment",
                "6.1 The bidder shall hold a valid ISO 45001 certificate, or the bid will be disqualified.\n\
                 6.2 The bidder shall submit a project HSE plan covering emergency response.\n\
                 6.3 The bidder shall state lost time injury statistics for the last five years.",
            ),
            page(
                2,
                "8 Commercial",
                "8.1 The bidder shall submit a bid security of two percent of the tender price, or the bid will \
                 be rejected.\n\
                 8.2 The bidder shall quote all prices in Nigerian naira.",
            ),
        ],
        margins: String::new(),
        ocr_provenance: None,
    }
}

/// The scripted tender, with `sequencer`, the Authority's PC, closing its batches.
pub fn tender(sequencer: DeviceId) -> TenderCreated {
    TenderCreated {
        org_id: id(5),
        title: text("Gas Pipeline EPC, Lot 2"),
        buyer: Some("National Energy Authority".into()),
        reference_no: Some("NEA/2027/014".into()),
        jurisdiction: Some("NG".into()),
        sequencer,
        sections: vec![
            SectionSeed { section_id: hse_section(), department: Department::Hse, owner_key_id: id(3) },
            SectionSeed { section_id: finance_section(), department: Department::Finance, owner_key_id: id(4) },
        ],
    }
}

pub fn deadline() -> Deadline {
    Deadline { at: ts("2027-03-10T15:00:00Z"), tz: tz("Africa/Lagos") }
}

/// The Bid Manager opens the Work Pack, adds the tender document and publishes the
/// extraction; the Authority confirms the deadline. Every PC syncs after each step.
pub fn open_tender(team: &Team) -> WorkpackId {
    team.set_clocks("2027-02-01T09:00:00Z");
    let bm = team.bid_manager.app();
    let workpack_id = bm.open_work_pack(tender(team.authority.app().device_id())).unwrap();
    assert_eq!(workpack_id, tender_id(), "the scripted tender's name");
    let pages = itt_pages();
    bm.execute(
        workpack_id,
        EventBody::DocumentAdded(DocumentAdded {
            doc_id: itt(),
            file_name: text("ITT Volume 1.pdf"),
            sha256: pages.sha256.clone(),
            pages: Some(2),
            kind: DocKind::Main,
            readability: ReadabilityReport::default(),
        }),
    )
    .unwrap();
    bm.extract_requirements(workpack_id, itt(), &pages).unwrap();
    team.sync_all();
    team.set_clocks("2027-02-01T10:00:00Z");
    team.authority
        .app()
        .execute(
            workpack_id,
            EventBody::DeadlineConfirmed(DeadlineConfirmed {
                deadline: deadline(),
                submission_method: text("electronicSubmission"),
            }),
        )
        .unwrap();
    team.sync_all();
    workpack_id
}

/// The requirements of a section as the owner's PC holds them, in ID order.
pub fn requirements_of(pc: &Pc, section: SectionId) -> Vec<Requirement> {
    pc.app()
        .my_section(tender_id(), None)
        .unwrap()
        .requirements
        .into_iter()
        .filter(|r| r.section_id == section)
        .collect()
}

/// The pass/fail requirement of a section.
pub fn gate(pc: &Pc, section: SectionId) -> ReqId {
    requirements_of(pc, section).iter().find(|r| r.pass_fail).unwrap().req_id
}

/// The owner marks the section publishable, publishes a version and its manifest. Every
/// requirement listed in `met` is met with evidence; the others are partly met.
pub fn answer(pc: &Pc, workpack_id: WorkpackId, section: SectionId, draft: &str, met: &[ReqId]) -> VersionId {
    let app = pc.app();
    app.set_section_publishable(section, true).unwrap();
    let version_id = app.publish_version(workpack_id, section, draft.as_bytes()).unwrap();
    let entries = requirements_of(pc, section)
        .iter()
        .zip(1u8..)
        .map(|(req, n)| {
            if met.contains(&req.req_id) {
                ManifestEntry { req_id: req.req_id, status: RequirementStatus::Met, evidence: vec![evidence(n, None)] }
            } else {
                ManifestEntry { req_id: req.req_id, status: RequirementStatus::PartlyMet, evidence: Vec::new() }
            }
        })
        .collect();
    app.execute(workpack_id, EventBody::ManifestPublished(ManifestPublished { version_id, entries })).unwrap();
    version_id
}

/// The files inside the bid pack that this PC keeps for a release, in their order.
pub fn pack_parts(bytes: &[u8]) -> Vec<(String, Vec<u8>)> {
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
    (0..archive.len())
        .map(|index| {
            let mut part = archive.by_index(index).unwrap();
            let mut bytes = Vec::new();
            part.read_to_end(&mut bytes).unwrap();
            (part.name().unwrap().into_owned(), bytes)
        })
        .collect()
}

/// The markup of a Word document. Python reads it, because the app itself never unpacks one.
pub fn docx_text(bytes: &[u8]) -> String {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("release.docx");
    std::fs::write(&path, bytes).unwrap();
    let output = ["python3", "python"]
        .into_iter()
        .find_map(|candidate| {
            Command::new(candidate)
                .args([
                    "-c",
                    "import sys, zipfile; sys.stdout.buffer.write(zipfile.ZipFile(sys.argv[1]).read('word/document.xml'))",
                    path.to_str().unwrap(),
                ])
                .output()
                .ok()
                .filter(|out| out.status.success())
        })
        .unwrap();
    String::from_utf8(output.stdout).unwrap()
}

/// The text of the bid document in the first release.
pub fn released_text(app: &App, wp: WorkpackId) -> String {
    released_text_of(app, wp, 1)
}

pub fn released_text_of(app: &App, wp: WorkpackId, round: u32) -> String {
    let stored = app.release_file(wp, round).unwrap().unwrap();
    let (name, bytes) = pack_parts(&stored.content).remove(0);
    if name == "Bid.docx" { docx_text(&bytes) } else { String::from_utf8(bytes).unwrap() }
}

/// The Authority marks every requirement that counts as met, so the bid may be released.
pub fn make_ready(team: &Team, wp: WorkpackId) {
    let authority = team.authority.app();
    let desk = authority.authority_desk(wp).unwrap();
    for line in desk.readiness.sections.iter().flat_map(|s| &s.lines).filter(|line| line.score != Score::Full) {
        let body = RequirementOverridden {
            req_id: line.req_id,
            status: RequirementStatus::Met,
            reason: text("Verified against signed original on file"),
        };
        authority.execute(wp, EventBody::RequirementOverridden(body)).unwrap();
    }
}

/// A text for the ISO 45001 clause that passed the checks and waits for the Authority.
pub fn propose_text(authority: &Pc, wp: WorkpackId, req_id: ReqId, suggestion_id: SuggestionId, words: &str) {
    let mut suggestion = Suggestion::propose(
        suggestion_id,
        req_id,
        1,
        text(words),
        text("Clause 6.1"),
        Origin::OwnRecord,
        vec![SuggestionSource {
            source_ref: indexed_certificate(authority),
            page: Some(PageNo::MIN),
            doc_date: Some(date("2027-02-01")),
            stale: false,
            title: Some(text("iso-45001.txt")),
            passage: Some(text("Certificate HS-4471")),
            offered_by: None,
        }],
    );
    suggestion
        .record_checks(Checks { freshness: true, confidentiality: true, consistency: true, coverage: true })
        .unwrap();
    authority.app().save_suggestion(wp, &suggestion).unwrap();
}

/// Indexes a folder with these files on one PC.
pub fn index_files(pc: &Pc, folder: &Path, files: &[(&str, &str)]) {
    std::fs::create_dir_all(folder).unwrap();
    for (name, content) in files {
        std::fs::write(folder.join(name), content).unwrap();
    }
    pc.app().save_heritage_folder_view(folder.to_str().unwrap(), true).unwrap();
    pc.app().run_heritage_index_view().unwrap();
}

/// The Bid Manager searches the own files for these words and offers the best passage for a requirement.
pub fn offer(team: &Team, wp: WorkpackId, req_id: ReqId, words: &str) -> Result<OffersView, CommandError> {
    let bid_manager = team.bid_manager.app();
    let found = bid_manager.heritage_search(wp, words).unwrap();
    let hit = &found.hits[0];
    let note = Some(text("The latest certificate"));
    bid_manager.offer_passage(wp, req_id, &hit.content_hash, &hit.passage_hash, note)
}

/// The certificate in this PC's index, as a suggestion cites it.
pub fn indexed_certificate(pc: &Pc) -> NonEmptyText {
    let file = SourceFile {
        file_id: id(990),
        folder_id: id(991),
        path: Path::new("/past-bids/ISO-45001-2027-Certificate.pdf"),
        sha256: &Sha256Hex::parse(&"45".repeat(32)).unwrap(),
        size: 1,
        modified_at: ts("2027-02-01T08:00:00Z"),
        margins: "",
    };
    let passage = NewChunk {
        page: Some(PageNo::MIN),
        heading_path: &[],
        text: "ISO 45001",
        goes_on: false,
        ocr_used: false,
        ocr_confidence: None,
        embedding: None,
    };
    pc.app().index_local_file(&file, &[passage]).unwrap();
    NonEmptyText::new(&id::<Uuid7>(990).to_string()).unwrap()
}

pub fn library_source(name: &str, jurisdiction: Option<&str>, text: &str) -> LibrarySource {
    LibrarySource {
        name: name.to_owned(),
        licence: "CC-BY-4.0".to_owned(),
        redistribution: "allowed with attribution".to_owned(),
        jurisdiction: jurisdiction.map(str::to_owned),
        effective_date: jurisdiction.map(|_| "2025-07-01".parse().unwrap()),
        text: text.to_owned(),
    }
}

/// A library file from the vendor on the disk of a PC, and the key that the app checks it with.
pub fn library_file(folder: &Path, version: u32, sources: Vec<LibrarySource>) -> (PathBuf, VerifyingKey) {
    let vendor = SigningKey::generate(&SeededEntropy::new(94)).unwrap();
    let path = folder.join(format!("library-{version}.json"));
    std::fs::write(&path, sign_library(&Library { version, sources }, &vendor).unwrap()).unwrap();
    (path, vendor.verifying_key())
}
