#![allow(clippy::unwrap_used, clippy::expect_used, reason = "a panic in a test is a failed assertion")]

use std::collections::VecDeque;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use kotev_app::ports::{NotificationRoute, PortError, PortErrorKind};
use kotev_domain::notification::ExternalPayload;
use kotev_notify::email::{SmtpConfig, SmtpRoute, SmtpSecurity};
use kotev_notify::modem::ModemRoute;
use kotev_notify::ntfy::NtfyRoute;
use kotev_notify::sms::{SmsCharset, compose_sms};
use kotev_notify::sms_gateway::SmsGatewayRoute;
use kotev_testkit::World;
use kotev_testkit::fixtures::ts;

const TIMEOUT: Duration = Duration::from_secs(5);
const PASSWORD: &str = "s3cr3t!";
const PHONE: &str = "+2348012345678";

fn payload() -> ExternalPayload {
    ExternalPayload {
        tender_title: "Gas Pipeline EPC, Lot 2".to_owned(),
        deadline: World::deadline(),
        days_remaining: 3,
    }
}

fn kind(result: Result<impl std::fmt::Debug, PortError>) -> PortErrorKind {
    result.expect_err("the route reports a failure").kind
}

// ---- a fake HTTP server -----------------------------------------------------------------

#[derive(Debug)]
struct Request {
    method: String,
    path: String,
    headers: Vec<(String, String)>,
    body: String,
}

impl Request {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|(n, _)| n.eq_ignore_ascii_case(name)).map(|(_, v)| v.as_str())
    }
}

/// Answers one connection per reply, in order, then returns what it received.
fn http_server(replies: Vec<(u16, &'static str)>) -> (String, JoinHandle<Vec<Request>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let handle = thread::spawn(move || {
        replies
            .into_iter()
            .map(|(status, reply)| {
                let (stream, _) = listener.accept().unwrap();
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                let mut parts = line.split_whitespace();
                let (method, path) = (parts.next().unwrap().to_owned(), parts.next().unwrap().to_owned());
                let mut headers = Vec::new();
                loop {
                    let mut header = String::new();
                    reader.read_line(&mut header).unwrap();
                    let header = header.trim_end();
                    if header.is_empty() {
                        break;
                    }
                    let (name, value) = header.split_once(':').unwrap();
                    headers.push((name.trim().to_owned(), value.trim().to_owned()));
                }
                let length = headers
                    .iter()
                    .find(|(n, _)| n.eq_ignore_ascii_case("content-length"))
                    .map_or(0, |(_, v)| v.parse::<usize>().unwrap());
                let mut body = vec![0; length];
                reader.read_exact(&mut body).unwrap();
                let mut stream = stream;
                write!(
                    stream,
                    "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{reply}",
                    reply.len()
                )
                .unwrap();
                Request { method, path, headers, body: String::from_utf8(body).unwrap() }
            })
            .collect()
    });
    (base, handle)
}

/// An address where nothing listens.
fn closed_port() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    drop(listener);
    base
}

// ---- ntfy -------------------------------------------------------------------------------

