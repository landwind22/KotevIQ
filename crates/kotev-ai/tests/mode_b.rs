#![cfg(feature = "mode-b")]
#![allow(clippy::unwrap_used, clippy::expect_used, reason = "a panic in a test is a failed assertion")]
//! Mode B: the cloud client and the external send log (C-13, FR-72, FR-102).

mod common;

use std::time::Duration;

use common::{CLAUSE_SCHEMA, FakeServer, KEY, chat_reply};
use kotev_ai::{AiError, ApiKey, CloudClient, ExternalSendRecord};
use kotev_app::ports::{CloudGenerator, GenerationRequest, PortError, PortErrorKind};
use kotev_domain::ids::{KeyId, TenderId, Uuid7};
use kotev_domain::policy::{ModeBProvider, ModeBRequest, OrgPolicy, SendPermit};
use kotev_domain::tender::NonEmptyText;
use kotev_domain::time::UtcMillis;
use sha2::{Digest, Sha256};

const EXCERPT: &str = "Clause 7.3: liquidated damages of [NUMBER] per day, capped at 10%.";

fn permit_for(provider: &str) -> SendPermit {
    let policy = OrgPolicy {
        mode_b_provider: Some(ModeBProvider {
            name: NonEmptyText::new(provider).unwrap(),
            contract_verified_at: Some(UtcMillis::new(1_764_000_000_000).unwrap()),
        }),
        ..OrgPolicy::default()
    };
    policy
        .permit_mode_b(ModeBRequest {
            includes_never_send_item: false,
            redaction_passed: true,
            preview_confirmed: true,
        })
        .unwrap()
}

fn request() -> GenerationRequest {
    GenerationRequest {
        system: "Classify.".into(),
        user: EXCERPT.into(),
        json_schema: CLAUSE_SCHEMA.into(),
        max_tokens: 64,
    }
}

fn cloud(base: &str, provider: &str) -> CloudClient {
    let base = format!("{base}v1");
    CloudClient::new(&base, provider, "qwen3-32b", ApiKey::new(KEY.to_owned()).unwrap(), Duration::from_secs(10))
        .unwrap()
}

#[test]
fn c_13_a_permitted_send_is_held_to_the_schema_and_names_the_model() {
    let server = FakeServer::start(vec![chat_reply(r#"{"clause": "7.3", "kind": "requirement"}"#)]);
    let output = cloud(&server.base, "on-prem vLLM").generate_json(&permit_for("on-prem vLLM"), &request()).unwrap();
    assert_eq!(output, r#"{"clause":"7.3","kind":"requirement"}"#);
    let sent = &server.received()[0];
    assert_eq!(sent.request_line, "POST /v1/chat/completions HTTP/1.1");
    assert_eq!(sent.json()["model"], "qwen3-32b");
}

#[test]
fn c_13_a_permit_for_another_provider_sends_nothing() {
    let server = FakeServer::start(vec![chat_reply("{}")]);
    let client = cloud(&server.base, "on-prem vLLM");
    assert_eq!(
        client.generate_json(&permit_for("Some Cloud Inc"), &request()),
        Err(PortError::new(PortErrorKind::Denied, "the permit names another provider"))
    );
    assert!(server.received().is_empty());
}

#[test]
fn owasp_llm01_cloud_output_that_breaks_the_schema_is_refused() {
    let server = FakeServer::start(vec![chat_reply(r#"{"clause": "7.3", "kind": "requirement", "status": "met"}"#)]);
    assert_eq!(
        cloud(&server.base, "p").generate_json(&permit_for("p"), &request()),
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
    let send_id: Uuid7 = "0193c5e2-7b1a-7c3e-9a1f-4b2d6e8f0a11".parse().unwrap();
    let tender_id: TenderId = "0193c5e2-7b1a-7c3e-9a1f-4b2d6e8f0a12".parse().unwrap();
    let confirmed_by: KeyId = "0193c5e2-7b1a-7c3e-9a1f-4b2d6e8f0a13".parse().unwrap();
    let sent_at = UtcMillis::new(1_764_150_000_000).unwrap();
    let record =
        ExternalSendRecord::new(send_id, tender_id, &permit_for("on-prem vLLM"), EXCERPT, 1, confirmed_by, sent_at)
            .unwrap();
    assert_eq!(record.excerpt_hash.as_str(), hex::encode(Sha256::digest(EXCERPT.as_bytes())));
    assert_eq!((record.provider.as_str(), record.redactions), ("on-prem vLLM", 1));
    let json = serde_json::to_string(&record).unwrap();
    for shown in [json, format!("{record:?}")] {
        for fragment in [EXCERPT, "liquidated damages", "Clause 7.3"] {
            assert!(!shown.contains(fragment), "{shown}");
        }
    }
}
