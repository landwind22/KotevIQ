//! The team's Work Pack on the hosted service, over a real socket.
#![allow(clippy::unwrap_used, clippy::expect_used, reason = "a panic in a test is a failed assertion")]

mod common;

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use common::{Team, tender};
use kotev_desktop::views::SyncEnd;
use kotev_desktop::{CommandError, ErrorCode};
use kotev_domain::event::{DocumentAdded, EventBody};
use kotev_domain::ids::{DeviceId, WorkpackId};
use kotev_domain::tender::{DocKind, ReadabilityReport};
use kotev_testkit::fixtures::{id, sha, text, ts};
use kotev_workpack_api::{App, MemoryStore, ObjectName, Store as _, router};
use tokio::runtime::Runtime;

/// The service with a registry file that the operator can change.
struct Service {
    registry: PathBuf,
    store: Arc<MemoryStore>,
    now: Arc<AtomicU64>,
    /// How often the service still reads the right time. Afterwards its clock is two hours ahead.
    right_for: Arc<AtomicU64>,
    _runtime: Runtime,
}

impl Service {
    /// Starts the service and points every PC of the team at it.
    fn of(team: &mut Team) -> Self {
        let registry = team.root.path().join("registry.json");
        std::fs::write(&registry, r#"{"devices":[],"workpacks":[]}"#).unwrap();
        let (store, now) = (Arc::new(MemoryStore::new()), Arc::new(AtomicU64::new(0)));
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
        for pc in team.pcs_mut() {
            let settings = serde_json::json!({ "workpack_dir": pc.workpack_dir, "workpack_url": url });
            std::fs::write(pc.data_dir.join("settings.json"), settings.to_string()).unwrap();
            pc.restart();
        }
        Self { registry, store, now, right_for, _runtime: runtime }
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
