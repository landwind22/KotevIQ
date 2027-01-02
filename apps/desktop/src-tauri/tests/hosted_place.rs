//! The team's Work Pack on the hosted service, over a real socket.
#![allow(clippy::unwrap_used, clippy::expect_used, reason = "a panic in a test is a failed assertion")]

mod common;

use std::io::{ErrorKind, Read as _, Write as _};
use std::net::TcpListener;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use common::{Pc, Team, deadline, gate, hse_section, index_files, itt, itt_pages, offer, sign_next, tender};
use kotev_app::ports::{NotificationRoute, PortResult};
use kotev_crypto::directory::{DeviceStatus, DirectoryEntry};
use kotev_crypto::enrolment::RePin;
use kotev_deadline::delivery::Route;
use kotev_desktop::polish_drafts::DraftOutcome;
use kotev_desktop::reminders::{Addresses, NotificationRoutesInput};
use kotev_desktop::secrets::{SecretName, SecretStore as _};
use kotev_desktop::views::SyncEnd;
use kotev_desktop::{CommandError, ErrorCode};
use kotev_domain::event::{DeadlineConfirmed, DocumentAdded, EventBody};
use kotev_domain::ids::{DeviceId, WorkpackId};
use kotev_domain::notification::ExternalPayload;
use kotev_domain::org::Role;
use kotev_domain::tender::{Channel, DocKind, ReadabilityReport, Sha256Hex};
use kotev_testkit::fixtures::{id, sha, text, ts};
use kotev_workpack_api::{App, IndexEntry, MemoryStore, ObjectName, Put, Store, StoreError, router};
use tokio::runtime::Runtime;

#[derive(Default)]
struct CountingStore {
    inner: MemoryStore,
    gets: AtomicU64,
    puts: AtomicU64,
    fail_gets: AtomicBool,
    fail_list: AtomicBool,
    fail_decision_gets: AtomicBool,
    fail_decision_puts: AtomicBool,
    fail_puts: AtomicBool,
}

impl CountingStore {
    fn reset_counts(&self) {
        self.gets.store(0, Ordering::Relaxed);
        self.puts.store(0, Ordering::Relaxed);
    }

    fn counts(&self) -> (u64, u64) {
        (self.gets.load(Ordering::Relaxed), self.puts.load(Ordering::Relaxed))
    }
}

impl Store for CountingStore {
    fn put(&self, workpack_id: WorkpackId, name: ObjectName, bytes: &[u8], now: u64) -> Result<Put, StoreError> {
        self.puts.fetch_add(1, Ordering::Relaxed);
        if self.fail_puts.load(Ordering::Relaxed)
            || (self.fail_decision_puts.load(Ordering::Relaxed) && matches!(name, ObjectName::DecisionTrail { .. }))
        {
            return Err(StoreError(ErrorKind::TimedOut));
        }
        self.inner.put(workpack_id, name, bytes, now)
    }

    fn put_with_sha256(
        &self,
        workpack_id: WorkpackId,
        name: ObjectName,
        bytes: &[u8],
        content_sha256: &Sha256Hex,
        now: u64,
    ) -> Result<Put, StoreError> {
        self.puts.fetch_add(1, Ordering::Relaxed);
        if self.fail_puts.load(Ordering::Relaxed)
            || (self.fail_decision_puts.load(Ordering::Relaxed) && matches!(name, ObjectName::DecisionTrail { .. }))
        {
            return Err(StoreError(ErrorKind::TimedOut));
        }
        self.inner.put_with_sha256(workpack_id, name, bytes, content_sha256, now)
    }

    fn size(&self, workpack_id: WorkpackId, name: ObjectName) -> Result<Option<u64>, StoreError> {
        self.inner.size(workpack_id, name)
    }

    fn get(&self, workpack_id: WorkpackId, name: ObjectName) -> Result<Option<Vec<u8>>, StoreError> {
        self.gets.fetch_add(1, Ordering::Relaxed);
        if self.fail_gets.load(Ordering::Relaxed)
            || (self.fail_decision_gets.load(Ordering::Relaxed) && matches!(name, ObjectName::DecisionTrail { .. }))
        {
            return Err(StoreError(ErrorKind::TimedOut));
        }
        self.inner.get(workpack_id, name)
    }

    fn index(&self, workpack_id: WorkpackId, after: Option<u64>, limit: usize) -> Result<Vec<IndexEntry>, StoreError> {
        if self.fail_list.load(Ordering::Relaxed) {
            return Err(StoreError(ErrorKind::TimedOut));
        }
        self.inner.index(workpack_id, after, limit)
    }

    fn set_aside(&self, workpack_id: WorkpackId, name: ObjectName, seen: &[u8]) -> Result<(), StoreError> {
        self.inner.set_aside(workpack_id, name, seen)
    }

    fn delete(&self, workpack_id: WorkpackId) -> Result<(), StoreError> {
        self.inner.delete(workpack_id)
    }
}

/// The service with a registry file that the operator can change.
struct Service {
    registry: PathBuf,
    url: String,
    store: Arc<CountingStore>,
    now: Arc<AtomicU64>,
    /// How often the service still reads the right time. Afterwards its clock is two hours ahead.
    right_for: Arc<AtomicU64>,
    _runtime: Runtime,
}

impl Service {
    /// Starts the service and points every PC of the team at it.
    fn of(team: &mut Team) -> Self {
        Self::start(team, false)
    }

    /// Starts the service with a separate empty `workpack_dir` per PC so nothing can travel over a shared folder.
    fn of_isolated(team: &mut Team) -> Self {
        Self::start(team, true)
    }

    fn start(team: &mut Team, isolated_dirs: bool) -> Self {
        let registry = team.root.path().join("registry.json");
        std::fs::write(&registry, r#"{"devices":[],"workpacks":[]}"#).unwrap();
        let (store, now) = (Arc::new(CountingStore::default()), Arc::new(AtomicU64::new(0)));
        let right_for = Arc::new(AtomicU64::new(u64::MAX));
        let (clock, left) = (Arc::clone(&now), Arc::clone(&right_for));
        let read_clock = move || {
            let is_right = left.try_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_sub(1)).is_ok();
            clock.load(Ordering::Relaxed) + if is_right { 0 } else { 2 * 3_600_000 }
        };
        let app = App::with_registry_file(registry.clone(), store.clone(), Arc::new(read_clock)).unwrap();
        let runtime = Runtime::new().unwrap();
        let listener = runtime.block_on(tokio::net::TcpListener::bind("127.0.0.1:0")).unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        runtime.spawn(axum::serve(listener, router(app)).into_future());
        let root = team.root.path().to_path_buf();
        for (i, pc) in team.pcs_mut().into_iter().enumerate() {
            if isolated_dirs {
                let dir = root.join(format!("isolated-wp-{i}"));
                std::fs::create_dir_all(&dir).unwrap();
                pc.workpack_dir = dir;
            }
            let settings = serde_json::json!({ "workpack_dir": pc.workpack_dir, "workpack_url": url });
            std::fs::write(pc.data_dir.join("settings.json"), settings.to_string()).unwrap();
            pc.restart();
        }
        Self { registry, url, store, now, right_for, _runtime: runtime }
    }

    /// The operator lists these PCs for the tender, with the Authority's PC.
    fn list(&self, team: &Team, workpack_id: WorkpackId, team_devices: &[DeviceId]) {
        let devices: Vec<_> = team.pcs().iter().map(|pc| pc.app().device_public().unwrap()).collect();
        let registry = serde_json::json!({ "devices": devices, "workpacks": [{
            "workpack_id": workpack_id,
            "authority_device_id": team.authority.app().device_id(),
            "team_device_ids": team_devices,
        }]});
        std::fs::write(&self.registry, registry.to_string()).unwrap();
    }

    fn set_clocks(&self, team: &Team, at: &str) {
        team.set_clocks(at);
        self.now.store(u64::try_from(ts(at).get()).unwrap(), Ordering::Relaxed);
    }

    fn sealed_keys(&self, workpack_id: WorkpackId) -> Vec<ObjectName> {
        let entries = self.store.index(workpack_id, None, usize::MAX).unwrap();
        let is_key = |name: &ObjectName| matches!(name, ObjectName::KeyGrant { .. } | ObjectName::RecoveryGrant { .. });
        entries.into_iter().map(|entry| entry.name).filter(is_key).collect()
    }
}

