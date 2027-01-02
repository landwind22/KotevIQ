//! The property the hosted Work Pack rests on: the server never holds anything readable.
#![allow(clippy::unwrap_used, clippy::expect_used, reason = "a panic in a test is a failed assertion")]

mod common;

use std::io::Write;
use std::path::Path;
use std::sync::{Arc, Mutex};

use axum::http::{Method, StatusCode};
use common::{NOW, Org, bytes, team_workpack};
use kotev_crypto::object::{seal_object, seal_object_chunked};
use kotev_crypto::team_objects::{
    AlertAddressFile, DECISION_TRAIL_SIGNATURE, DecisionTrailFile, OFFERS_SIGNATURE, OffersFile, SealedAttemptsFile,
    SealedRoute, StandbyDeliveryFile, StandbyPcFile, address_purpose, address_signature_message, encode_sealed,
    sealed_attempts_message, standby_delivery_purpose, standby_delivery_signature, standby_signature_message,
};
use kotev_crypto::wrap::seal_bytes;
use kotev_domain::event::{DocumentAdded, EventBody};
use kotev_domain::tender::{DocKind, ReadabilityReport};
use kotev_domain::time::UtcMillis;
use kotev_testkit::fixtures::{id, sha, text};
use kotev_workpack_api::FsStore;

/// A string that appears only in plaintext.
const MARKER: &str = "Zanzibar-Ferrochrome-Bid-7731";

#[derive(Clone, Default)]
struct Log(Arc<Mutex<Vec<u8>>>);

