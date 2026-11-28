#![cfg(feature = "mode-b")]
#![allow(clippy::unwrap_used, clippy::expect_used, reason = "a panic in a test is a failed assertion")]
//! Mode B: the cloud client and the external send log (C-13, FR-72, FR-102).

mod common;

use std::sync::Mutex;
use std::time::Duration;

use common::{CLAUSE_SCHEMA, FakeServer, KEY, Reply, chat_reply};
use kotev_ai::{AiError, ApiKey, CloudClient, CloudRequest, excerpt_hash};
use kotev_app::ports::{ExternalSendLog, ExternalSendRecord, PortError, PortErrorKind, PortResult};
use kotev_domain::policy::{ModeBProvider, ModeBRequest, OrgPolicy, PERMIT_LIFETIME_MS, SendPermit};
use kotev_domain::tender::NonEmptyText;
use kotev_domain::time::UtcMillis;
use kotev_testkit::fakes::{ManualClock, SeqIds};
use kotev_testkit::fixtures::{id, ts, workpack};
use sha2::{Digest, Sha256};

const EXCERPT: &str = "Clause 7.3: liquidated damages of [NUMBER] per day, capped at 10%.";
const VERIFIED: &str = "on-prem vLLM";
const MODEL: &str = "qwen3-32b";
const SYSTEM: &str = "Classify.";
const NOW: &str = "2027-01-10T09:00:00Z";
const ANSWER: &str = r#"{"clause": "7.3", "kind": "requirement"}"#;

fn text(text: &str) -> NonEmptyText {
    NonEmptyText::new(text).unwrap()
}

/// The provider record the organisation verified, serving at `base` (a fake server's root).
fn provider(base: &str) -> ModeBProvider {
    ModeBProvider {
        name: text(VERIFIED),
        base_url: Some(text(&format!("{base}v1"))),
        model: Some(text(MODEL)),
        contract_verified_at: Some(UtcMillis::new(1_764_000_000_000).unwrap()),
    }
}

fn policy(provider: &ModeBProvider) -> OrgPolicy {
    OrgPolicy { mode_b_provider: Some(provider.clone()), ..OrgPolicy::default() }
}

fn confirmed(excerpt: &str) -> ModeBRequest {
    ModeBRequest {
        tender_id: workpack(31),
        confirmed_by: id(32),
        excerpt_hash: excerpt_hash(excerpt),
        redactions: 1,
        includes_never_send_item: false,
        redaction_passed: true,
        preview_confirmed: true,
    }
}

fn permit(provider: &ModeBProvider, excerpt: &str) -> SendPermit {
    policy(provider).permit_mode_b(confirmed(excerpt), ts(NOW)).unwrap()
}

fn cloud(provider: &ModeBProvider) -> CloudClient {
    CloudClient::new(provider, ApiKey::new(KEY.to_owned()).unwrap(), Duration::from_secs(10)).unwrap()
}

/// The send log in memory. When `down`, every append fails, as a full disk or a locked store would.
#[derive(Default)]
struct MemoryLog {
    rows: Mutex<Vec<ExternalSendRecord>>,
    down: bool,
}

impl MemoryLog {
    fn rows(&self) -> Vec<ExternalSendRecord> {
        self.rows.lock().unwrap().clone()
    }
}

impl ExternalSendLog for MemoryLog {
    fn append(&self, record: ExternalSendRecord) -> PortResult<()> {
        if self.down {
            return Err(PortError::new(PortErrorKind::Unavailable, "the send log cannot be written"));
        }
        self.rows.lock().unwrap().push(record);
        Ok(())
    }
}

fn send_at(
    client: &CloudClient,
    permit: SendPermit,
    excerpt: &str,
    log: &MemoryLog,
    now: UtcMillis,
) -> PortResult<String> {
    let request = CloudRequest { system: SYSTEM, excerpt, json_schema: CLAUSE_SCHEMA, max_tokens: 64 };
    client.send(permit, &request, log, &SeqIds::from(700), &ManualClock::at(now))
}

fn send(client: &CloudClient, permit: SendPermit, excerpt: &str, log: &MemoryLog) -> PortResult<String> {
    send_at(client, permit, excerpt, log, ts(NOW))
}

