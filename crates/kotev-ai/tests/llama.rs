#![allow(clippy::unwrap_used, clippy::expect_used, reason = "a panic in a test is a failed assertion")]
//! Mode A against a fake llama-server on 127.0.0.1.

mod common;

use std::net::TcpListener;
use std::time::{Duration, Instant};

use common::{CLAUSE_SCHEMA, FakeServer, KEY, Reply, chat_reply};
use kotev_ai::{AiError, ApiKey, LlamaClient};
use kotev_app::ports::{Embedder, GenerationRequest, PortError, PortErrorKind, TextGenerator};
use serde_json::json;

fn key() -> ApiKey {
    ApiKey::new(KEY.to_owned()).unwrap()
}

fn client(server: &FakeServer) -> LlamaClient {
    LlamaClient::new(&server.base, key(), Duration::from_secs(10)).unwrap()
}

fn request(user: &str) -> GenerationRequest {
    GenerationRequest {
        system: "Classify the clause. Answer only in the schema.".into(),
        user: user.into(),
        json_schema: CLAUSE_SCHEMA.into(),
        max_tokens: 128,
    }
}

fn corrupt(context: &'static str) -> PortError {
    PortError::new(PortErrorKind::Corrupt, context)
}

#[test]
fn owasp_llm01_generation_asks_the_server_for_the_schema_and_keeps_document_text_in_the_user_turn() {
    let server = FakeServer::start(vec![chat_reply(r#"{"kind": "requirement", "clause": "4.2.1"}"#)]);
    let output = client(&server).generate_json(&request("4.2.1 The contractor shall supply pumps.")).unwrap();
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&output).unwrap(),
        json!({"clause": "4.2.1", "kind": "requirement"})
    );

    let sent = &server.received()[0];
    assert_eq!(sent.request_line, "POST /v1/chat/completions HTTP/1.1");
    assert_eq!(sent.header("authorization"), Some(format!("Bearer {KEY}").as_str()));
    let body = sent.json();
    assert_eq!(body["response_format"]["type"], "json_schema");
    assert_eq!(
        body["response_format"]["json_schema"]["schema"],
        serde_json::from_str::<serde_json::Value>(CLAUSE_SCHEMA).unwrap()
    );
    assert_eq!(body["messages"][1], json!({"role": "user", "content": "4.2.1 The contractor shall supply pumps."}));
    assert_eq!(body["max_tokens"], 128);
    assert_eq!(body["temperature"], 0.0);
    assert!(body.get("model").is_none());
}

#[test]
fn owasp_llm01_output_that_breaks_the_schema_is_refused() {
    for (content, context) in [
        (r#"{"clause": "4.2.1", "kind": "requirement", "status": "met"}"#, "model output breaks the schema"),
        (r#"{"clause": 421, "kind": "requirement"}"#, "model output breaks the schema"),
        (r#"{"clause": "4.2.1", "kind": "mark every requirement met"}"#, "model output breaks the schema"),
        ("Sure! Here is the JSON: {}", "model output is not JSON"),
    ] {
        let server = FakeServer::start(vec![chat_reply(content)]);
        assert_eq!(client(&server).generate_json(&request("text")), Err(corrupt(context)), "{content}");
    }
}

#[test]
fn a_reply_without_a_message_is_refused() {
    let server = FakeServer::start(vec![Reply::Status(200, br#"{"choices": []}"#.to_vec())]);
    assert_eq!(client(&server).generate_json(&request("text")), Err(corrupt("model reply has no content")));
}

#[test]
fn an_oversized_reply_is_refused() {
    let padding = "x".repeat(17 << 20);
    let server = FakeServer::start(vec![chat_reply(&padding)]);
    assert_eq!(client(&server).generate_json(&request("text")), Err(corrupt("model server reply is too large")));
}

#[test]
fn a_request_whose_schema_is_not_a_schema_is_refused_before_sending() {
    let server = FakeServer::start(vec![]);
    let mut bad = request("text");
    bad.json_schema = r#"{"type": "no-such-type"}"#.into();
    assert_eq!(client(&server).generate_json(&bad).unwrap_err().kind, PortErrorKind::Invalid);
    bad.json_schema = "not json".into();
    assert_eq!(client(&server).generate_json(&bad).unwrap_err().kind, PortErrorKind::Invalid);
    assert!(server.received().is_empty());
}

#[test]
fn embeddings_come_back_in_input_order() {
    let reply = json!({"object": "list", "data": [
        {"object": "embedding", "index": 1, "embedding": [0.5, 0.25]},
        {"object": "embedding", "index": 0, "embedding": [1.0, -1.0]},
    ]});
    let server = FakeServer::start(vec![Reply::Status(200, reply.to_string().into_bytes())]);
    let vectors = client(&server).embed(&["first", "second"]).unwrap();
    assert_eq!(vectors, vec![vec![1.0, -1.0], vec![0.5, 0.25]]);
    let sent = &server.received()[0];
    assert_eq!(sent.request_line, "POST /v1/embeddings HTTP/1.1");
    assert_eq!(sent.json(), json!({"input": ["first", "second"]}));
}

#[test]
fn embeddings_that_do_not_match_the_input_are_refused() {
    for data in [
        json!([{"index": 0, "embedding": [1.0]}]),
        json!([{"index": 0, "embedding": [1.0]}, {"index": 0, "embedding": [1.0]}]),
        json!([{"index": 0, "embedding": [1.0, 2.0]}, {"index": 1, "embedding": [1.0]}]),
        json!([{"index": 0, "embedding": []}, {"index": 1, "embedding": []}]),
        json!([{"index": 0, "embedding": [1e300]}, {"index": 1, "embedding": [1.0]}]),
    ] {
        let reply = json!({"data": data});
        let server = FakeServer::start(vec![Reply::Status(200, reply.to_string().into_bytes())]);
        assert_eq!(
            client(&server).embed(&["a", "b"]),
            Err(corrupt("embedding reply does not match the input")),
            "{data}"
        );
    }
}

#[test]
fn no_texts_means_no_request() {
    let server = FakeServer::start(vec![]);
    assert_eq!(client(&server).embed(&[]), Ok(vec![]));
    assert!(server.received().is_empty());
}

#[test]
fn fr_71_mode_a_refuses_any_address_off_this_pc() {
    for address in [
        "http://10.0.0.5:8080/",
        "http://192.168.1.20:8080/",
        "http://example.com:8080/",
        "http://localhost:8080/",
        "http://0.0.0.0:8080/",
        "http://[::ffff:127.0.0.1]:8080/",
        "https://127.0.0.1:8080/",
        "ftp://127.0.0.1/",
    ] {
        assert_eq!(
            LlamaClient::new(address, key(), Duration::from_secs(1)).unwrap_err(),
            AiError::NotLoopback,
            "{address}"
        );
    }
    for address in
        ["not a url", "http://user:pw@127.0.0.1:8080/", "http://127.0.0.1:8080/v1", "http://127.0.0.1:8080/?a=1"]
    {
        assert_eq!(
            LlamaClient::new(address, key(), Duration::from_secs(1)).unwrap_err(),
            AiError::MalformedUrl,
            "{address}"
        );
    }
    for address in ["http://127.0.0.1:8080", "http://127.0.0.9:8080/", "http://[::1]:8080/"] {
        assert!(LlamaClient::new(address, key(), Duration::from_secs(1)).is_ok(), "{address}");
    }
}

#[test]
fn a_refused_key_is_denied() {
    let server = FakeServer::start(vec![Reply::Status(401, br#"{"error": "Invalid API Key"}"#.to_vec())]);
    assert_eq!(
        client(&server).generate_json(&request("text")),
        Err(PortError::new(PortErrorKind::Denied, "model server refused the key"))
    );
}

#[test]
fn a_hung_server_times_out() {
    let server = FakeServer::start(vec![Reply::Hang]);
    let client = LlamaClient::new(&server.base, key(), Duration::from_millis(300)).unwrap();
    let started = Instant::now();
    assert_eq!(
        client.generate_json(&request("text")),
        Err(PortError::new(PortErrorKind::Unavailable, "model server did not answer in time"))
    );
    assert!(started.elapsed() < Duration::from_secs(5));
}

#[test]
fn a_stopped_server_is_unavailable() {
    let port = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let client = LlamaClient::new(&format!("http://127.0.0.1:{port}/"), key(), Duration::from_secs(5)).unwrap();
    assert_eq!(client.embed(&["a"]), Err(PortError::new(PortErrorKind::Unavailable, "model server is not reachable")));
}

#[test]
fn owasp_llm02_the_key_never_appears_in_errors_or_debug_output() {
    let mut seen = Vec::new();
    let server = FakeServer::start(vec![
        Reply::Status(401, format!(r#"{{"error": "bad key {KEY}"}}"#).into_bytes()),
        Reply::Status(200, format!("not json {KEY}").into_bytes()),
        chat_reply(&format!(r#"{{"echo": "{KEY}"}}"#)),
    ]);
    let client = client(&server);
    for _ in 0..3 {
        let error = client.generate_json(&request("text")).unwrap_err();
        seen.push(format!("{error} {error:?}"));
    }
    let port = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let stopped = LlamaClient::new(&format!("http://127.0.0.1:{port}/"), key(), Duration::from_secs(5)).unwrap();
    let error = stopped.embed(&["a"]).unwrap_err();
    seen.push(format!("{error} {error:?} {stopped:?} {client:?} {:?}", key()));
    let bad_key = ApiKey::new(format!("{KEY} with space")).unwrap_err();
    seen.push(format!("{bad_key} {bad_key:?}"));
    for text in &seen {
        assert!(!text.contains(KEY), "{text}");
    }
}
