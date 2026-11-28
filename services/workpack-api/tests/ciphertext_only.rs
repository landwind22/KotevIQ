//! The property the hosted Work Pack rests on: the server never holds anything readable.
#![allow(clippy::unwrap_used, clippy::expect_used, reason = "a panic in a test is a failed assertion")]

mod common;

use std::io::Write;
use std::path::Path;
use std::sync::{Arc, Mutex};

use axum::http::{Method, StatusCode};
use common::{Org, bytes, team_workpack};
use kotev_crypto::object::seal_object;
use kotev_domain::event::{DocumentAdded, EventBody};
use kotev_domain::tender::{DocKind, ReadabilityReport};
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

    let files = every_file(data.path());
    assert!(files.contains(&envelope) && files.contains(&object.bytes), "the scan sees what was stored");
    let log = log.0.lock().unwrap().clone();
    assert!(contains(&log, &event.meta.event_id.to_string()), "the scan sees the log, which names identifiers");

    for file in &files {
        assert!(!contains(file, MARKER), "plaintext in a stored file");
    }
    assert!(!contains(&log, MARKER), "plaintext in the log");
}