/// One PC never joined the tender, and the service keeps its grant for it. The Authority's PC goes on asking until the
/// operator takes that PC off the tender. A sealed key that a restore of the service brings back goes at the next start.
#[test]
fn fr_88_a_deletion_leaves_no_sealed_key_of_the_tender_on_the_hosted_service() {
    let mut team = Team::enrolled();
    let service = Service::of(&mut team);
    service.set_clocks(&team, "2027-02-01T09:00:00Z");
    let [authority, bid_manager, hse, finance] = team.pcs().map(|pc| pc.app().device_id());
    let workpack_id = team.bid_manager.app().open_work_pack(tender(authority)).unwrap();
    service.list(&team, workpack_id, &[bid_manager, hse, finance]);
    team.bid_manager.app().sync().unwrap();
    team.authority.app().join_work_pack(workpack_id).unwrap();
    team.finance_lead.app().join_work_pack(workpack_id).unwrap();
    team.authority.app().record_outcome_view(workpack_id, "withdrawn", "", 3650, 0).unwrap();
    team.sync_all();
    assert_eq!(service.sealed_keys(workpack_id).len(), 5, "four PCs and the recovery kit");
    let of_the_kit = ObjectName::RecoveryGrant { epoch: 1 };
    let for_the_kit = service.store.get(workpack_id, of_the_kit).unwrap().unwrap();

    team.authority.app().request_early_shred(workpack_id, &team.kit[2], &team.kit[0]).unwrap();
    for pc in [&team.bid_manager, &team.finance_lead, &team.authority] {
        pc.app().sync().unwrap();
        assert!(!pc.app().holds_key(workpack_id, 1).unwrap(), "{:?}", pc.role);
    }
    let never_joined = ObjectName::KeyGrant { epoch: 1, device_id: hse };
    assert_eq!(service.sealed_keys(workpack_id), [never_joined], "the service keeps it for a PC that it lists");
    let looks_after_it = |pc: &common::Pc| pc.app().workpacks().unwrap().contains(&workpack_id);
    assert!(looks_after_it(&team.authority), "so the Authority's PC goes on");

    service.list(&team, workpack_id, &[bid_manager, finance]);
    team.authority.app().sync().unwrap();
    assert_eq!(service.sealed_keys(workpack_id), []);
    assert!(!looks_after_it(&team.authority));

    let now = service.now.load(Ordering::Relaxed);
    service.store.put(workpack_id, of_the_kit, &for_the_kit, now).unwrap();
    team.authority.restart();
    team.authority.app().sync().unwrap();
    assert_eq!(service.sealed_keys(workpack_id), [], "a restore of the service brought a key back");
}

fn annex() -> EventBody {
    EventBody::DocumentAdded(DocumentAdded {
        doc_id: id(7_200_009),
        file_name: text("Annex.pdf"),
        sha256: sha(99),
        pages: Some(4),
        kind: DocKind::Annex,
        readability: ReadabilityReport::default(),
    })
}

/// The service refuses a PC whose clock is too far off, so that PC gets no event of the others to compare its clock with.
/// It says that the clock is the reason, and it does not count the round as a sync.
#[test]
fn n_19_a_pc_that_the_hosted_service_refuses_for_its_clock_is_told_so() {
    let mut team = Team::enrolled();
    let service = Service::of(&mut team);
    service.set_clocks(&team, "2027-02-01T09:00:00Z");
    let [authority, bid_manager, hse, finance] = team.pcs().map(|pc| pc.app().device_id());
    let workpack_id = team.bid_manager.app().open_work_pack(tender(authority)).unwrap();
    service.list(&team, workpack_id, &[bid_manager, hse, finance]);
    team.sync_all();
    for pc in [&team.finance_lead, &team.authority] {
        pc.app().join_work_pack(workpack_id).unwrap();
    }
    let last_synced_at = team.finance_lead.app().sync_status().unwrap().last_synced_at;
    assert_eq!(last_synced_at, Some(ts("2027-02-01T09:00:00Z")));

    for wrong in ["2027-02-01T11:00:00Z", "2027-02-01T08:54:59Z"] {
        team.finance_lead.set_clock(ts(wrong));
        let synced = team.finance_lead.app().sync_workpack_view().unwrap();
        let pass = synced.sync.last_pass.unwrap();
        assert!(pass.n_19 && !pass.n_17 && pass.sync_end == SyncEnd::Stopped, "{wrong}: {pass:?}");
        assert_eq!(pass.failure.unwrap().code, ErrorCode::ClockOff, "{wrong}");
        assert!(!synced.offline && synced.sync.online, "{wrong}: the service answered");
        assert_eq!(synced.sync.last_synced_at, last_synced_at, "{wrong}: nothing came in");
    }
    team.bid_manager.set_clock(ts("2027-02-01T11:00:00Z"));
    team.bid_manager.restart();
    team.bid_manager.app().execute(workpack_id, annex()).unwrap();
    assert_eq!(team.bid_manager.app().sync_status().unwrap().unsent, 1, "a wrong clock blocks no write of a team PC");
    team.authority.set_clock(ts("2027-02-01T11:00:00Z"));
    team.authority.restart();
    let refused = team.authority.app().execute(workpack_id, annex()).map_err(CommandError::from);
    assert_eq!(refused.unwrap_err().code, ErrorCode::ClockOff, "the sequencer's PC has to pull first");

    team.hse_lead.set_clock(ts("2027-02-01T11:00:00Z"));
    let refused = team.hse_lead.app().join_work_pack(workpack_id).map_err(CommandError::from);
    assert_eq!(refused.unwrap_err().code, ErrorCode::ClockOff);

    team.finance_lead.set_clock(ts("2027-02-01T09:04:00Z"));
    let pass = team.finance_lead.app().sync_workpack_view().unwrap().sync.last_pass.unwrap();
    assert!(!pass.n_19 && pass.failure.is_none() && pass.sync_end == SyncEnd::Finished, "{pass:?}");
    team.bid_manager.set_clock(ts("2027-02-01T09:04:00Z"));
    assert_eq!(team.bid_manager.app().sync_workpack_view().unwrap().sync.unsent, 0, "and it goes out afterwards");
}

/// The service gives the list of objects, and then refuses the PC for its clock before the PC has them all.
#[test]
fn n_19_a_pull_that_the_hosted_service_cuts_short_for_the_clock_is_no_sync_and_no_failed_check() {
    let mut team = Team::enrolled();
    let service = Service::of(&mut team);
    service.set_clocks(&team, "2027-02-01T09:00:00Z");
    let [authority, bid_manager, hse, finance] = team.pcs().map(|pc| pc.app().device_id());
    let workpack_id = team.bid_manager.app().open_work_pack(tender(authority)).unwrap();
    service.list(&team, workpack_id, &[bid_manager, hse, finance]);
    team.sync_all();
    let lead = &team.finance_lead;
    lead.app().join_work_pack(workpack_id).unwrap();
    lead.app().sync().unwrap();
    service.set_clocks(&team, "2027-02-01T09:01:00Z");
    team.bid_manager.app().execute(workpack_id, annex()).unwrap();
    team.bid_manager.app().sync().unwrap();

    let (mut cut_short, mut events) = (0, 0);
    for answers in 0..50 {
        service.right_for.store(answers, Ordering::Relaxed);
        let synced = lead.app().sync_workpack_view().unwrap();
        let pass = synced.sync.last_pass.unwrap();
        events += synced.pulled_events;
        if pass.sync_end == SyncEnd::Finished {
            assert!(cut_short > 0, "no pull was cut short");
            assert_eq!(synced.sync.last_synced_at, Some(ts("2027-02-01T09:01:00Z")));
            assert!(!pass.n_19 && events == 1, "the annex came in once: {events}, {pass:?}");
            return;
        }
        assert_eq!(pass.failure.unwrap().code, ErrorCode::ClockOff, "{answers}: {pass:?}");
        assert!(pass.n_19 && !pass.n_17 && pass.sync_end == SyncEnd::Stopped, "{answers}: {pass:?}");
        assert_eq!(synced.sync.last_synced_at, Some(ts("2027-02-01T09:00:00Z")), "{answers}");
        cut_short += u32::from(synced.failed_workpacks == 0);
    }
    panic!("the sync never finished");
}

struct RecordingEmail {
    sent: Mutex<Vec<String>>,
}

impl RecordingEmail {
    fn new() -> Self {
        Self { sent: Mutex::new(Vec::new()) }
    }

    fn recipients(&self) -> Vec<String> {
        self.sent.lock().unwrap().clone()
    }
}

impl NotificationRoute for RecordingEmail {
    fn channel(&self) -> Channel {
        Channel::Email
    }

    fn send(&self, recipient: &str, _payload: &ExternalPayload) -> PortResult<String> {
        self.sent.lock().unwrap().push(recipient.to_owned());
        Ok("ok".to_owned())
    }
}

