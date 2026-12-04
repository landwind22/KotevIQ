#![allow(clippy::unwrap_used, clippy::expect_used, reason = "a panic in a test is a failed assertion")]
//! The audit export of a real PC: the app's own audit entries in the real local store.

use std::sync::Arc;

use kotev_app::{Bus, Deps, WorkPackService};
use kotev_audit::{export, verify_export, verify_log};
use kotev_crypto::{DeviceIdentity, Sha256Digest, Sha256Names};
use kotev_domain::event::EventBody;
use kotev_domain::tender::DocKind;
use kotev_readiness::Rail;
use kotev_store::Store;
use kotev_testkit::fakes::{ManualClock, MemoryPolicy, SeqIds};
use kotev_testkit::fixtures::ts;
use kotev_testkit::{ReqSpec, World};

#[test]
fn c_14_an_export_of_a_scripted_tender_holds_fingerprints_and_no_tender_content() {
    let mut world = World::new();
    world.create_tender();
    let doc = world.add_document(DocKind::Main, 120);
    world.extract(doc, &[ReqSpec::weighted(world.hse_section, 1_000)]);

    let store = Arc::new(Store::open_in_memory(Arc::new(Sha256Digest)).unwrap());
    let clock = Arc::new(ManualClock::at(world.now));
    let device_id = world.device(world.bid_manager);
    let deps = Deps {
        store: store.clone(),
        clock: clock.clone(),
        ids: Arc::new(SeqIds::from(5_000_000)),
        names: Arc::new(Sha256Names),
        digest: Arc::new(Sha256Digest),
        readiness: Arc::new(Rail),
        policy: Arc::new(MemoryPolicy::default()),
        own_history: Arc::new(kotev_testkit::fakes::MemoryOwnHistory::default()),
    };
    let service = WorkPackService::new(deps, Bus::default());
    let actor = world.actor(world.bid_manager);
    let mut workpack_id = world.workpack_id;
    for event in &world.events {
        clock.set(event.payload.written_at);
        match event.payload.body.clone() {
            EventBody::TenderCreated(tender) => {
                workpack_id =
                    service.create(&actor, tender, kotev_testkit::fixtures::key_commitment(), |_| Ok(())).unwrap();
            }
            body => {
                service.execute(workpack_id, &actor, body).unwrap();
            }
        }
    }
    assert_eq!(verify_log(store.as_ref()), Ok(()));

    let identity = DeviceIdentity::from_keystore_bytes(device_id, &[3; 64]);
    let device = identity.public().unwrap();
    let bytes = export(store.as_ref(), &identity, ts("2027-03-11T10:00:00Z")).unwrap();

    let text = String::from_utf8(bytes.clone()).unwrap();
    for content in [
        "Gas Pipeline",
        "National Energy Authority",
        "NEA/2027/014",
        "ITT Volume 1",
        ".pdf",
        "The bidder shall provide",
        "certificate",
        "4.2.1",
    ] {
        assert!(!text.contains(content), "{content} is in the export");
    }
    let report = verify_export(&bytes, &device).unwrap();
    let types: Vec<&str> = report.records.iter().map(|r| r.entry.event_type.as_str()).collect();
    assert_eq!(types, ["TenderCreated", "DocumentAdded", "RequirementsExtracted"]);
}