impl Write for Log {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(bytes);
        Ok(bytes.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// Every file under `dir`, read whole.
fn every_file(dir: &Path) -> Vec<Vec<u8>> {
    let mut files = Vec::new();
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() { files.extend(every_file(&path)) } else { files.push(std::fs::read(path).unwrap()) }
    }
    files
}

fn contains(haystack: &[u8], needle: &str) -> bool {
    haystack.windows(needle.len()).any(|window| window == needle.as_bytes())
}

async fn put_team_objects(org: &Org, wp: kotev_domain::ids::WorkpackId) {
    let ts_ms = UtcMillis::new(i64::try_from(NOW).unwrap()).unwrap();
    let now_i64 = i64::try_from(NOW).unwrap();
    let authority_pub = org.authority.identity.public().unwrap();
    let bm_pub = org.bid_manager.identity.public().unwrap();

    let route = SealedRoute {
        tender_id: wp,
        signer_device_id: org.bid_manager.id(),
        sealed_for: org.authority.id(),
        written_at: ts_ms,
    };
    let offers_inner =
        seal_object_chunked(format!(r#"{{"offers":["{MARKER}"]}}"#).as_bytes(), &org.key, &org.entropy).unwrap().bytes;
    let offers_sealed = seal_bytes(&authority_pub, &route.purpose(), &offers_inner, &org.entropy).unwrap();
    let offers_sig = org.bid_manager.identity.sign(&route.framed(OFFERS_SIGNATURE, offers_sealed.as_bytes()));
    let offers_bytes = serde_json::to_vec(&OffersFile { route, sealed: offers_sealed, signature: offers_sig }).unwrap();
    let offers_path = format!("/v1/workpacks/{wp}/offers/{}/{NOW}", org.bid_manager.id());
    assert_eq!(org.call(&org.bid_manager, Method::PUT, &offers_path, offers_bytes).await.status(), StatusCode::CREATED);

    let alert_sealed = seal_bytes(
        &authority_pub,
        &address_purpose(org.authority.id(), id(2)),
        format!(r#"{{"email":"{MARKER}@example.org"}}"#).as_bytes(),
        &org.entropy,
    )
    .unwrap();
    let alert_msg = address_signature_message(org.bid_manager.id(), org.authority.id(), ts_ms, id(2), &alert_sealed);
    let alert_bytes = serde_json::to_vec(&AlertAddressFile {
        device_id: org.bid_manager.id(),
        sealed_for: org.authority.id(),
        saved_at: ts_ms,
        key_id: id(2),
        sealed: alert_sealed,
        signature: org.bid_manager.identity.sign(&alert_msg),
    })
    .unwrap();
    let alert_path = format!("/v1/workpacks/{wp}/alerts/{}/{NOW}", org.bid_manager.id());
    assert_eq!(org.call(&org.bid_manager, Method::PUT, &alert_path, alert_bytes).await.status(), StatusCode::CREATED);

    let standby_msg = standby_signature_message(org.authority.id(), Some(org.bid_manager.id()), now_i64);
    let standby_bytes = serde_json::to_vec(&StandbyPcFile {
        signer_device_id: org.authority.id(),
        device_id: Some(org.bid_manager.id()),
        updated_at: now_i64,
        signature: org.authority.identity.sign(&standby_msg),
    })
    .unwrap();
    let standby_path = format!("/v1/workpacks/{wp}/standby/pc/{NOW}");
    assert_eq!(org.call(&org.authority, Method::PUT, &standby_path, standby_bytes).await.status(), StatusCode::CREATED);

    let delivery_sealed = seal_bytes(
        &bm_pub,
        &standby_delivery_purpose(org.authority.id(), org.bid_manager.id()),
        format!(r#"{{"smtp_pass":"{MARKER}"}}"#).as_bytes(),
        &org.entropy,
    )
    .unwrap();
    let delivery_msg = standby_delivery_signature(org.authority.id(), org.bid_manager.id(), now_i64, &delivery_sealed);
    let delivery_bytes = serde_json::to_vec(&StandbyDeliveryFile {
        signer_device_id: org.authority.id(),
        device_id: org.bid_manager.id(),
        sealed: delivery_sealed,
        updated_at: now_i64,
        signature: org.authority.identity.sign(&delivery_msg),
    })
    .unwrap();
    let delivery_path = format!("/v1/workpacks/{wp}/standby/delivery/{}/{NOW}", org.bid_manager.id());
    assert_eq!(
        org.call(&org.authority, Method::PUT, &delivery_path, delivery_bytes).await.status(),
        StatusCode::CREATED
    );

    let attempts_inner =
        seal_object_chunked(format!(r#"[{{"dedupe_key":"{MARKER}"}}]"#).as_bytes(), &org.key, &org.entropy)
            .unwrap()
            .bytes;
    let attempts_sealed = encode_sealed(&attempts_inner);
    let attempts_msg = sealed_attempts_message(wp, org.authority.id(), now_i64, &attempts_sealed);
    let attempts_bytes = serde_json::to_vec(&SealedAttemptsFile {
        signer_device_id: org.authority.id(),
        updated_at: now_i64,
        sealed: attempts_sealed,
        signature: org.authority.identity.sign(&attempts_msg),
    })
    .unwrap();
    let attempts_path = format!("/v1/workpacks/{wp}/attempts/{}/{NOW}", org.authority.id());
    assert_eq!(
        org.call(&org.authority, Method::PUT, &attempts_path, attempts_bytes).await.status(),
        StatusCode::CREATED
    );
    put_decision_trail_object(org, wp, ts_ms, &bm_pub).await;
}

async fn put_decision_trail_object(
    org: &Org,
    wp: kotev_domain::ids::WorkpackId,
    ts_ms: UtcMillis,
    bm_pub: &kotev_crypto::DevicePublic,
) {
    let trail_route = SealedRoute {
        tender_id: wp,
        signer_device_id: org.authority.id(),
        sealed_for: org.bid_manager.id(),
        written_at: ts_ms,
    };
    let trail_inner =
        seal_object_chunked(format!(r#"{{"decisions":[{{"reason":"{MARKER}"}}]}}"#).as_bytes(), &org.key, &org.entropy)
            .unwrap()
            .bytes;
    let trail_sealed = seal_bytes(bm_pub, &trail_route.decision_trail_purpose(), &trail_inner, &org.entropy).unwrap();
    let trail_sig = org.authority.identity.sign(&trail_route.framed(DECISION_TRAIL_SIGNATURE, trail_sealed.as_bytes()));
    let trail_bytes =
        serde_json::to_vec(&DecisionTrailFile { route: trail_route, sealed: trail_sealed, signature: trail_sig })
            .unwrap();
    let trail_path = format!("/v1/workpacks/{wp}/decisions/{}/{NOW}", org.authority.id());
    assert_eq!(org.call(&org.authority, Method::PUT, &trail_path, trail_bytes).await.status(), StatusCode::CREATED);
}

#[tokio::test]
async fn nothing_the_server_writes_or_logs_holds_a_byte_of_plaintext() {
    let log = Log::default();
    let writer = log.clone();
    let subscriber =
        tracing_subscriber::fmt().with_max_level(tracing::Level::TRACE).with_writer(move || writer.clone()).finish();
    let _logging = tracing::subscriber::set_default(subscriber);

    let data = tempfile::tempdir().unwrap();
    let org = Org::new(Arc::new(FsStore::open(data.path()).unwrap()));
    let wp = team_workpack();

    let mut world = org.world.clone();
    let added = EventBody::DocumentAdded(DocumentAdded {
        doc_id: id(8_000),
        file_name: text(&format!("{MARKER} Lot 2.pdf")),
        sha256: sha(9),
        pages: Some(3),
        kind: DocKind::Main,
        readability: ReadabilityReport::default(),
    });
    world.write(world.bid_manager, added);
    let event = world.events.last().unwrap().clone();
    assert!(contains(&serde_json::to_vec(&event.payload).unwrap(), MARKER), "the plaintext carries the marker");
    let envelope = org.seal(&event);
    let draft = format!("Method statement. {MARKER}. Section 4.2 complies.");
    let object = seal_object(draft.as_bytes(), &org.key, &org.entropy).unwrap();
    let version_id = object.version_id;

    let event_path = format!("/v1/workpacks/{wp}/events/{}", event.meta.event_id);
    let object_path = format!("/v1/workpacks/{wp}/objects/{version_id}");
    let put = org.call(&org.bid_manager, Method::PUT, &event_path, envelope.clone()).await;
    assert_eq!(put.status(), StatusCode::CREATED);
    let put = org.call(&org.bid_manager, Method::PUT, &object_path, object.bytes.clone()).await;
    assert_eq!(put.status(), StatusCode::CREATED);
    assert_eq!(bytes(org.call(&org.hse_lead, Method::GET, &event_path, Vec::new()).await).await, envelope);
    assert_eq!(bytes(org.call(&org.hse_lead, Method::GET, &object_path, Vec::new()).await).await, object.bytes);
    let refused = org.call(&org.outsider, Method::PUT, &event_path, envelope.clone()).await;
    assert_eq!(refused.status(), StatusCode::FORBIDDEN);

    put_team_objects(&org, wp).await;

    let files = every_file(data.path());
    assert!(files.contains(&envelope) && files.contains(&object.bytes), "the scan sees what was stored");
    let log = log.0.lock().unwrap().clone();
    assert!(contains(&log, &event.meta.event_id.to_string()), "the scan sees the log, which names identifiers");

    for file in &files {
        assert!(!contains(file, MARKER), "plaintext in a stored file");
    }
    assert!(!contains(&log, MARKER), "plaintext in the log");
}