fn open_hosted_tender(team: &Team, service: &Service) -> WorkpackId {
    service.set_clocks(team, "2027-02-01T09:00:00Z");
    let [authority, bid_manager, hse, finance] = team.pcs().map(|pc| pc.app().device_id());
    let wp = team.bid_manager.app().open_work_pack(tender(authority)).unwrap();
    service.list(team, wp, &[bid_manager, hse, finance]);
    let pages = itt_pages();
    team.bid_manager
        .app()
        .execute(
            wp,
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
    team.bid_manager.app().extract_requirements(wp, itt(), &pages).unwrap();
    team.bid_manager.app().sync().unwrap();
    for pc in [&team.authority, &team.hse_lead, &team.finance_lead] {
        pc.app().join_work_pack(wp).unwrap();
    }
    team.sync_all();
    service.set_clocks(team, "2027-02-01T10:00:00Z");
    team.authority
        .app()
        .execute(
            wp,
            EventBody::DeadlineConfirmed(DeadlineConfirmed {
                deadline: deadline(),
                submission_method: text("electronicSubmission"),
            }),
        )
        .unwrap();
    team.sync_all();
    wp
}

fn stored_names(service: &Service, wp: WorkpackId) -> Vec<ObjectName> {
    service.store.index(wp, None, usize::MAX).unwrap().into_iter().map(|entry| entry.name).collect()
}

fn contains_bytes(haystack: &[u8], needle: &str) -> bool {
    haystack.windows(needle.len()).any(|window| window == needle.as_bytes())
}

#[test]
fn g_36_hosted_bid_manager_alert_address_receives_reminder_from_authority() {
    let mut team = Team::enrolled();
    let service = Service::of_isolated(&mut team);
    let wp = open_hosted_tender(&team, &service);

    team.authority
        .app()
        .save_notification_settings_view(Some("authority@example.org"), None, None, "Africa/Lagos", false)
        .unwrap();
    team.bid_manager
        .app()
        .save_notification_settings_view(Some("bid@example.org"), None, None, "Africa/Lagos", true)
        .unwrap();

    let names = stored_names(&service, wp);
    let alerts: Vec<_> = names.iter().filter(|name| matches!(name, ObjectName::AlertAddress { .. })).collect();
    assert_eq!(alerts.len(), 2, "both PCs published sealed alert addresses over HTTP: {alerts:?}");
    for name in alerts {
        let bytes = service.store.get(wp, *name).unwrap().unwrap();
        assert!(!contains_bytes(&bytes, "bid@example.org"));
        assert!(!contains_bytes(&bytes, "authority@example.org"));
    }

    let email = RecordingEmail::new();
    let routes: Vec<(Route, &dyn NotificationRoute)> = vec![(Route::Email, &email)];
    team.authority.app().deliver_due(&routes, &Addresses::new(), ts("2027-02-01T10:00:00Z")).unwrap();
    let after_first = stored_names(&service, wp).len();
    service.store.reset_counts();
    team.bid_manager.app().deliver_due(&[], &Addresses::new(), ts("2027-02-01T10:01:00Z")).unwrap();
    assert_eq!(service.store.counts(), (0, 0), "idle Bid Manager pass performs zero GETs and zero PUTs");
    assert_eq!(stored_names(&service, wp).len(), after_first, "idle pass must not spam AlertAddress objects");

    team.authority.app().deliver_due(&routes, &Addresses::new(), ts("2027-02-24T15:01:00Z")).unwrap();
    let recipients = email.recipients();
    assert!(recipients.iter().any(|r| r == "authority@example.org"), "{recipients:?}");
    assert!(recipients.iter().any(|r| r == "bid@example.org"), "{recipients:?}");
}

#[test]
fn g_36_hosted_standby_pc_takes_over_and_clearing_standby_wipes_server_credentials() {
    let mut team = Team::enrolled();
    let service = Service::of_isolated(&mut team);
    let wp = open_hosted_tender(&team, &service);
    let bm_id = team.bid_manager.app().device_id();

    team.authority
        .app()
        .save_notification_routes_view(&NotificationRoutesInput {
            smtp_host: Some("smtp.example.org".to_owned()),
            smtp_port: Some(587),
            smtp_user: Some("mailer".to_owned()),
            smtp_pass: Some("secret-smtp-pass-42".to_owned()),
            smtp_from: Some("alerts@example.org".to_owned()),
            ..Default::default()
        })
        .unwrap();
    team.authority
        .app()
        .save_notification_settings_view(Some("authority@example.org"), None, None, "Africa/Lagos", false)
        .unwrap();
    team.bid_manager
        .app()
        .save_notification_settings_view(Some("bid@example.org"), None, None, "Africa/Lagos", true)
        .unwrap();
    team.authority.app().set_standby_pc_view(Some(bm_id)).unwrap();
    let authority_email = RecordingEmail::new();
    let authority_routes: Vec<(Route, &dyn NotificationRoute)> = vec![(Route::Email, &authority_email)];
    team.authority.app().deliver_due(&authority_routes, &Addresses::new(), ts("2027-02-01T10:00:00Z")).unwrap();

    for name in stored_names(&service, wp) {
        let bytes = service.store.get(wp, name).unwrap().unwrap();
        assert!(!contains_bytes(&bytes, "secret-smtp-pass-42"));
        assert!(!contains_bytes(&bytes, "bid@example.org"));
    }

    let standby_email = RecordingEmail::new();
    let standby_routes: Vec<(Route, &dyn NotificationRoute)> = vec![(Route::Email, &standby_email)];
    team.bid_manager.app().deliver_due(&standby_routes, &Addresses::new(), ts("2027-02-01T10:01:00Z")).unwrap();
    assert_eq!(team.bid_manager.app().standby_pc_view().unwrap().device_id, Some(bm_id));
    let secret = team.bid_manager.secrets.load(SecretName::NotificationSecrets).unwrap().unwrap();
    assert!(contains_bytes(&secret, "secret-smtp-pass-42"), "standby received sealed SMTP secret over HTTP");

    let count_before_idle = stored_names(&service, wp).len();
    service.store.reset_counts();
    team.authority.app().deliver_due(&authority_routes, &Addresses::new(), ts("2027-02-01T10:02:00Z")).unwrap();
    team.bid_manager.app().deliver_due(&standby_routes, &Addresses::new(), ts("2027-02-01T10:02:00Z")).unwrap();
    assert_eq!(service.store.counts(), (0, 0), "steady-state passes perform zero GETs and zero PUTs");
    assert_eq!(stored_names(&service, wp).len(), count_before_idle, "steady-state passes upload nothing new");

    // D-14
    service.set_clocks(&team, "2027-02-24T15:01:00Z");
    team.authority.app().deliver_due(&authority_routes, &Addresses::new(), ts("2027-02-24T15:01:00Z")).unwrap();
    let authority_sent = authority_email.recipients();
    assert!(authority_sent.iter().any(|r| r == "authority@example.org"), "{authority_sent:?}");
    assert!(authority_sent.iter().any(|r| r == "bid@example.org"), "{authority_sent:?}");
    let attempts_objs: Vec<_> = stored_names(&service, wp)
        .into_iter()
        .filter(|name| matches!(name, ObjectName::ReminderAttempts { .. }))
        .collect();
    assert_eq!(attempts_objs.len(), 1);
    let attempt_bytes = service.store.get(wp, attempts_objs[0]).unwrap().unwrap();
    assert!(!contains_bytes(&attempt_bytes, "dedupe_key"));
    assert!(!contains_bytes(&attempt_bytes, "deadline"));
    assert!(!contains_bytes(&attempt_bytes, "email"));

    team.authority.restart();
    service.store.reset_counts();
    team.authority.app().deliver_due(&authority_routes, &Addresses::new(), ts("2027-02-24T15:02:00Z")).unwrap();
    let attempts_after_restart = stored_names(&service, wp)
        .into_iter()
        .filter(|name| matches!(name, ObjectName::ReminderAttempts { .. }))
        .count();
    assert_eq!(attempts_after_restart, 1, "persisted reminder-attempts-state prevents --deliver-due re-upload");
    assert_eq!(service.store.counts(), (0, 0), "post-restart idle pass performs zero GETs and zero PUTs");

    service.set_clocks(&team, "2027-02-24T15:20:00Z");
    team.bid_manager.app().deliver_due(&standby_routes, &Addresses::new(), ts("2027-02-24T15:20:00Z")).unwrap();
    assert_eq!(standby_email.recipients(), Vec::<String>::new(), "Authority already sent slot 0");

    // D-7 + 20m
    service.set_clocks(&team, "2027-03-03T15:20:00Z");
    team.bid_manager.app().deliver_due(&standby_routes, &Addresses::new(), ts("2027-03-03T15:20:00Z")).unwrap();
    let taken_over = standby_email.recipients();
    assert!(taken_over.iter().any(|r| r == "authority@example.org"), "{taken_over:?}");
    assert!(taken_over.iter().any(|r| r == "bid@example.org"), "{taken_over:?}");

    team.authority.app().set_standby_pc_view(None).unwrap();
    let remaining_deliveries: Vec<_> = stored_names(&service, wp)
        .into_iter()
        .filter(|name| matches!(name, ObjectName::StandbyDelivery { .. }))
        .collect();
    assert_eq!(remaining_deliveries, [], "clearing standby deletes server credentials");

    team.bid_manager.app().deliver_due(&standby_routes, &Addresses::new(), ts("2027-03-03T15:21:00Z")).unwrap();
    assert_eq!(team.bid_manager.app().standby_pc_view().unwrap().device_id, None);
    assert!(team.bid_manager.secrets.load(SecretName::NotificationSecrets).unwrap().is_none());
}

fn start_scripted_model(reply_json: String) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let mut stream = stream;
            let mut buf = [0u8; 4096];
            let _ = stream.read(&mut buf);
            let body = serde_json::json!({
                "choices": [{ "index": 0, "message": { "role": "assistant", "content": reply_json }, "finish_reason": "stop" }],
                "usage": { "prompt_tokens": 10, "completion_tokens": 5 },
            })
            .to_string();
            let head = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            let _ = stream.write_all(head.as_bytes());
            let _ = stream.write_all(body.as_bytes());
        }
    });
    url
}

