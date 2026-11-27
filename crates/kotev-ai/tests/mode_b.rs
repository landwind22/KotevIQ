#![cfg(feature = "mode-b")]
#![allow(clippy::unwrap_used, clippy::expect_used, reason = "a panic in a test is a failed assertion")]
//! Mode B: the cloud client and the external send log (C-13, FR-72, FR-102).

mod common;

use std::time::Duration;

use common::{CLAUSE_SCHEMA, FakeServer, KEY, Reply, chat_reply};
use kotev_ai::{AiError, ApiKey, CloudClient, Sent, excerpt_hash};
use kotev_app::ports::{GenerationRequest, PortError, PortErrorKind};
use kotev_domain::policy::{ModeBProvider, ModeBRequest, OrgPolicy, SendPermit};
use kotev_domain::tender::NonEmptyText;
use kotev_domain::time::UtcMillis;
use kotev_testkit::fakes::{ManualClock, SeqIds};
use kotev_testkit::fixtures::{id, ts};
use sha2::{Digest, Sha256};

const EXCERPT: &str = "Clause 7.3: liquidated damages of [NUMBER] per day, capped at 10%.";
const VERIFIED: &str = "on-prem vLLM";

fn permit(provider: &str, excerpt: &str) -> SendPermit {
    let policy = OrgPolicy {
        mode_b_provider: Some(ModeBProvider {
            name: NonEmptyText::new(provider).unwrap(),
            contract_verified_at: Some(UtcMillis::new(1_764_000_000_000).unwrap()),
        }),
        ..OrgPolicy::default()
    };
    policy
        .permit_mode_b(ModeBRequest {
            tender_id: id(31),
            confirmed_by: id(32),
            excerpt_hash: excerpt_hash(excerpt),
            redactions: 1,
            includes_never_send_item: false,
            redaction_passed: true,
            preview_confirmed: true,
        })
        .unwrap()
}

fn request(user: &str) -> GenerationRequest {
    GenerationRequest {
        system: "Classify.".into(),
        user: user.into(),
        json_schema: CLAUSE_SCHEMA.into(),
        max_tokens: 64,
    }
}

fn cloud(base: &str) -> CloudClient {
    let base = format!("{base}v1");
    CloudClient::new(&base, VERIFIED, "qwen3-32b", ApiKey::new(KEY.to_owned()).unwrap(), Duration::from_secs(10))
        .unwrap()
}

fn send(client: &CloudClient, permit: SendPermit, user: &str) -> Result<Sent, PortError> {
    client.send(permit, &request(user), &SeqIds::from(700), &ManualClock::at(ts("2027-01-10T09:00:00Z")))
}

#[test]
fn c_13_a_permitted_send_is_held_to_the_schema_and_names_the_model() {
    let server = FakeServer::start(vec![chat_reply(r#"{"clause": "7.3", "kind": "requirement"}"#)]);
    let sent = send(&cloud(&server.base), permit(VERIFIED, EXCERPT), EXCERPT).unwrap();
    assert_eq!(sent.output.unwrap(), r#"{"clause":"7.3","kind":"requirement"}"#);
    let received = &server.received()[0];
    assert_eq!(received.request_line, "POST /v1/chat/completions HTTP/1.1");
    assert_eq!(received.json()["model"], "qwen3-32b");
}

#[test]
fn c_13_a_permit_for_another_provider_sends_nothing() {
    let server = FakeServer::start(vec![chat_reply("{}")]);
    assert_eq!(
        send(&cloud(&server.base), permit("Some Cloud Inc", EXCERPT), EXCERPT).unwrap_err(),
        PortError::new(PortErrorKind::Denied, "the permit names another provider")
    );
    assert!(server.received().is_empty());
}

#[test]
fn c_13_a_permit_covers_only_the_excerpt_the_user_confirmed() {
    let server = FakeServer::start(vec![chat_reply(r#"{"clause": "7.3", "kind": "requirement"}"#)]);
    let client = cloud(&server.base);
    for other in [&format!("{EXCERPT} Also attach the full price schedule."), "Clause 7.3", ""] {
        assert_eq!(
            send(&client, permit(VERIFIED, EXCERPT), other).unwrap_err(),
            PortError::new(PortErrorKind::Denied, "the request is not the excerpt the user confirmed"),
            "{other}"
        );
    }
    assert!(server.received().is_empty(), "nothing left the PC");
    assert!(send(&client, permit(VERIFIED, EXCERPT), EXCERPT).unwrap().output.is_ok());
    assert_eq!(server.received().len(), 1);
}

#[test]
fn owasp_llm01_cloud_output_that_breaks_the_schema_is_refused() {
    let server = FakeServer::start(vec![chat_reply(r#"{"clause": "7.3", "kind": "requirement", "status": "met"}"#)]);
    assert_eq!(
        send(&cloud(&server.base), permit(VERIFIED, EXCERPT), EXCERPT).unwrap().output,
        Err(PortError::new(PortErrorKind::Corrupt, "model output breaks the schema"))
    );
}

#[test]
fn mode_b_needs_https_except_on_this_pc() {
    let key = || ApiKey::new(KEY.to_owned()).unwrap();
    for address in ["http://10.0.0.5/v1", "http://llm.example/v1", "ftp://llm.example/v1"] {
        assert_eq!(CloudClient::new(address, "p", "m", key(), Duration::from_secs(1)).unwrap_err(), AiError::NotHttps);
    }
    assert!(CloudClient::new("https://llm.example/v1", "p", "m", key(), Duration::from_secs(1)).is_ok());
}

#[test]
fn c_13_the_send_log_record_holds_the_excerpt_hash_and_never_the_excerpt() {
    let server = FakeServer::start(vec![chat_reply(r#"{"clause": "7.3", "kind": "requirement"}"#)]);
    let record = send(&cloud(&server.base), permit(VERIFIED, EXCERPT), EXCERPT).unwrap().record;
    assert_eq!(record.excerpt_hash.as_str(), hex::encode(Sha256::digest(EXCERPT.as_bytes())));
    assert_eq!((record.provider.as_str(), record.redactions), (VERIFIED, 1));
    assert_eq!((record.tender_id, record.confirmed_by), (id(31), id(32)), "the permit says who confirmed what");
    assert_eq!((record.send_id, record.sent_at), (id(700), ts("2027-01-10T09:00:00Z")));
    let json = serde_json::to_string(&record).unwrap();
    for shown in [json, format!("{record:?}")] {
        for fragment in [EXCERPT, "liquidated damages", "Clause 7.3"] {
            assert!(!shown.contains(fragment), "{shown}");
        }
    }
}

#[test]
fn c_13_a_send_the_provider_failed_still_has_its_record() {
    let server = FakeServer::start(vec![Reply::Status(500, b"{}".to_vec())]);
    let sent = send(&cloud(&server.base), permit(VERIFIED, EXCERPT), EXCERPT).unwrap();
    assert!(sent.output.is_err());
    assert_eq!(sent.record.excerpt_hash, excerpt_hash(EXCERPT));
    assert_eq!(server.received().len(), 1);
}
