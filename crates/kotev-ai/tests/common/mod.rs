//! A scripted HTTP server on 127.0.0.1: each connection gets the next reply, and every request
//! is recorded for the test to inspect.

#![allow(dead_code, reason = "each test file uses a different part of this module")]

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use serde_json::{Value, json};

pub(crate) const KEY: &str = "session-key-7f3a9c1e5b";

#[derive(Debug, Clone)]
pub(crate) struct Received {
    pub(crate) request_line: String,
    pub(crate) headers: Vec<(String, String)>,
    pub(crate) body: Vec<u8>,
}

impl Received {
    pub(crate) fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|(key, _)| key == name).map(|(_, value)| value.as_str())
    }

    pub(crate) fn json(&self) -> Value {
        serde_json::from_slice(&self.body).unwrap()
    }
}

pub(crate) enum Reply {
    Status(u16, Vec<u8>),
    Hang,
}

pub(crate) struct FakeServer {
    pub(crate) base: String,
    received: Arc<Mutex<Vec<Received>>>,
}

impl FakeServer {
    pub(crate) fn start(replies: Vec<Reply>) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}/", listener.local_addr().unwrap());
        let received = Arc::new(Mutex::new(Vec::new()));
        let log = Arc::clone(&received);
        thread::spawn(move || {
            for reply in replies {
                let Ok((stream, _)) = listener.accept() else { return };
                if let Some(request) = read_request(&stream) {
                    log.lock().unwrap().push(request);
                }
                answer(stream, reply);
            }
        });
        Self { base, received }
    }

    pub(crate) fn received(&self) -> Vec<Received> {
        self.received.lock().unwrap().clone()
    }
}

fn read_request(stream: &TcpStream) -> Option<Received> {
    let mut reader = BufReader::new(stream);
    let mut request_line = String::new();
    reader.read_line(&mut request_line).ok()?;
    let mut headers = Vec::new();
    loop {
        let mut line = String::new();
        reader.read_line(&mut line).ok()?;
        let line = line.trim_end();
        if line.is_empty() {
            break;
        }
        let (name, value) = line.split_once(':')?;
        headers.push((name.trim().to_ascii_lowercase(), value.trim().to_owned()));
    }
    let length = headers.iter().find(|(name, _)| name == "content-length").and_then(|(_, v)| v.parse().ok());
    let mut body = vec![0; length.unwrap_or(0)];
    reader.read_exact(&mut body).ok()?;
    Some(Received { request_line: request_line.trim_end().to_owned(), headers, body })
}

fn answer(mut stream: TcpStream, reply: Reply) {
    match reply {
        Reply::Hang => thread::sleep(Duration::from_secs(10)),
        Reply::Status(code, body) => {
            let head = format!(
                "HTTP/1.1 {code} Reply\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
                body.len()
            );
            let _ = stream.write_all(head.as_bytes());
            let _ = stream.write_all(&body);
        }
    }
}

/// A chat completion whose message content is `content`, the shape llama-server and vLLM return.
pub(crate) fn chat_reply(content: &str) -> Reply {
    let body = json!({
        "id": "chatcmpl-1",
        "object": "chat.completion",
        "choices": [{ "index": 0, "message": { "role": "assistant", "content": content }, "finish_reason": "stop" }],
        "usage": { "prompt_tokens": 10, "completion_tokens": 5 },
    });
    Reply::Status(200, body.to_string().into_bytes())
}

pub(crate) const CLAUSE_SCHEMA: &str = r#"{
    "type": "object",
    "additionalProperties": false,
    "required": ["clause", "kind"],
    "properties": {
        "clause": { "type": "string", "maxLength": 20 },
        "kind": { "enum": ["requirement", "information"] }
    }
}"#;