#[test]
fn g_36_hosted_bid_manager_offered_passage_drafts_for_authority_and_respects_withdrawal() {
    let mut team = Team::enrolled();
    let service = Service::of_isolated(&mut team);
    let wp = open_hosted_tender(&team, &service);
    let req_id = gate(&team.hse_lead, hse_section());
    let cert = "Certificate of registration HS-4471. ISO 45001 occupational health and safety. Issued by Bureau Veritas on 4 August 2026, valid until 3 August 2029.";
    index_files(&team.bid_manager, &team.root.path().join("bm-files"), &[("iso-45001.txt", cert)]);

    let view = offer(&team, wp, req_id, "ISO 45001 certificate").unwrap();
    assert_eq!((view.closed, view.unsent, view.offers.len()), (None, false, 1));
    let offer_id = view.offers[0].offer_id;

    let offer_objs: Vec<_> =
        stored_names(&service, wp).into_iter().filter(|name| matches!(name, ObjectName::Offers { .. })).collect();
    assert_eq!(offer_objs.len(), 1);
    let stored_offer = service.store.get(wp, offer_objs[0]).unwrap().unwrap();
    assert!(!contains_bytes(&stored_offer, "iso-45001"));
    assert!(!contains_bytes(&stored_offer, "HS-4471"));

    assert_eq!(team.hse_lead.app().offers(wp).unwrap_err().code, ErrorCode::NotAllowed);
    team.hse_lead.app().deliver_due(&[], &Addresses::new(), ts("2027-02-01T10:05:00Z")).unwrap();
    assert_eq!(team.hse_lead.store().offers_for_tender(wp).unwrap(), []);

    let authority_view = team.authority.app().offers(wp).unwrap();
    assert_eq!(authority_view.offers.len(), 1);
    assert_eq!(authority_view.offers[0].passage.as_str(), cert);
    let reply = serde_json::json!({
        "answered": true,
        "text": "We hold ISO 45001 certificate HS-4471, issued by Bureau Veritas.",
        "sources": ["S1"],
    })
    .to_string();
    let model_url = start_scripted_model(reply);
    team.authority.app().attach_mode_a(Some(model_url), None, None, "session-key-hosted-test".to_owned());
    let drafted = team.authority.app().draft_suggestion(wp, req_id).unwrap();
    let DraftOutcome::Suggested { .. } = drafted.outcome else { panic!("{:?}", drafted.outcome) };
    let source = &drafted.polish.suggestions[0].sources[0];
    assert_eq!(
        (source.title.as_str(), source.offered_by.as_ref()),
        ("iso-45001.txt", Some(&authority_view.offers[0].by_person))
    );

    let count_before_idle = stored_names(&service, wp).len();
    service.store.reset_counts();
    team.bid_manager.app().deliver_due(&[], &Addresses::new(), ts("2027-02-01T10:06:00Z")).unwrap();
    team.authority.app().deliver_due(&[], &Addresses::new(), ts("2027-02-01T10:06:00Z")).unwrap();
    assert_eq!(service.store.counts(), (0, 0), "idle offers passes perform zero GETs and zero PUTs");
    assert_eq!(stored_names(&service, wp).len(), count_before_idle);

    service.set_clocks(&team, "2027-02-01T10:07:00Z");
    team.bid_manager.app().withdraw_offer(wp, offer_id).unwrap();
    assert_eq!(team.authority.app().offers(wp).unwrap().offers, []);
}

#[test]
fn g_36_hosted_authority_replacement_clears_old_standby_and_transient_errors_preserve_alert_timestamp() {
    let mut team = Team::enrolled();
    let service = Service::of_isolated(&mut team);
    let wp = open_hosted_tender(&team, &service);
    let bm_id = team.bid_manager.app().device_id();

    team.hse_lead
        .app()
        .save_notification_settings_view(Some("hse@example.org"), None, None, "Africa/Lagos", false)
        .unwrap();
    let alerts_before: Vec<_> =
        stored_names(&service, wp).into_iter().filter(|name| matches!(name, ObjectName::AlertAddress { .. })).collect();
    assert_eq!(alerts_before.len(), 1);
    let _ = std::fs::remove_file(team.hse_lead.data_dir.join("alert-address-state.json"));
    service.store.fail_gets.store(true, Ordering::Relaxed);
    let _ = team.hse_lead.app().deliver_due(&[], &Addresses::new(), ts("2027-02-01T10:01:00Z"));
    service.store.fail_gets.store(false, Ordering::Relaxed);
    service.store.fail_list.store(true, Ordering::Relaxed);
    let _ = team.hse_lead.app().deliver_due(&[], &Addresses::new(), ts("2027-02-01T10:02:00Z"));
    service.store.fail_list.store(false, Ordering::Relaxed);
    let alerts_after: Vec<_> =
        stored_names(&service, wp).into_iter().filter(|name| matches!(name, ObjectName::AlertAddress { .. })).collect();
    assert_eq!(alerts_after, alerts_before, "transient GET/list failures must not bump AlertAddress saved_at");

    // Restoring an older local state still bumps past max_ts on the server with zero 409 Conflict.
    let mut row = team.hse_lead.store().notification_addresses().unwrap().remove(0);
    row.updated_at = ts("2027-02-01T08:30:00Z");
    team.hse_lead.store().save_notification_address(&row).unwrap();
    let _ = std::fs::remove_file(team.hse_lead.data_dir.join("alert-address-state.json"));
    team.hse_lead.app().deliver_due(&[], &Addresses::new(), ts("2027-02-01T10:03:00Z")).unwrap();
    let alerts_restored: Vec<_> =
        stored_names(&service, wp).into_iter().filter(|name| matches!(name, ObjectName::AlertAddress { .. })).collect();
    assert_eq!(alerts_restored.len(), 2, "restored local row bumps to a new AlertAddress timestamp");

    team.authority
        .app()
        .save_notification_routes_view(&NotificationRoutesInput {
            smtp_host: Some("smtp.example.org".to_owned()),
            smtp_port: Some(587),
            smtp_user: Some("mailer".to_owned()),
            smtp_pass: Some("secret-smtp-pass-99".to_owned()),
            smtp_from: Some("alerts@example.org".to_owned()),
            ..Default::default()
        })
        .unwrap();
    team.authority.app().set_standby_pc_view(Some(bm_id)).unwrap();
    team.bid_manager.app().deliver_due(&[], &Addresses::new(), ts("2027-02-01T10:04:00Z")).unwrap();
    assert_eq!(team.bid_manager.app().standby_pc_view().unwrap().device_id, Some(bm_id));
    assert!(team.bid_manager.secrets.load(SecretName::NotificationSecrets).unwrap().is_some());

    let old_dir = team.directory.clone();
    let old_code = team.authority.app().fingerprint_code().unwrap();
    let lost = team.authority.app().device_id();
    let iso_dir = team.root.path().join("isolated-successor");
    std::fs::create_dir_all(&iso_dir).unwrap();
    let mut successor = Pc::new(team.root.path(), "successor", team.authority.key_id, Role::Authority, &iso_dir, 5);
    let settings = serde_json::json!({ "workpack_dir": successor.workpack_dir, "workpack_url": service.url });
    std::fs::write(successor.data_dir.join("settings.json"), settings.to_string()).unwrap();
    successor.restart();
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
    let devices: Vec<_> =
        team.pcs().into_iter().chain([&successor]).map(|pc| pc.app().device_public().unwrap()).collect();
    let registry = serde_json::json!({ "devices": devices, "workpacks": [{
        "workpack_id": wp,
        "authority_device_id": successor.app().device_id(),
        "team_device_ids": [bm_id, team.hse_lead.app().device_id(), team.finance_lead.app().device_id()],
        "former_device_ids": [lost],
    }]});
    std::fs::write(&service.registry, registry.to_string()).unwrap();
    service.set_clocks(&team, "2027-02-01T10:35:00Z");
    successor.set_clock(ts("2027-02-01T10:35:00Z"));
    successor.app().sync().unwrap();
    let recovered = successor.app().recover_keys(wp, &old_dir, &old_code, &team.kit[0], &team.kit[2]).unwrap();
    assert!(recovered.epochs.starts_with(&[1]) && recovered.refused.is_empty(), "{recovered:?}");
    successor.app().sync().unwrap();
    successor.app().join_work_pack(wp).unwrap();
    successor.app().deliver_due(&[], &Addresses::new(), ts("2027-02-01T10:35:00Z")).unwrap();
    team.bid_manager.app().deliver_due(&[], &Addresses::new(), ts("2027-02-01T10:36:00Z")).unwrap();
    assert_eq!(team.bid_manager.app().standby_pc_view().unwrap().device_id, None);
    assert!(team.bid_manager.secrets.load(SecretName::NotificationSecrets).unwrap().is_none());
    let deliveries: Vec<_> = stored_names(&service, wp)
        .into_iter()
        .filter(|name| matches!(name, ObjectName::StandbyDelivery { .. }))
        .collect();
    assert!(deliveries.is_empty(), "successor clearing standby must leave zero StandbyDelivery objects on server");
}