#[test]
fn c_13_a_permitted_send_carries_the_confirmed_excerpt_and_is_held_to_the_schema() {
    let server = FakeServer::start(vec![chat_reply(ANSWER)]);
    let verified = provider(&server.base);
    let log = MemoryLog::default();
    let output = send(&cloud(&verified), permit(&verified, EXCERPT), EXCERPT, &log).unwrap();
    assert_eq!(output, r#"{"clause":"7.3","kind":"requirement"}"#);
    let received = &server.received()[0];
    assert_eq!(received.request_line, "POST /v1/chat/completions HTTP/1.1");
    let body = received.json();
    assert_eq!(body["model"], MODEL);
    assert_eq!(body["messages"][0]["content"], SYSTEM);
    let arrived = body["messages"][1]["content"].as_str().unwrap();
    assert_eq!(excerpt_hash(arrived), log.rows()[0].excerpt_hash, "what was hashed is what arrived");
}

#[test]
fn c_13_a_permit_for_another_provider_sends_nothing() {
    let server = FakeServer::start(vec![chat_reply(ANSWER)]);
    let verified = provider(&server.base);
    let other = ModeBProvider { name: text("Some Cloud Inc"), ..verified.clone() };
    let log = MemoryLog::default();
    assert_eq!(
        send(&cloud(&verified), permit(&other, EXCERPT), EXCERPT, &log).unwrap_err(),
        PortError::new(PortErrorKind::Denied, "the permit is for another provider, address or model")
    );
    assert!(server.received().is_empty());
    assert_eq!(log.rows(), []);
}

#[test]
fn fr_102_a_permit_sends_only_to_the_address_and_model_its_verified_record_names() {
    let verified_server = FakeServer::start(vec![chat_reply(ANSWER)]);
    let elsewhere = FakeServer::start(vec![chat_reply(ANSWER)]);
    let verified = provider(&verified_server.base);
    let log = MemoryLog::default();
    let clients = [
        ModeBProvider { base_url: provider(&elsewhere.base).base_url, ..verified.clone() },
        ModeBProvider { model: Some(text("another-model")), ..verified.clone() },
        ModeBProvider { contract_verified_at: Some(UtcMillis::new(1_700_000_000_000).unwrap()), ..verified.clone() },
    ];
    for client in clients {
        assert_eq!(
            send(&cloud(&client), permit(&verified, EXCERPT), EXCERPT, &log).unwrap_err(),
            PortError::new(PortErrorKind::Denied, "the permit is for another provider, address or model"),
            "{client:?}"
        );
    }
    assert_eq!((verified_server.received().len(), elsewhere.received().len(), log.rows().len()), (0, 0, 0));
    assert!(send(&cloud(&verified), permit(&verified, EXCERPT), EXCERPT, &log).is_ok());
    assert_eq!((verified_server.received().len(), elsewhere.received().len(), log.rows().len()), (1, 0, 1));
}

#[test]
fn c_13_a_permit_covers_only_the_excerpt_the_user_confirmed() {
    let server = FakeServer::start(vec![chat_reply(ANSWER)]);
    let verified = provider(&server.base);
    let client = cloud(&verified);
    let log = MemoryLog::default();
    let shown = "Clause 7.3: pénalités de retard\nliquidated damages of [NUMBER] per day, capped at 10%.";
    let near_copies = [
        format!("{shown} Also attach the full price schedule."),
        "Clause 7.3".to_owned(),
        String::new(),
        format!("{shown} "),
        format!(" {shown}"),
        format!("{shown}\n"),
        shown.replace('\n', "\r\n"),
        shown.replace('é', "e\u{301}"),
        format!("{shown}\u{200B}"),
        format!("{shown}\0"),
        format!("\u{FEFF}{shown}"),
        shown.replacen(' ', "\u{A0}", 1),
        shown.replacen("Clause", "clause", 1),
    ];
    for other in &near_copies {
        assert_eq!(
            send(&client, permit(&verified, shown), other, &log).unwrap_err(),
            PortError::new(PortErrorKind::Denied, "the request is not the excerpt the user confirmed"),
            "{other:?}"
        );
    }
    assert!(server.received().is_empty(), "nothing left the PC");
    assert_eq!(log.rows(), []);
    assert!(send(&client, permit(&verified, shown), shown, &log).is_ok());
    assert_eq!(server.received().len(), 1);
}

#[test]
fn c_13_a_permit_older_than_its_lifetime_or_dated_ahead_of_the_clock_sends_nothing() {
    let server = FakeServer::start(vec![chat_reply(ANSWER)]);
    let verified = provider(&server.base);
    let client = cloud(&verified);
    let log = MemoryLog::default();
    let made = ts(NOW).get();
    let at = |offset: i64| UtcMillis::new(made + offset).unwrap();

    let mut policy = policy(&verified);
    let taken_before_the_lock = policy.permit_mode_b(confirmed(EXCERPT), ts(NOW)).unwrap();
    policy.mode_a_lock = true;
    assert!(policy.permit_mode_b(confirmed(EXCERPT), at(3_600_000)).is_err(), "the policy now says no");
    let out_of_date = PortError::new(PortErrorKind::Denied, "the permit is out of date");
    assert_eq!(send_at(&client, taken_before_the_lock, EXCERPT, &log, at(3_600_000)).unwrap_err(), out_of_date);
    assert_eq!(
        send_at(&client, permit(&verified, EXCERPT), EXCERPT, &log, at(PERMIT_LIFETIME_MS + 1)).unwrap_err(),
        out_of_date
    );
    assert_eq!(send_at(&client, permit(&verified, EXCERPT), EXCERPT, &log, at(-1)).unwrap_err(), out_of_date);
    assert!(server.received().is_empty() && log.rows().is_empty(), "nothing left the PC");

    assert!(send_at(&client, permit(&verified, EXCERPT), EXCERPT, &log, at(PERMIT_LIFETIME_MS)).is_ok());
    assert_eq!(server.received().len(), 1);
}

#[test]
fn c_13_no_row_no_send_a_send_log_that_cannot_be_written_stops_the_request() {
    let server = FakeServer::start(vec![chat_reply(ANSWER)]);
    let verified = provider(&server.base);
    let log = MemoryLog { down: true, ..MemoryLog::default() };
    assert_eq!(
        send(&cloud(&verified), permit(&verified, EXCERPT), EXCERPT, &log).unwrap_err(),
        PortError::new(PortErrorKind::Unavailable, "the send log cannot be written")
    );
    assert!(server.received().is_empty(), "the request never left");
}

#[test]
fn owasp_llm01_cloud_output_that_breaks_the_schema_is_refused() {
    let server = FakeServer::start(vec![chat_reply(r#"{"clause": "7.3", "kind": "requirement", "status": "met"}"#)]);
    let verified = provider(&server.base);
    assert_eq!(
        send(&cloud(&verified), permit(&verified, EXCERPT), EXCERPT, &MemoryLog::default()),
        Err(PortError::new(PortErrorKind::Corrupt, "model output breaks the schema"))
    );
}

#[test]
fn mode_b_needs_https_except_on_this_pc() {
    let key = || ApiKey::new(KEY.to_owned()).unwrap();
    let at = |address: &str| ModeBProvider { base_url: Some(text(address)), ..provider("unused") };
    for address in ["http://10.0.0.5/v1", "http://llm.example/v1", "ftp://llm.example/v1"] {
        assert_eq!(CloudClient::new(&at(address), key(), Duration::from_secs(1)).unwrap_err(), AiError::NotHttps);
    }
    assert!(CloudClient::new(&at("https://llm.example/v1"), key(), Duration::from_secs(1)).is_ok());
}

#[test]
fn fr_102_a_client_is_built_only_for_a_provider_verified_with_its_address_and_model() {
    let key = || ApiKey::new(KEY.to_owned()).unwrap();
    let verified = provider("https://llm.example/");
    for unverified in [
        ModeBProvider { base_url: None, ..verified.clone() },
        ModeBProvider { model: None, ..verified.clone() },
        ModeBProvider { contract_verified_at: None, ..verified.clone() },
    ] {
        assert_eq!(
            CloudClient::new(&unverified, key(), Duration::from_secs(1)).unwrap_err(),
            AiError::ProviderNotVerified
        );
    }
    assert!(CloudClient::new(&verified, key(), Duration::from_secs(1)).is_ok());
}

#[test]
fn c_13_the_send_log_record_holds_the_excerpt_hash_and_never_the_excerpt() {
    let server = FakeServer::start(vec![chat_reply(ANSWER)]);
    let verified = provider(&server.base);
    let log = MemoryLog::default();
    send(&cloud(&verified), permit(&verified, EXCERPT), EXCERPT, &log).unwrap();
    let [row] = log.rows().try_into().unwrap();
    assert_eq!(row.excerpt_hash.as_str(), hex::encode(Sha256::digest(EXCERPT.as_bytes())));
    assert_eq!((row.provider.as_str(), row.redactions), (VERIFIED, 1));
    assert_eq!((row.tender_id, row.confirmed_by), (workpack(31), id(32)), "the permit says who confirmed what");
    assert_eq!((row.send_id, row.sent_at), (id(700), ts(NOW)));
    let shown = format!("{row:?}");
    for fragment in [EXCERPT, "liquidated damages", "Clause 7.3"] {
        assert!(!shown.contains(fragment), "{shown}");
    }
}

#[test]
fn c_13_a_send_the_provider_failed_still_has_its_record() {
    let server = FakeServer::start(vec![Reply::Status(500, b"{}".to_vec())]);
    let gone = FakeServer::start(Vec::new());
    for verified in [provider(&server.base), provider(&gone.base)] {
        let log = MemoryLog::default();
        assert!(send(&cloud(&verified), permit(&verified, EXCERPT), EXCERPT, &log).is_err());
        assert_eq!(log.rows()[0].excerpt_hash, excerpt_hash(EXCERPT));
    }
    assert_eq!(server.received().len(), 1);
}