#[test]
fn ntfy_pushes_the_reminder_to_the_topic() {
    let (base, server) = http_server(vec![(200, r#"{"id":"xE73Iyuabi","time":1673542291,"event":"message"}"#)]);
    let route = NtfyRoute::new(&base, Some("tk_test".to_owned()), TIMEOUT).unwrap();
    assert_eq!(route.send("bids-alerts", &payload()), Ok("xE73Iyuabi".to_owned()));

    let request = server.join().unwrap().remove(0);
    assert_eq!((request.method.as_str(), request.path.as_str()), ("POST", "/bids-alerts"));
    assert_eq!(request.header("authorization"), Some("Bearer tk_test"));
    assert_eq!(request.header("x-delay"), None);
    assert_eq!(
        request.body,
        "Gas Pipeline EPC, Lot 2 closes 10 Mar 2027, 16:00 WAT, 3 days left. Action needed in KotevIQ."
    );
}

#[test]
fn ntfy_stages_a_reminder_with_scheduled_delivery_and_a_sequence_id() {
    let (base, server) = http_server(vec![(200, r#"{"id":"yF84Jzvbcj"}"#)]);
    let route = NtfyRoute::new(&base, None, TIMEOUT).unwrap();
    let d7 = ts("2027-03-03T15:00:00Z");
    assert_eq!(route.schedule("bids-alerts", &payload(), d7, "0193c5e2-7b1a-7c3e"), Ok("yF84Jzvbcj".to_owned()));

    let request = server.join().unwrap().remove(0);
    assert_eq!(request.header("x-delay"), Some("1804086000"));
    assert_eq!(request.header("x-sequence-id"), Some("0193c5e2-7b1a-7c3e"));
    assert_eq!(request.header("authorization"), None);
    assert!(request.body.contains("7 days left"), "counted from delivery: {}", request.body);
}

#[test]
fn ntfy_withdraws_a_staged_reminder_by_its_sequence_id_and_repeats_safely() {
    let (base, server) = http_server(vec![(200, "{}"), (404, "{}"), (500, "{}")]);
    let route = NtfyRoute::new(&base, None, TIMEOUT).unwrap();
    assert_eq!(route.cancel("bids-alerts", "seq-1"), Ok(()));
    assert_eq!(route.cancel("bids-alerts", "seq-1"), Ok(()), "already gone is done");
    assert_eq!(kind(route.cancel("bids-alerts", "seq-1")), PortErrorKind::Unavailable);
    let requests = server.join().unwrap();
    assert!(requests.iter().all(|r| r.method == "DELETE" && r.path == "/bids-alerts/seq-1"));
}

#[test]
fn ntfy_refuses_a_topic_or_sequence_id_that_is_not_one_path_segment() {
    let route = NtfyRoute::new(&closed_port(), None, TIMEOUT).unwrap();
    assert_eq!(kind(route.send("../admin", &payload())), PortErrorKind::Invalid);
    assert_eq!(kind(route.cancel("bids-alerts", "a/b")), PortErrorKind::Invalid);
    assert_eq!(kind(route.schedule("bids-alerts", &payload(), ts("2027-03-03T15:00:00Z"), "")), PortErrorKind::Invalid);
}

#[test]
fn ntfy_maps_server_failures_to_port_errors() {
    let (base, server) =
        http_server(vec![(401, "{}"), (200, "not json"), (200, r#"{"healthy":true}"#), (200, r#"{"healthy":false}"#)]);
    let route = NtfyRoute::new(&base, None, TIMEOUT).unwrap();
    assert_eq!(kind(route.send("bids-alerts", &payload())), PortErrorKind::Denied);
    assert_eq!(kind(route.send("bids-alerts", &payload())), PortErrorKind::Corrupt);
    assert_eq!(route.health(), Ok(()));
    assert_eq!(kind(route.health()), PortErrorKind::Unavailable);
    assert_eq!(server.join().unwrap()[2].path, "/v1/health");

    let down = NtfyRoute::new(&closed_port(), None, TIMEOUT).unwrap();
    assert_eq!(kind(down.send("bids-alerts", &payload())), PortErrorKind::Unavailable);
}

#[test]
fn a_server_address_with_credentials_or_another_scheme_is_refused() {
    for address in ["http://user:pass@127.0.0.1:1", "ftp://127.0.0.1", "127.0.0.1:8080", "http://127.0.0.1/?x=1"] {
        assert_eq!(kind(NtfyRoute::new(address, None, TIMEOUT)), PortErrorKind::Invalid, "{address}");
    }
}

#[test]
fn plain_http_goes_only_to_this_pc_or_an_office_network_address() {
    // The gateway's Basic password, a phone number and a tender title would cross the internet
    // in clear. A name is refused too: DNS decides where it points, and on a laptop away from the
    // office that can be anywhere.
    let refused = [
        "http://ntfy.office.example",
        "http://localhost:8080",
        "http://192.168.1.20.nip.io:8080",
        "http://8.8.8.8:8080",
        "http://172.32.0.1:8080",
        "http://100.64.0.1:8080",
        "http://169.254.10.10:8080",
        "http://[2001:db8::1]:8080",
    ];
    for address in refused {
        assert_eq!(kind(NtfyRoute::new(address, None, TIMEOUT)), PortErrorKind::Denied, "{address}");
        let gateway = SmsGatewayRoute::new(address, "kotev".to_owned(), PASSWORD.to_owned(), TIMEOUT);
        assert_eq!(kind(gateway), PortErrorKind::Denied, "{address}");
    }
    let allowed = [
        "http://192.168.1.20:8080",
        "http://10.0.0.5",
        "http://172.16.0.1:8080",
        "http://172.31.255.254",
        "http://127.0.0.1:8080",
        "http://[::1]:8080",
        "http://[fd12:3456::20]:8080",
        "https://ntfy.office.example",
        "https://8.8.8.8",
    ];
    for address in allowed {
        assert!(NtfyRoute::new(address, None, TIMEOUT).is_ok(), "{address}");
        assert!(SmsGatewayRoute::new(address, "kotev".to_owned(), PASSWORD.to_owned(), TIMEOUT).is_ok(), "{address}");
    }
}

/// The child half of `routes_never_send_through_a_system_proxy`, which runs it with a proxy in
/// its environment. Run on its own, with no proxy set, it passes too.
#[test]
#[ignore = "run by routes_never_send_through_a_system_proxy with HTTP_PROXY set"]
fn route_a_sends_to_the_phone_itself_with_a_proxy_in_the_environment() {
    let (base, server) = http_server(vec![(202, r#"{"id":"PyDmBQZZXYmyxMwED8Fzy","state":"Pending"}"#)]);
    let route = SmsGatewayRoute::new(&base, "kotev".to_owned(), PASSWORD.to_owned(), TIMEOUT).unwrap();
    assert_eq!(route.send(PHONE, &payload()), Ok("PyDmBQZZXYmyxMwED8Fzy".to_owned()));
    assert_eq!(server.join().unwrap()[0].path, "/message");
}

#[test]
fn routes_never_send_through_a_system_proxy() {
    // A proxy set by the OS or the environment would receive the gateway's Basic password, the
    // phone number and the tender title in clear.
    let proxy = TcpListener::bind("127.0.0.1:0").unwrap();
    let proxy_url = format!("http://{}", proxy.local_addr().unwrap());
    let child = Command::new(std::env::current_exe().unwrap())
        .args(["route_a_sends_to_the_phone_itself_with_a_proxy_in_the_environment", "--exact", "--ignored"])
        .env("HTTP_PROXY", &proxy_url)
        .env("HTTPS_PROXY", &proxy_url)
        .env("ALL_PROXY", &proxy_url)
        .env_remove("NO_PROXY")
        .env_remove("no_proxy")
        .env_remove("REQUEST_METHOD")
        .output()
        .unwrap();

    proxy.set_nonblocking(true).unwrap();
    if let Ok((mut stream, _)) = proxy.accept() {
        stream.set_nonblocking(false).unwrap();
        stream.set_read_timeout(Some(TIMEOUT)).unwrap();
        let mut seen = String::new();
        let _ = stream.read_to_string(&mut seen);
        panic!("the request went to the proxy:\n{seen}");
    }
    assert!(child.status.success(), "{}", String::from_utf8_lossy(&child.stdout));
}

// ---- SMS Gateway for Android ------------------------------------------------------------

#[test]
fn route_a_posts_one_gsm7_message_with_basic_authentication() {
    let (base, server) = http_server(vec![(202, r#"{"id":"PyDmBQZZXYmyxMwED8Fzy","state":"Pending"}"#)]);
    let route = SmsGatewayRoute::new(&base, "kotev".to_owned(), PASSWORD.to_owned(), TIMEOUT).unwrap();
    assert_eq!(route.send(PHONE, &payload()), Ok("PyDmBQZZXYmyxMwED8Fzy".to_owned()));

    let request = server.join().unwrap().remove(0);
    assert_eq!((request.method.as_str(), request.path.as_str()), ("POST", "/message"));
    assert_eq!(request.header("authorization"), Some("Basic a290ZXY6czNjcjN0IQ=="));
    let body: serde_json::Value = serde_json::from_str(&request.body).unwrap();
    assert_eq!(
        body,
        serde_json::json!({
            "textMessage": { "text": compose_sms(&payload(), SmsCharset::Gsm7) },
            "phoneNumbers": [PHONE],
        })
    );
}

#[test]
fn route_a_never_puts_the_password_or_the_recipient_in_an_error() {
    let (base, server) = http_server(vec![(401, r#"{"message":"bad password s3cr3t!"}"#)]);
    let route = SmsGatewayRoute::new(&base, "kotev".to_owned(), PASSWORD.to_owned(), TIMEOUT).unwrap();
    let err = route.send(PHONE, &payload()).unwrap_err();
    assert_eq!(err.kind, PortErrorKind::Denied);
    for shown in [err.to_string(), format!("{err:?}"), format!("{route:?}")] {
        assert!(!shown.contains(PASSWORD) && !shown.contains(PHONE), "{shown}");
    }
    server.join().unwrap();
}

#[test]
fn route_a_refuses_a_number_that_is_not_e164() {
    let route = SmsGatewayRoute::new(&closed_port(), "kotev".to_owned(), PASSWORD.to_owned(), TIMEOUT).unwrap();
    for number in ["08012345678", "+234 801 234 5678", "+0123456789", "+12", "+2348012345678\r\nAT", ""] {
        assert_eq!(kind(route.send(number, &payload())), PortErrorKind::Invalid, "{number:?}");
    }
}

#[test]
fn route_a_health_check_asks_the_phone() {
    let (base, server) = http_server(vec![(200, r#"{"status":"pass"}"#), (503, r#"{"status":"fail"}"#)]);
    let route = SmsGatewayRoute::new(&base, "kotev".to_owned(), PASSWORD.to_owned(), TIMEOUT).unwrap();
    assert_eq!(route.health(), Ok(()));
    assert_eq!(kind(route.health()), PortErrorKind::Unavailable);
    let requests = server.join().unwrap();
    assert_eq!(requests[0].path, "/health");
    assert_eq!(requests[0].header("authorization"), Some("Basic a290ZXY6czNjcjN0IQ=="));
}

// ---- USB modem --------------------------------------------------------------------------

/// What the simulated modem saw and what it should do.
#[derive(Debug, Default)]
struct ModemState {
    commands: Vec<String>,
    messages: Vec<Vec<u8>>,
    written: Vec<u8>,
    signal: u8,
    refuse_message: bool,
    /// The most bytes one read returns, to split replies across reads.
    chunk: usize,
    silent: bool,
}

/// A modem that answers AT commands the way a 3G stick does in text mode.
#[derive(Debug, Clone)]
struct ModemSimulator {
    state: Arc<Mutex<ModemState>>,
    pending: Arc<Mutex<VecDeque<u8>>>,
}

impl ModemSimulator {
    fn new(configure: impl FnOnce(&mut ModemState)) -> Self {
        let mut state = ModemState { signal: 18, chunk: 64, ..ModemState::default() };
        configure(&mut state);
        Self { state: Arc::new(Mutex::new(state)), pending: Arc::default() }
    }

    fn answer(&self, reply: &str) {
        self.pending.lock().unwrap().extend(reply.bytes());
    }
}

impl Write for ModemSimulator {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let mut state = self.state.lock().unwrap();
        if state.silent {
            return Ok(bytes.len());
        }
        state.written.extend_from_slice(bytes);
        let awaiting_text = state.commands.last().is_some_and(|c| c.starts_with("AT+CMGS="))
            && state.messages.len() < state.commands.iter().filter(|c| c.starts_with("AT+CMGS=")).count();
        if awaiting_text {
            if let Some(end) = state.written.iter().position(|b| *b == 0x1A) {
                let text: Vec<u8> = state.written.drain(..=end).take(end).collect();
                state.messages.push(text);
                let reply =
                    if state.refuse_message { "\r\n+CMS ERROR: 500\r\n" } else { "\r\n+CMGS: 42\r\n\r\nOK\r\n" };
                drop(state);
                self.answer(reply);
            }
            return Ok(bytes.len());
        }
        while let Some(end) = state.written.iter().position(|b| *b == b'\r') {
            let command = String::from_utf8(state.written.drain(..=end).take(end).collect()).unwrap();
            let reply = match command.as_str() {
                "ATE0" | "AT+CMGF=1" | "AT+CSCS=\"IRA\"" => "\r\nOK\r\n".to_owned(),
                "AT+CSQ" => format!("\r\n+CSQ: {},99\r\n\r\nOK\r\n", state.signal),
                c if c.starts_with("AT+CMGS=\"+") && c.ends_with('"') => "\r\n> ".to_owned(),
                _ => "\r\nERROR\r\n".to_owned(),
            };
            state.commands.push(command);
            self.pending.lock().unwrap().extend(reply.bytes());
        }
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Read for ModemSimulator {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let chunk = self.state.lock().unwrap().chunk;
        let mut pending = self.pending.lock().unwrap();
        if pending.is_empty() {
            // A serial port with nothing to say times out.
            return Err(io::Error::from(io::ErrorKind::TimedOut));
        }
        let n = buf.len().min(chunk).min(pending.len());
        for slot in buf.iter_mut().take(n) {
            *slot = pending.pop_front().unwrap();
        }
        Ok(n)
    }
}

#[test]
fn route_b_sends_in_text_mode_with_an_ascii_message() {
    let modem = ModemSimulator::new(|_| {});
    let route = ModemRoute::new(modem.clone());
    assert_eq!(route.send(PHONE, &payload()), Ok("42".to_owned()));

    let state = modem.state.lock().unwrap();
    assert_eq!(state.commands, ["ATE0", "AT+CMGF=1", "AT+CSCS=\"IRA\"", "AT+CMGS=\"+2348012345678\""]);
    assert_eq!(state.messages, [compose_sms(&payload(), SmsCharset::Ascii).into_bytes()]);
}

#[test]
fn route_b_reads_replies_split_across_many_reads() {
    let modem = ModemSimulator::new(|s| s.chunk = 1);
    assert_eq!(ModemRoute::new(modem.clone()).send(PHONE, &payload()), Ok("42".to_owned()));
}

#[test]
fn route_b_abandons_a_refused_message_and_reports_it() {
    let modem = ModemSimulator::new(|s| s.refuse_message = true);
    let route = ModemRoute::new(modem.clone());
    assert_eq!(kind(route.send(PHONE, &payload())), PortErrorKind::Unavailable);
    assert_eq!(modem.state.lock().unwrap().written, [0x1B], "ESC clears the half-sent message");
}

#[test]
fn route_b_never_puts_an_unchecked_number_on_the_command_line() {
    let modem = ModemSimulator::new(|_| {});
    let route = ModemRoute::new(modem.clone());
    assert_eq!(kind(route.send("+2348012345678\"\rAT+CMGD=1,4", &payload())), PortErrorKind::Invalid);
    assert_eq!(modem.state.lock().unwrap().commands, Vec::<String>::new());
}

#[test]
fn route_b_reports_a_silent_modem_as_unavailable() {
    let modem = ModemSimulator::new(|s| s.silent = true);
    assert_eq!(kind(ModemRoute::new(modem).send(PHONE, &payload())), PortErrorKind::Unavailable);
}

#[test]
fn route_b_health_check_reads_the_signal() {
    assert_eq!(ModemRoute::new(ModemSimulator::new(|s| s.signal = 18)).signal(), Ok(18));
    assert_eq!(kind(ModemRoute::new(ModemSimulator::new(|s| s.signal = 99)).signal()), PortErrorKind::Unavailable);
    assert_eq!(kind(ModemRoute::new(ModemSimulator::new(|s| s.signal = 77)).signal()), PortErrorKind::Corrupt);
}

// ---- SMTP -------------------------------------------------------------------------------

#[derive(Debug, Default)]
struct SmtpSession {
    lines: Vec<String>,
    data: String,
}

/// A minimal ESMTP server that advertises AUTH PLAIN and LOGIN and accepts or refuses the login.
fn smtp_server(accept_login: bool, connections: usize) -> (u16, JoinHandle<SmtpSession>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let handle = thread::spawn(move || {
        let mut session = SmtpSession::default();
        for _ in 0..connections {
            let (stream, _) = listener.accept().unwrap();
            serve_smtp(stream, accept_login, &mut session);
        }
        session
    });
    (port, handle)
}

fn serve_smtp(stream: TcpStream, accept_login: bool, session: &mut SmtpSession) {
    let mut reader = BufReader::new(stream.try_clone().unwrap());
    let mut out = stream;
    out.write_all(b"220 fake.local ESMTP\r\n").unwrap();
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line).unwrap() == 0 {
            return;
        }
        let line = line.trim_end().to_owned();
        session.lines.push(line.clone());
        let upper = line.to_ascii_uppercase();
        let reply: &[u8] = if upper.starts_with("EHLO") {
            b"250-fake.local\r\n250-AUTH PLAIN LOGIN\r\n250 8BITMIME\r\n"
        } else if upper.starts_with("AUTH") {
            if accept_login {
                b"235 2.7.0 Authentication successful\r\n"
            } else {
                b"535 5.7.8 Authentication failed\r\n"
            }
        } else if upper == "DATA" {
            out.write_all(b"354 End data with <CR><LF>.<CR><LF>\r\n").unwrap();
            loop {
                let mut data = String::new();
                reader.read_line(&mut data).unwrap();
                if data == ".\r\n" {
                    break;
                }
                session.data.push_str(&data);
            }
            b"250 2.0.0 OK queued as ABC123\r\n"
        } else if upper == "QUIT" {
            out.write_all(b"221 2.0.0 Bye\r\n").unwrap();
            return;
        } else {
            b"250 2.0.0 OK\r\n"
        };
        out.write_all(reply).unwrap();
    }
}

fn smtp_config(port: u16) -> SmtpConfig {
    SmtpConfig {
        host: "127.0.0.1".to_owned(),
        port,
        security: SmtpSecurity::LoopbackPlaintext,
        username: "kotev".to_owned(),
        password: PASSWORD.to_owned(),
        from: "KotevIQ <bids@example.com>".to_owned(),
        timeout: TIMEOUT,
    }
}

#[test]
fn email_goes_through_the_organisation_smtp_account() {
    let (port, server) = smtp_server(true, 1);
    let route = SmtpRoute::new(smtp_config(port)).unwrap();
    let reference = route.send("authority@example.com", &payload()).unwrap();
    assert!(reference.contains("ABC123"), "{reference}");

    let session = server.join().unwrap();
    assert!(session.lines.contains(&"AUTH PLAIN AGtvdGV2AHMzY3IzdCE=".to_owned()), "{:?}", session.lines);
    assert!(session.lines.iter().any(|l| l == "RCPT TO:<authority@example.com>"));
    let unfolded = session.data.replace("\r\n ", " ");
    assert!(
        unfolded.contains("Subject: KotevIQ: Gas Pipeline EPC, Lot 2 closes 10 Mar 2027, 16:00 WAT, 3 days left"),
        "{unfolded}"
    );
    assert!(unfolded.contains("Action needed in KotevIQ."));
}

#[test]
fn a_refused_login_is_reported_without_the_password() {
    let (port, server) = smtp_server(false, 1);
    let route = SmtpRoute::new(smtp_config(port)).unwrap();
    let err = route.send("authority@example.com", &payload()).unwrap_err();
    assert_eq!(err.kind, PortErrorKind::Denied);
    for shown in [err.to_string(), format!("{err:?}"), format!("{route:?}"), format!("{:?}", smtp_config(port))] {
        assert!(!shown.contains(PASSWORD) && !shown.contains("authority@example.com"), "{shown}");
    }
    server.join().unwrap();
}

#[test]
fn email_health_check_logs_in_and_says_hello() {
    let (port, server) = smtp_server(true, 1);
    assert_eq!(SmtpRoute::new(smtp_config(port)).unwrap().health(), Ok(()));
    server.join().unwrap();
    assert_eq!(kind(SmtpRoute::new(smtp_config(1)).unwrap().health()), PortErrorKind::Unavailable);
}

#[test]
fn plaintext_smtp_is_refused_off_the_loopback_address() {
    // `localhost` is a name: a hosts file decides where it points, as for plain http.
    for host in ["mail.example.com", "localhost", "192.168.1.5"] {
        let config = SmtpConfig { host: host.to_owned(), ..smtp_config(25) };
        assert_eq!(kind(SmtpRoute::new(config)), PortErrorKind::Denied, "{host}");
    }
    for host in ["127.0.0.1", "::1"] {
        assert!(SmtpRoute::new(SmtpConfig { host: host.to_owned(), ..smtp_config(25) }).is_ok(), "{host}");
    }
}

#[test]
fn a_bad_recipient_address_is_refused_before_connecting() {
    let route = SmtpRoute::new(smtp_config(1)).unwrap();
    assert_eq!(kind(route.send("not an address", &payload())), PortErrorKind::Invalid);
}