#[test]
fn g_36_hosted_multi_wp_standby_switch_wipes_non_member_wp_and_stays_quiet() {
    let mut team = Team::enrolled();
    let service = Service::of_isolated(&mut team);
    service.set_clocks(&team, "2027-02-01T09:00:00Z");
    let [authority_id, bm_id, hse_id, _] = team.pcs().map(|pc| pc.app().device_id());
    let wp1 = team.bid_manager.app().open_work_pack(tender(authority_id)).unwrap();
    let mut second_tender = tender(authority_id);
    second_tender.title = text("Offshore Substation EPC, Lot 3");
    second_tender.reference_no = Some("NEA/2027/099".into());
    let wp2 = team.hse_lead.app().open_work_pack(second_tender).unwrap();
    let devices: Vec<_> = team.pcs().into_iter().map(|pc| pc.app().device_public().unwrap()).collect();
    let registry = serde_json::json!({
        "devices": devices,
        "workpacks": [
            { "workpack_id": wp1, "authority_device_id": authority_id, "team_device_ids": [bm_id] },
            { "workpack_id": wp2, "authority_device_id": authority_id, "team_device_ids": [hse_id] },
        ]
    });
    std::fs::write(&service.registry, registry.to_string()).unwrap();
    team.bid_manager.app().sync().unwrap();
    team.hse_lead.app().sync().unwrap();
    team.authority.app().join_work_pack(wp1).unwrap();
    team.authority.app().join_work_pack(wp2).unwrap();
    team.sync_all();
    assert_ne!(wp1, wp2);

    service.set_clocks(&team, "2027-02-01T10:00:00Z");
    team.authority
        .app()
        .save_notification_routes_view(&NotificationRoutesInput {
            smtp_host: Some("smtp.example.org".to_owned()),
            smtp_port: Some(587),
            smtp_user: Some("mailer".to_owned()),
            smtp_pass: Some("secret-smtp-pass-multi".to_owned()),
            smtp_from: Some("alerts@example.org".to_owned()),
            ..Default::default()
        })
        .unwrap();
    team.authority.app().set_standby_pc_view(Some(hse_id)).unwrap();
    team.hse_lead.app().deliver_due(&[], &Addresses::new(), ts("2027-02-01T10:01:00Z")).unwrap();
    team.bid_manager.app().deliver_due(&[], &Addresses::new(), ts("2027-02-01T10:01:00Z")).unwrap();
    assert_eq!(team.hse_lead.app().standby_pc_view().unwrap().device_id, Some(hse_id));
    assert!(team.hse_lead.secrets.load(SecretName::NotificationSecrets).unwrap().is_some());
    assert_eq!(team.bid_manager.app().standby_pc_view().unwrap().device_id, Some(hse_id));

    service.store.reset_counts();
    team.authority.app().deliver_due(&[], &Addresses::new(), ts("2027-02-01T10:02:00Z")).unwrap();
    assert_eq!(service.store.counts(), (0, 0), "non-member wp1 must not cause StandbyPc or StandbyDelivery churn");

    service.set_clocks(&team, "2027-02-01T10:03:00Z");
    team.authority.app().set_standby_pc_view(Some(bm_id)).unwrap();
    let wp2_deliveries: Vec<_> = stored_names(&service, wp2)
        .into_iter()
        .filter(|name| matches!(name, ObjectName::StandbyDelivery { .. }))
        .collect();
    let wp1_deliveries: Vec<_> = stored_names(&service, wp1)
        .into_iter()
        .filter(|name| matches!(name, ObjectName::StandbyDelivery { .. }))
        .collect();
    assert!(wp2_deliveries.is_empty(), "switching standby away from hse must wipe hse StandbyDelivery on wp2");
    assert!(
        wp1_deliveries
            .iter()
            .any(|name| matches!(name, ObjectName::StandbyDelivery { device_id, .. } if *device_id == bm_id))
    );

    team.hse_lead.app().deliver_due(&[], &Addresses::new(), ts("2027-02-01T10:04:00Z")).unwrap();
    team.bid_manager.app().deliver_due(&[], &Addresses::new(), ts("2027-02-01T10:04:00Z")).unwrap();
    assert_eq!(team.hse_lead.app().standby_pc_view().unwrap().device_id, Some(bm_id));
    assert!(team.hse_lead.secrets.load(SecretName::NotificationSecrets).unwrap().is_none());
    assert_eq!(team.bid_manager.app().standby_pc_view().unwrap().device_id, Some(bm_id));
    assert!(team.bid_manager.secrets.load(SecretName::NotificationSecrets).unwrap().is_some());

    service.store.reset_counts();
    team.authority.app().deliver_due(&[], &Addresses::new(), ts("2027-02-01T10:05:00Z")).unwrap();
    team.bid_manager.app().deliver_due(&[], &Addresses::new(), ts("2027-02-01T10:05:00Z")).unwrap();
    team.authority.app().deliver_due(&[], &Addresses::new(), ts("2027-02-01T10:06:00Z")).unwrap();
    team.bid_manager.app().deliver_due(&[], &Addresses::new(), ts("2027-02-01T10:06:00Z")).unwrap();
    assert_eq!(service.store.counts(), (0, 0), "steady-state multi-WP standby must do zero GETs and zero PUTs");
}

#[test]
fn g_36_hosted_offers_missing_epoch_key_retries_instead_of_skipping() {
    use kotev_crypto::content_key::{ContentKey, ContentKeyId};
    use kotev_crypto::device::DeviceIdentity;
    use kotev_crypto::entropy::SeededEntropy;
    use kotev_crypto::object::seal_object_chunked;
    use kotev_crypto::team_objects::{OFFERS_SIGNATURE, OffersFile, SealedRoute};
    use kotev_crypto::vault::KeyVault as _;
    use kotev_crypto::wrap::seal_bytes;

    let mut team = Team::enrolled();
    let service = Service::of_isolated(&mut team);
    let wp = open_hosted_tender(&team, &service);
    let req_id = gate(&team.hse_lead, hse_section());
    let cert = "Certificate of registration HS-8801. ISO 45001 valid until 3 August 2029.";
    index_files(&team.bid_manager, &team.root.path().join("bm-files"), &[("iso-45001.txt", cert)]);
    offer(&team, wp, req_id, "ISO 45001 certificate").unwrap();

    let bm_id = team.bid_manager.app().device_id();
    let authority_pub = team.authority.app().device_public().unwrap();
    let stored_id = team.bid_manager.secrets.load(SecretName::DeviceIdentity).unwrap().unwrap();
    let mut key_bytes = [0u8; 64];
    key_bytes.copy_from_slice(&stored_id[16..80]);
    let bm_identity = DeviceIdentity::from_keystore_bytes(bm_id, &key_bytes);

    let entropy = SeededEntropy::new(77);
    let epoch2 = ContentKey::from_keystore_bytes(ContentKeyId { workpack_id: wp, epoch: 2 }, &[7u8; 32]);
    let mut list = team.bid_manager.store().offers_for_tender(wp).unwrap().remove(0);
    list.offers[0].title = text("epoch-two.txt");
    list.offers[0].offer_id = id(88);
    let plain = serde_json::to_vec(&serde_json::json!({ "offers": list.offers, "held": [] })).unwrap();
    let sealed_obj = seal_object_chunked(&plain, &epoch2, &entropy).unwrap().bytes;
    let written_at = ts("2027-02-01T10:10:00Z");
    let written_u64 = u64::try_from(written_at.get()).unwrap();
    let route = SealedRoute { tender_id: wp, signer_device_id: bm_id, sealed_for: authority_pub.device_id, written_at };
    let sealed = seal_bytes(&authority_pub, &route.purpose(), &sealed_obj, &entropy).unwrap();
    let signature = bm_identity.sign(&route.framed(OFFERS_SIGNATURE, sealed.as_bytes()));
    let bytes = serde_json::to_vec(&OffersFile { route, sealed, signature }).unwrap();
    service
        .store
        .put(wp, ObjectName::Offers { device_id: bm_id, written_at: written_u64 }, &bytes, written_u64)
        .unwrap();

    let before = team.authority.app().offers(wp).unwrap();
    assert!(before.offers.is_empty(), "missing epoch-2 key must neither skip nor fall through to epoch-1 offer");

    team.authority.store().store(&epoch2).unwrap();
    let after = team.authority.app().offers(wp).unwrap();
    assert_eq!(after.offers.len(), 1);
    assert_eq!(after.offers[0].title.as_str(), "epoch-two.txt");
}

fn hosted_successor(
    team: &mut Team,
    service: &Service,
    wp: WorkpackId,
    old_dir: &[u8],
    old_code: &str,
) -> (Pc, Vec<u8>, String) {
    let old_authority_id = team.authority.app().device_id();
    let [_, bm_id, hse_id, fin_id] = team.pcs().map(|pc| pc.app().device_id());
    let succ_dir = team.root.path().join("isolated-wp-successor");
    std::fs::create_dir_all(&succ_dir).unwrap();
    let mut successor =
        Pc::new(team.root.path(), "successor-hosted", team.authority.key_id, Role::Authority, &succ_dir, 9);
    std::fs::write(
        successor.data_dir.join("settings.json"),
        serde_json::json!({ "workpack_dir": succ_dir, "workpack_url": service.url }).to_string(),
    )
    .unwrap();
    successor.restart();
    successor.set_clock(ts("2027-02-01T11:02:00Z"));
    for entry in &mut team.listed.devices {
        if entry.device.device_id == old_authority_id {
            entry.status = DeviceStatus::Inactive;
        }
    }
    team.listed.devices.push(DirectoryEntry {
        device: successor.app().device_public().unwrap(),
        key_id: successor.key_id,
        role: Role::Authority,
        status: DeviceStatus::Active,
    });
    let signed_b = sign_next(successor.app(), &mut team.listed);
    let code_b = successor.app().fingerprint_code().unwrap();
    let devices: Vec<_> = team
        .pcs()
        .iter()
        .map(|pc| pc.app().device_public().unwrap())
        .chain([successor.app().device_public().unwrap()])
        .collect();
    std::fs::write(
        &service.registry,
        serde_json::json!({
            "devices": devices,
            "workpacks": [{
                "workpack_id": wp,
                "authority_device_id": successor.app().device_id(),
                "team_device_ids": [old_authority_id, bm_id, hse_id, fin_id],
            }]
        })
        .to_string(),
    )
    .unwrap();
    for pc in [&team.bid_manager, &team.hse_lead, &team.finance_lead] {
        pc.app().enrol(&signed_b, &code_b, RePin::Confirmed).unwrap();
    }
    let recovered = successor.app().recover_keys(wp, old_dir, old_code, &team.kit[0], &team.kit[2]).unwrap();
    assert!(recovered.epochs.starts_with(&[1]) && recovered.refused.is_empty(), "{recovered:?}");
    successor.app().join_work_pack(wp).unwrap();
    (successor, signed_b, code_b)
}

#[test]
fn g_38_hosted_authority_handover_transfers_decision_trail_ciphertext_only() {
    use common::{propose_text, requirements_of};
    use kotev_desktop::change_trace::TracedWhat;
    use kotev_domain::tender::NonEmptyText;

    let mut team = Team::enrolled();
    let service = Service::of_isolated(&mut team);
    let wp = open_hosted_tender(&team, &service);
    let reqs = requirements_of(&team.hse_lead, hse_section());
    let (req_rej, req_acc) = (reqs[0].req_id, reqs[1].req_id);
    let markers = [
        "Secret-Rejected-Marker-G38",
        "Secret-Rejected-Reason-G38",
        "Secret-Unreleased-Marker-G38",
        "Secret-Unreleased-Reason-G38",
    ];
    service.set_clocks(&team, "2027-02-01T11:00:00Z");
    propose_text(&team.authority, wp, req_rej, id(950), markers[0]);
    team.authority.app().decide_suggestion(wp, id(950), false, markers[1]).unwrap();
    service.set_clocks(&team, "2027-02-01T11:01:00Z");
    propose_text(&team.authority, wp, req_acc, id(951), markers[2]);
    team.authority.app().decide_suggestion(wp, id(951), true, markers[3]).unwrap();

    let old_dir = team.directory.clone();
    let old_code = team.authority.app().fingerprint_code().unwrap();
    let old_authority_id = team.authority.app().device_id();
    let (successor, signed_b, code_b) = hosted_successor(&mut team, &service, wp, &old_dir, &old_code);

    team.authority.app().hand_over_view(wp, &signed_b, &code_b).unwrap();
    let names = stored_names(&service, wp);
    let trails: Vec<_> = names
        .iter()
        .filter(|name| matches!(name, ObjectName::DecisionTrail { device_id, .. } if *device_id == old_authority_id))
        .collect();
    assert_eq!(trails.len(), 1, "expected one hosted DecisionTrail object: {names:?}");
    for name in &names {
        let bytes = service.store.get(wp, *name).unwrap().unwrap();
        for marker in markers {
            assert!(!contains_bytes(&bytes, marker), "plaintext leaked in hosted object {name}");
        }
    }

    successor.app().sync().unwrap();
    team.bid_manager.app().sync().unwrap();
    let trace_b = successor.app().change_trace(wp).unwrap();
    let got: Vec<_> = trace_b
        .changes
        .iter()
        .filter_map(|c| match &c.what {
            TracedWhat::TextDecided { decision, text, sources, .. } => {
                Some((*decision, text.as_str(), sources.is_none(), c.reason.as_ref().map(NonEmptyText::as_str)))
            }
            _ => None,
        })
        .collect();
    assert_eq!(
        got,
        [("accepted", markers[2], true, Some(markers[3])), ("rejected", markers[0], true, Some(markers[1]))]
    );
    assert_eq!(successor.app().final_polish(wp).unwrap().suggestions, []);
    assert_eq!(team.bid_manager.app().change_trace(wp).unwrap().changes, []);

    service.store.reset_counts();
    let _ = successor.app().change_trace(wp).unwrap();
    assert_eq!(service.store.counts(), (0, 0), "repeat change_trace performs zero hosted GETs/PUTs");
}

fn hosted_decided_rows(pc: &Pc, wp: WorkpackId) -> Vec<(&'static str, String)> {
    use kotev_desktop::change_trace::TracedWhat;

    pc.app()
        .change_trace(wp)
        .unwrap()
        .changes
        .into_iter()
        .filter_map(|c| match c.what {
            TracedWhat::TextDecided { decision, text, .. } => Some((decision, text.as_str().to_owned())),
            _ => None,
        })
        .collect()
}

fn set_pc_url(pc: &mut Pc, url: &str) {
    let settings = serde_json::json!({ "workpack_dir": pc.workpack_dir, "workpack_url": url });
    std::fs::write(pc.data_dir.join("settings.json"), settings.to_string()).unwrap();
    pc.restart();
}

#[test]
fn g_38_hosted_zero_decision_handover_uploads_empty_trail_and_has_zero_chatter() {
    let mut team = Team::enrolled();
    let service = Service::of_isolated(&mut team);
    let wp = open_hosted_tender(&team, &service);
    let old_dir = team.directory.clone();
    let old_code = team.authority.app().fingerprint_code().unwrap();
    let old_id = team.authority.app().device_id();
    service.set_clocks(&team, "2027-02-01T11:02:00Z");
    let (successor, signed_b, code_b) = hosted_successor(&mut team, &service, wp, &old_dir, &old_code);

    team.authority.app().hand_over_view(wp, &signed_b, &code_b).unwrap();
    let trails: Vec<_> = stored_names(&service, wp)
        .into_iter()
        .filter(|name| matches!(name, ObjectName::DecisionTrail { device_id, .. } if *device_id == old_id))
        .collect();
    assert_eq!(trails.len(), 1, "zero-decision handover still emits one sealed trail");

    successor.app().sync().unwrap();
    assert_eq!(successor.store().imported_decision_trail_count(wp, old_id).unwrap(), 1);
    assert_eq!(successor.app().change_trace(wp).unwrap().changes, []);
    service.store.reset_counts();
    let _ = successor.app().change_trace(wp).unwrap();
    assert_eq!(service.store.counts(), (0, 0), "repeat change_trace after empty trail performs zero GETs/PUTs");
}

#[test]
fn g_38_hosted_hand_over_view_preserves_trail_outbox_when_push_fails() {
    use common::{propose_text, requirements_of};

    let mut team = Team::enrolled();
    let service = Service::of_isolated(&mut team);
    let wp = open_hosted_tender(&team, &service);
    let req = requirements_of(&team.hse_lead, hse_section())[0].req_id;
    service.set_clocks(&team, "2027-02-01T11:00:00Z");
    propose_text(&team.authority, wp, req, id(960), "Offline handover text");
    team.authority.app().decide_suggestion(wp, id(960), false, "Kept across push failure").unwrap();

    let old_dir = team.directory.clone();
    let old_code = team.authority.app().fingerprint_code().unwrap();
    let (successor, signed_b, code_b) = hosted_successor(&mut team, &service, wp, &old_dir, &old_code);
    service.store.fail_puts.store(true, Ordering::Relaxed);
    team.authority.set_clock(ts("2027-02-01T11:02:00Z"));
    service.now.store(u64::try_from(ts("2027-02-01T11:02:00Z").get()).unwrap(), Ordering::Relaxed);

    let err = team.authority.app().hand_over_view(wp, &signed_b, &code_b).unwrap_err();
    assert_eq!(err.code, ErrorCode::Unavailable);
    assert_eq!(team.authority.store().pending_decision_trails(Some(wp)).unwrap().len(), 1);

    service.store.fail_puts.store(false, Ordering::Relaxed);
    team.authority.set_clock(ts("2027-02-01T11:02:05Z"));
    service.now.store(u64::try_from(ts("2027-02-01T11:02:05Z").get()).unwrap(), Ordering::Relaxed);
    team.authority.app().sync().unwrap();
    assert_eq!(team.authority.store().pending_decision_trails(Some(wp)).unwrap(), []);
    successor.app().sync().unwrap();
    assert!(hosted_decided_rows(&successor, wp).contains(&("rejected", "Offline handover text".to_owned())));
}

#[test]
fn g_38_hosted_outbox_flush_does_not_block_later_tenders_on_one_failure() {
    use kotev_store::PendingDecisionTrail;

    let mut team = Team::enrolled();
    let service = Service::of_isolated(&mut team);
    let wp_fail = open_hosted_tender(&team, &service);
    let [authority, bid_manager, hse, finance] = team.pcs().map(|pc| pc.app().device_id());
    let mut second_tender = tender(authority);
    second_tender.title = text("Second hosted tender");
    let wp_ok = team.bid_manager.app().open_work_pack(second_tender).unwrap();
    let devices: Vec<_> = team.pcs().iter().map(|pc| pc.app().device_public().unwrap()).collect();
    std::fs::write(
        &service.registry,
        serde_json::json!({
            "devices": devices,
            "workpacks": [
                {
                    "workpack_id": wp_fail,
                    "authority_device_id": authority,
                    "team_device_ids": [bid_manager, hse, finance],
                },
                {
                    "workpack_id": wp_ok,
                    "authority_device_id": authority,
                    "team_device_ids": [bid_manager, hse, finance],
                }
            ]
        })
        .to_string(),
    )
    .unwrap();
    team.bid_manager.app().sync().unwrap();
    team.authority.app().join_work_pack(wp_ok).unwrap();

    let (t1, t2) = (ts("2027-02-01T10:30:00Z"), ts("2027-02-01T10:31:00Z"));
    let recipient = team.bid_manager.app().device_id();
    team.authority
        .store()
        .keep_decision_trail_outbox(&PendingDecisionTrail {
            tender_id: wp_fail,
            recipient_id: recipient,
            written_at: t1,
            payload: b"{}".to_vec(),
        })
        .unwrap();
    let route = kotev_crypto::team_objects::SealedRoute {
        tender_id: wp_ok,
        signer_device_id: authority,
        sealed_for: recipient,
        written_at: t2,
    };
    let sealed = kotev_crypto::team_objects::encode_sealed(b"ok-bytes");
    let raw_id = team.authority.secrets.load(SecretName::DeviceIdentity).unwrap().unwrap();
    let identity =
        kotev_crypto::device::DeviceIdentity::from_keystore_bytes(authority, raw_id[16..80].try_into().unwrap());
    let sig = identity.sign(&route.framed(kotev_crypto::team_objects::DECISION_TRAIL_SIGNATURE, sealed.as_bytes()));
    let valid_payload =
        serde_json::to_vec(&kotev_crypto::team_objects::DecisionTrailFile { route, sealed, signature: sig }).unwrap();
    team.authority
        .store()
        .keep_decision_trail_outbox(&PendingDecisionTrail {
            tender_id: wp_ok,
            recipient_id: recipient,
            written_at: t2,
            payload: valid_payload,
        })
        .unwrap();

    let report = team.authority.app().sync().unwrap();
    assert!(report.failed.contains_key(&wp_fail), "HTTP 400 trail error must surface in SyncReport.failed");
    assert!(!report.failed.contains_key(&wp_ok), "{:?}", report.failed);
    assert_eq!(team.authority.store().pending_decision_trails(Some(wp_fail)).unwrap().len(), 1);
    assert_eq!(team.authority.store().pending_decision_trails(Some(wp_ok)).unwrap(), []);
    assert!(stored_names(&service, wp_ok).iter().any(|name| matches!(name, ObjectName::DecisionTrail { .. })));
}

struct HostedCluster<'a> {
    service: &'a Service,
    wp: WorkpackId,
    all_devices: &'a [kotev_crypto::DevicePublic],
}

fn hosted_register_authority(
    listed: &mut kotev_crypto::directory::Directory,
    peers: &[&Pc],
    cluster: &HostedCluster<'_>,
    from_id: DeviceId,
    to: &Pc,
) -> (Vec<u8>, String) {
    let to_id = to.app().device_id();
    let mut team_ids: Vec<DeviceId> =
        cluster.all_devices.iter().map(|d| d.device_id).filter(|id| *id != to_id).collect();
    team_ids.sort();
    for entry in &mut listed.devices {
        if entry.device.device_id == from_id {
            entry.status = DeviceStatus::Inactive;
        }
    }
    if let Some(entry) = listed.devices.iter_mut().find(|e| e.device.device_id == to_id) {
        entry.status = DeviceStatus::Active;
    } else {
        listed.devices.push(DirectoryEntry {
            device: to.app().device_public().unwrap(),
            key_id: to.key_id,
            role: Role::Authority,
            status: DeviceStatus::Active,
        });
    }
    let signed = sign_next(to.app(), listed);
    let code = to.app().fingerprint_code().unwrap();
    std::fs::write(
        &cluster.service.registry,
        serde_json::json!({
            "devices": cluster.all_devices,
            "workpacks": [{
                "workpack_id": cluster.wp,
                "authority_device_id": to_id,
                "team_device_ids": team_ids,
            }]
        })
        .to_string(),
    )
    .unwrap();
    for pc in peers {
        pc.app().enrol(&signed, &code, RePin::Confirmed).unwrap();
    }
    (signed, code)
}

fn hosted_handover_to_pc(
    listed: &mut kotev_crypto::directory::Directory,
    peers: &[&Pc],
    cluster: &HostedCluster<'_>,
    from: &Pc,
    to: &Pc,
    (server_at, from_at, to_at): (&str, &str, &str),
) {
    let (signed, code) = hosted_register_authority(listed, peers, cluster, from.app().device_id(), to);
    cluster.service.now.store(u64::try_from(ts(server_at).get()).unwrap(), Ordering::Relaxed);
    from.set_clock(ts(from_at));
    to.set_clock(ts(to_at));
    from.app().hand_over_view(cluster.wp, &signed, &code).unwrap();
    let report = to.app().sync().unwrap();
    assert!(!report.offline && report.failed.is_empty(), "{report:?}");
}

#[test]
fn g_38_hosted_multi_hop_and_repeat_tenure_transfer_decisions_with_monotonic_time() {
    use common::{propose_text, requirements_of};

    let mut team = Team::enrolled();
    let service = Service::of_isolated(&mut team);
    let wp = open_hosted_tender(&team, &service);
    let req = requirements_of(&team.hse_lead, hse_section())[0].req_id;
    service.set_clocks(&team, "2027-02-01T11:00:00Z");
    propose_text(&team.authority, wp, req, id(970), "Tenure 1 on A");
    team.authority.app().decide_suggestion(wp, id(970), false, "First A").unwrap();

    let old_dir = team.directory.clone();
    let old_code = team.authority.app().fingerprint_code().unwrap();
    let (pc_b, signed_b, code_b) = hosted_successor(&mut team, &service, wp, &old_dir, &old_code);
    let dir_c = team.root.path().join("isolated-wp-c");
    std::fs::create_dir_all(&dir_c).unwrap();
    let mut pc_c = Pc::new(team.root.path(), "hosted-c", team.authority.key_id, Role::Authority, &dir_c, 10);
    set_pc_url(&mut pc_c, &service.url);
    pc_c.set_clock(ts("2027-02-01T11:03:00Z"));
    let all_devices: Vec<_> =
        team.pcs().into_iter().chain([&pc_b, &pc_c]).map(|pc| pc.app().device_public().unwrap()).collect();

    team.authority.set_clock(ts("2027-02-01T11:02:00Z"));
    team.authority.app().hand_over_view(wp, &signed_b, &code_b).unwrap();
    pc_b.app().sync().unwrap();
    pc_b.set_clock(ts("2027-02-01T11:03:00Z"));
    propose_text(&pc_b, wp, req, id(971), "Decision on B");
    pc_b.app().decide_suggestion(wp, id(971), false, "On B").unwrap();

    let cluster = HostedCluster { service: &service, wp, all_devices: &all_devices };
    let peers = [&team.bid_manager, &team.hse_lead, &team.finance_lead];
    hosted_handover_to_pc(
        &mut team.listed,
        &peers,
        &cluster,
        &pc_b,
        &team.authority,
        ("2027-02-01T11:03:00Z", "2027-02-01T11:03:00Z", "2027-02-01T11:00:00Z"),
    );
    team.authority.set_clock(ts("2027-02-01T11:00:10Z"));
    propose_text(&team.authority, wp, req, id(972), "Tenure 2 on A");
    team.authority.app().decide_suggestion(wp, id(972), false, "Second A").unwrap();
    let first_sent = team.authority.store().last_sent_decision_trail_at(wp).unwrap().unwrap();
    hosted_handover_to_pc(
        &mut team.listed,
        &peers,
        &cluster,
        &team.authority,
        &pc_b,
        ("2027-02-01T11:04:00Z", "2027-02-01T11:00:20Z", "2027-02-01T11:04:00Z"),
    );
    let second_sent = team.authority.store().last_sent_decision_trail_at(wp).unwrap().unwrap();
    assert!(second_sent > first_sent, "sent written_at must advance even when A's clock moved backward");
    let rows_b = hosted_decided_rows(&pc_b, wp);
    assert!(rows_b.contains(&("rejected", "Tenure 1 on A".to_owned())));
    assert!(rows_b.contains(&("rejected", "Decision on B".to_owned())));
    assert!(rows_b.contains(&("rejected", "Tenure 2 on A".to_owned())));
    service.store.reset_counts();
    let _ = pc_b.app().change_trace(wp).unwrap();
    assert_eq!(service.store.counts(), (0, 0), "repeat change_trace after A->B->A->B performs zero GETs/PUTs");

    let (signed_c, code_c) =
        hosted_register_authority(&mut team.listed, &peers, &cluster, pc_b.app().device_id(), &pc_c);
    let recovered = pc_c.app().recover_keys(wp, &signed_b, &code_b, &team.kit[0], &team.kit[2]).unwrap();
    assert!(recovered.epochs.starts_with(&[1]) && recovered.refused.is_empty(), "{recovered:?}");
    pc_c.app().join_work_pack(wp).unwrap();
    service.now.store(u64::try_from(ts("2027-02-01T11:05:00Z").get()).unwrap(), Ordering::Relaxed);
    pc_b.set_clock(ts("2027-02-01T11:05:00Z"));
    pc_c.set_clock(ts("2027-02-01T11:05:00Z"));
    pc_b.app().hand_over_view(wp, &signed_c, &code_c).unwrap();
    pc_c.app().sync().unwrap();
    let rows_c = hosted_decided_rows(&pc_c, wp);
    for expected in ["Tenure 1 on A", "Decision on B", "Tenure 2 on A"] {
        assert!(rows_c.contains(&("rejected", expected.to_owned())), "missing {expected}: {rows_c:?}");
    }
}

#[test]
fn g_38_hosted_hand_over_view_surfaces_flush_error_after_push_succeeds() {
    use common::{propose_text, requirements_of};

    let mut team = Team::enrolled();
    let service = Service::of_isolated(&mut team);
    let wp = open_hosted_tender(&team, &service);
    let req = requirements_of(&team.hse_lead, hse_section())[0].req_id;
    service.set_clocks(&team, "2027-02-01T11:00:00Z");
    propose_text(&team.authority, wp, req, id(980), "Flush error after push");
    team.authority.app().decide_suggestion(wp, id(980), false, "Must surface error").unwrap();

    let old_dir = team.directory.clone();
    let old_code = team.authority.app().fingerprint_code().unwrap();
    let (successor, signed_b, code_b) = hosted_successor(&mut team, &service, wp, &old_dir, &old_code);
    let events_before = stored_names(&service, wp).into_iter().filter(|n| matches!(n, ObjectName::Event(_))).count();

    service.store.fail_decision_puts.store(true, Ordering::Relaxed);
    let err = team.authority.app().hand_over_view(wp, &signed_b, &code_b).unwrap_err();
    assert_eq!(err.code, ErrorCode::Unavailable);
    let events_after = stored_names(&service, wp).into_iter().filter(|n| matches!(n, ObjectName::Event(_))).count();
    assert_eq!(events_after, events_before + 1, "HandOver event uploaded even though trail PUT failed");
    assert_eq!(team.authority.store().pending_decision_trails(Some(wp)).unwrap().len(), 1);

    service.store.fail_decision_puts.store(false, Ordering::Relaxed);
    let report = team.authority.app().sync().unwrap();
    assert!(!report.offline && report.failed.is_empty());
    assert_eq!(team.authority.store().pending_decision_trails(Some(wp)).unwrap(), []);
    successor.app().sync().unwrap();
    assert!(hosted_decided_rows(&successor, wp).contains(&("rejected", "Flush error after push".to_owned())));
}

#[test]
fn g_38_hosted_skips_corrupt_newer_trail_and_retries_transient_get_failure() {
    use common::{propose_text, requirements_of};

    let mut team = Team::enrolled();
    let service = Service::of_isolated(&mut team);
    let wp = open_hosted_tender(&team, &service);
    let req = requirements_of(&team.hse_lead, hse_section())[0].req_id;
    service.set_clocks(&team, "2027-02-01T11:00:00Z");
    propose_text(&team.authority, wp, req, id(981), "Valid older trail");
    team.authority.app().decide_suggestion(wp, id(981), false, "Recoverable past corrupt newer").unwrap();

    let old_dir = team.directory.clone();
    let old_code = team.authority.app().fingerprint_code().unwrap();
    let old_id = team.authority.app().device_id();
    service.set_clocks(&team, "2027-02-01T11:02:00Z");
    let (successor, signed_b, code_b) = hosted_successor(&mut team, &service, wp, &old_dir, &old_code);
    team.authority.app().hand_over_view(wp, &signed_b, &code_b).unwrap();
    let valid_ts =
        u64::try_from(team.authority.store().last_sent_decision_trail_at(wp).unwrap().unwrap().get()).unwrap();
    service
        .store
        .inner
        .put(wp, ObjectName::DecisionTrail { device_id: old_id, written_at: valid_ts + 1_000 }, b"corrupt", valid_ts)
        .unwrap();

    service.store.reset_counts();
    service.store.fail_decision_gets.store(true, Ordering::Relaxed);
    successor.app().sync().unwrap();
    assert_eq!(successor.app().change_trace(wp).unwrap().changes, []);
    assert!(service.store.counts().0 > 0, "transient get failure must have reached the server");
    assert_eq!(successor.store().imported_decision_trail_count(wp, old_id).unwrap(), 0);
    service.store.fail_decision_gets.store(false, Ordering::Relaxed);
    assert!(hosted_decided_rows(&successor, wp).contains(&("rejected", "Valid older trail".to_owned())));
    service.store.reset_counts();
    let _ = successor.app().change_trace(wp).unwrap();
    assert_eq!(service.store.counts(), (0, 0), "repeat change_trace after skipping corrupt newer trail does 0 GETs");
}
