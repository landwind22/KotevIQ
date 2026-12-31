#![cfg(feature = "hosted")]
#![allow(clippy::unwrap_used, clippy::expect_used, reason = "a panic in a test is a failed assertion")]
//! The hosted transport against a fake Work Pack server on 127.0.0.1 that follows the contract
//! in `kotev_sync::hosted` and checks every request's signature.

mod common;

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::io::{BufRead as _, BufReader, Read as _, Write as _};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use common::{Team, scripted};
use kotev_app::ports::{Digest as _, ObjectName, Transport};
use kotev_crypto::directory::MAX_DIRECTORY_BYTES;
use kotev_crypto::envelope::MAX_ENVELOPE_BYTES;
use kotev_crypto::grant::MAX_GRANT_BYTES;
use kotev_crypto::request::{CLOCK_SKEW_CHALLENGE, request_message};
use kotev_crypto::{DeviceIdentity, DevicePublic, Sha256Digest, Signature};
use kotev_domain::ids::{DeviceId, WorkpackId};
use kotev_domain::time::UtcMillis;
use kotev_sync::hosted::client::{
    BAD_BASE_URL, BAD_INDEX, NOT_AUTHORISED, NOT_ON_SERVER, REFUSED, SERVER_CONFLICT, SERVER_UNAVAILABLE, TOO_LARGE,
};
use kotev_sync::hosted::{CLOCK_OFF, HostedTransport};
use kotev_testkit::fakes::ManualClock;
use kotev_testkit::fixtures::{event, id, ts, version, workpack};

/// A reply the server gives to every request instead of following the contract.
#[derive(Debug, Clone)]
struct Canned {
    /// Without a length the body runs until the connection closes, so only the client's own
    /// read limit stops it.
    with_length: bool,
    status: u16,
    headers: Vec<(&'static str, String)>,
    body: Vec<u8>,
}

#[derive(Debug, Default)]
struct State {
    /// How long the server takes before it answers.
    delay: Duration,
    /// How long it takes before each quarter of the reply's body.
    trickle: Duration,
    devices: Vec<DevicePublic>,
    /// Stored bytes by request path.
    objects: BTreeMap<String, Vec<u8>>,
    /// Names the index lists although nothing is stored under them.
    extra_names: Vec<String>,
    canned: Option<Canned>,
    /// Every request seen, as `METHOD target`.
    requests: Vec<String>,
}

struct FakeServer {
    base: String,
    state: Arc<Mutex<State>>,
}

impl FakeServer {
    fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let state = Arc::new(Mutex::new(State::default()));
        let shared = state.clone();
        thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                serve(stream, &shared);
            }
        });
        Self { base, state }
    }

    fn register(&self, devices: &[DevicePublic]) {
        self.state.lock().unwrap().devices.extend_from_slice(devices);
    }

    fn reply_always(&self, status: u16, headers: Vec<(&'static str, String)>, body: Vec<u8>) {
        self.state.lock().unwrap().canned = Some(Canned { with_length: true, status, headers, body });
    }

    fn requests(&self) -> Vec<String> {
        self.state.lock().unwrap().requests.clone()
    }

    fn client(&self, identity: &Arc<DeviceIdentity>) -> HostedTransport {
        self.client_that_waits(identity, Duration::from_secs(10))
    }

    fn client_that_waits(&self, identity: &Arc<DeviceIdentity>, timeout: Duration) -> HostedTransport {
        let clock = Arc::new(ManualClock::at(ts("2027-01-10T09:00:00Z")));
        HostedTransport::new(&self.base, identity.clone(), clock, timeout).unwrap()
    }
}

fn serve(stream: TcpStream, state: &Mutex<State>) {
    let mut reader = BufReader::new(stream.try_clone().unwrap());
    let mut request_line = String::new();
    reader.read_line(&mut request_line).unwrap();
    let mut words = request_line.split_whitespace();
    let (method, target) = (words.next().unwrap_or_default().to_owned(), words.next().unwrap_or_default().to_owned());
    let mut headers = BTreeMap::new();
    loop {
        let mut line = String::new();
        reader.read_line(&mut line).unwrap();
        let Some((name, value)) = line.trim_end().split_once(':') else { break };
        headers.insert(name.trim().to_ascii_lowercase(), value.trim().to_owned());
    }
    let length = headers.get("content-length").map_or(0, |v| v.parse().unwrap());
    let mut body = vec![0; length];
    reader.read_exact(&mut body).unwrap();
    let delay = state.lock().unwrap().delay;
    thread::sleep(delay);

    let Canned { with_length, status, headers: extra, body: reply } = respond(state, &method, &target, &headers, &body);
    let mut head = format!("HTTP/1.1 {status} X\r\nConnection: close\r\n");
    if with_length {
        let _ = write!(head, "Content-Length: {}\r\n", reply.len());
    }
    for (name, value) in extra {
        let _ = write!(head, "{name}: {value}\r\n");
    }
    head.push_str("\r\n");
    let mut stream = stream;
    // The client may hang up early on a reply it refuses to read.
    let _ = stream.write_all(head.as_bytes());
    let trickle = state.lock().unwrap().trickle;
    for part in reply.chunks(reply.len().div_ceil(4).max(1)) {
        thread::sleep(trickle);
        let _ = stream.write_all(part);
    }
}

fn signed_by_a_registered_device(
    devices: &[DevicePublic],
    method: &str,
    target: &str,
    headers: &BTreeMap<String, String>,
    body: &[u8],
) -> bool {
    let header = |name: &str| headers.get(name).cloned().unwrap_or_default();
    let Ok(device_id) = header("x-kotev-device").parse::<DeviceId>() else { return false };
    let Some(device) = devices.iter().find(|d| d.device_id == device_id) else { return false };
    let Some(timestamp) = header("x-kotev-timestamp").parse().ok().and_then(|ms| UtcMillis::new(ms).ok()) else {
        return false;
    };
    let Ok(signature) = Signature::try_from(header("x-kotev-signature")) else { return false };
    if header("x-kotev-content-sha256") != Sha256Digest.sha256(body).as_str() {
        return false;
    }
    device.ed25519_public.verify(&request_message(method, target, body, timestamp, device_id), &signature).is_ok()
}

/// The name the index lists for a stored path tail such as `keys/2/<device>`.
fn listed_name(tail: &str) -> Option<String> {
    match tail.split('/').collect::<Vec<_>>()[..] {
        ["events", id] => Some(format!("events/{id}.json")),
        ["objects", id] => Some(format!("objects/{id}.bin")),
        ["keys", epoch, recipient] => Some(format!("keys/{epoch}-{recipient}.json")),
        ["directory", serial] => Some(format!("directory/{serial}.json")),
        _ => None,
    }
}

const PAGE: usize = 2;

fn respond(
    state: &Mutex<State>,
    method: &str,
    target: &str,
    headers: &BTreeMap<String, String>,
    body: &[u8],
) -> Canned {
    let mut state = state.lock().unwrap();
    state.requests.push(format!("{method} {target}"));
    let reply = |status: u16, body: Vec<u8>| Canned { with_length: true, status, headers: Vec::new(), body };
    if !signed_by_a_registered_device(&state.devices, method, target, headers, body) {
        return reply(401, Vec::new());
    }
    if let Some(canned) = &state.canned {
        return canned.clone();
    }
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    if let Some(pack) = path.strip_suffix("/index") {
        let prefix = format!("{pack}/");
        let mut names: Vec<String> =
            state.objects.keys().filter_map(|p| p.strip_prefix(&prefix)).filter_map(listed_name).collect();
        names.extend(state.extra_names.iter().cloned());
        names.sort();
        let offset: usize = query.strip_prefix("after=").map_or(0, |after| after.parse().unwrap());
        let items: Vec<_> = names
            .iter()
            .skip(offset)
            .take(PAGE)
            .map(|name| serde_json::json!({ "name": name, "size": 1, "stored_at": 1_795_262_190_981_i64 }))
            .collect();
        let next = (offset + PAGE < names.len()).then(|| (offset + PAGE).to_string());
        return reply(200, serde_json::to_vec(&serde_json::json!({ "items": items, "next": next })).unwrap());
    }
    match (method, state.objects.get(path)) {
        ("PUT", Some(held)) if held == body => reply(200, Vec::new()),
        ("PUT", Some(_)) => reply(409, Vec::new()),
        ("PUT", None) => {
            state.objects.insert(path.to_owned(), body.to_vec());
            reply(201, Vec::new())
        }
        ("GET", Some(held)) => reply(200, held.clone()),
        ("DELETE", held) => {
            let digest = held.map(|held| Sha256Digest.sha256(held));
            if digest.is_some_and(|digest| query.strip_prefix("seen=") == Some(digest.as_str())) {
                state.objects.remove(path);
            }
            reply(204, Vec::new())
        }
        _ => reply(404, Vec::new()),
    }
}

fn one_device() -> Arc<DeviceIdentity> {
    Arc::new(DeviceIdentity::from_keystore_bytes(id(101), &[7; 64]))
}

#[test]
fn uc_06_pcs_exchange_a_scripted_tender_through_the_hosted_api_with_every_request_signed() {
    let server = Arc::new(FakeServer::start());
    let world = scripted();
    let clients = server.clone();
    let devices: Arc<Mutex<Vec<DevicePublic>>> = Arc::default();
    let registered = devices.clone();
    // Each PC registers with the server as its client is built, before it sends anything.
    let team = Team::new(world.clone(), move |identity| {
        clients.register(&[identity.public().unwrap()]);
        registered.lock().unwrap().push(identity.public().unwrap());
        Arc::new(clients.client(identity))
    });
    assert_eq!(devices.lock().unwrap().len(), team.peers.len());

    team.replay(&world.events);

    let folds: Vec<_> = team.peers.keys().map(|key| team.fold(*key)).collect();
    for fold in &folds {
        assert_eq!(fold.state, folds[0].state);
        assert_eq!(fold.applied().count(), world.events.len());
    }
    let version_id = folds[0].state.sections[&world.hse_section].versions.last().unwrap().version_id;
    for peer in team.peers.values() {
        assert!(peer.files.draft(team.workpack_id(), version_id).is_some());
    }
    assert!(server.requests().iter().any(|r| r.contains("/index?after=")), "the index was followed past one page");
}

#[test]
fn objects_are_stored_under_the_contract_paths_and_never_replaced() {
    let server = FakeServer::start();
    let device = one_device();
    server.register(&[device.public().unwrap()]);
    let client = server.client(&device);
    let pack: WorkpackId = workpack(50);
    let names = [
        ObjectName::event(event(1)),
        ObjectName::section_version(version(2)),
        ObjectName::key_grant(3, id::<DeviceId>(101)),
        ObjectName::recovery_grant(3),
        ObjectName::directory(7),
    ];
    for name in &names {
        client.put(pack, name, b"first").unwrap();
        assert_eq!(client.put(pack, name, b"first"), Ok(()), "{}", name.as_str());
        assert_eq!(client.put(pack, name, b"other"), Err(SERVER_CONFLICT), "{}", name.as_str());
        assert_eq!(client.get(pack, name).unwrap(), b"first");
    }
    let stored: Vec<String> = server.state.lock().unwrap().objects.keys().cloned().collect();
    let expected = [
        format!("/v1/workpacks/{pack}/directory/7"),
        format!("/v1/workpacks/{pack}/events/{}", event(1)),
        format!("/v1/workpacks/{pack}/keys/3/{}", id::<DeviceId>(101)),
        format!("/v1/workpacks/{pack}/keys/3/recovery"),
        format!("/v1/workpacks/{pack}/objects/{}", version(2)),
    ];
    assert_eq!(stored, expected);
    assert_eq!(client.get(pack, &ObjectName::event(event(9))), Err(NOT_ON_SERVER));

    server.state.lock().unwrap().extra_names = vec![
        "events/../../etc/passwd".to_owned(),
        "desktop.ini".to_owned(),
        format!("{}.tmp", names[3].as_str()),
        format!("events/{}.json", event(4).to_string().to_uppercase()),
    ];
    let mut listed = names.to_vec();
    listed.sort();
    assert_eq!(client.list(pack).unwrap(), listed, "only canonical names, across every page");
}

#[test]
fn status_codes_map_to_the_refusals_the_contract_names() {
    let server = FakeServer::start();
    let device = one_device();
    server.register(&[device.public().unwrap()]);
    let client = server.client(&device);
    let name = ObjectName::event(event(1));
    for (status, expected) in [
        (400, REFUSED),
        (401, NOT_AUTHORISED),
        (403, NOT_AUTHORISED),
        (409, SERVER_CONFLICT),
        (413, TOO_LARGE),
        (500, SERVER_UNAVAILABLE),
        (503, SERVER_UNAVAILABLE),
    ] {
        server.reply_always(status, Vec::new(), Vec::new());
        assert_eq!(client.put(workpack(50), &name, b"x"), Err(expected), "{status}");
    }
    let challenge = |text: &str| vec![("WWW-Authenticate", text.to_owned())];
    server.reply_always(401, challenge(CLOCK_SKEW_CHALLENGE), Vec::new());
    assert_eq!(client.put(workpack(50), &name, b"x"), Err(CLOCK_OFF));
    server.reply_always(401, challenge("KotevSignature"), Vec::new());
    assert_eq!(client.put(workpack(50), &name, b"x"), Err(NOT_AUTHORISED), "another reason, or an older server");
    server.reply_always(404, Vec::new(), Vec::new());
    assert_eq!(client.get(workpack(50), &name), Err(NOT_ON_SERVER));
    server.reply_always(200, Vec::new(), b"{\"items\":[{\"name\":7}],\"next\":null}".to_vec());
    assert_eq!(client.list(workpack(50)), Err(BAD_INDEX));
}

/// A section file of 128 MiB needs half an hour on a slow link. A small object that takes as long is an outage.
#[test]
fn adr_0090_a_large_upload_has_more_time_than_a_small_one() {
    let server = FakeServer::start();
    let device = one_device();
    server.register(&[device.public().unwrap()]);
    server.state.lock().unwrap().delay = Duration::from_millis(1200);
    let client = server.client_that_waits(&device, Duration::from_millis(400));
    server.reply_always(201, Vec::new(), Vec::new());
    let name = ObjectName::section_version(version(1));
    assert_eq!(client.put(workpack(50), &name, &vec![7; 4 * 64 * 1024]), Ok(()));
    assert_eq!(client.put(workpack(50), &name, b"x"), Err(SERVER_UNAVAILABLE));
}

#[test]
fn adr_0090_a_download_may_take_long_as_long_as_something_arrives() {
    let server = FakeServer::start();
    let device = one_device();
    server.register(&[device.public().unwrap()]);
    let name = ObjectName::section_version(version(1));
    server.reply_always(200, Vec::new(), vec![7; 4000]);
    let client = server.client_that_waits(&device, Duration::from_secs(2));
    server.state.lock().unwrap().trickle = Duration::from_millis(700);
    assert_eq!(client.get(workpack(50), &name), Ok(vec![7; 4000]), "2.8 seconds, and never two without a byte");
    server.state.lock().unwrap().trickle = Duration::from_secs(5);
    assert_eq!(client.get(workpack(50), &name), Err(SERVER_UNAVAILABLE), "nothing for longer than that");
}

#[test]
fn a_redirect_is_not_followed() {
    let server = FakeServer::start();
    let device = one_device();
    server.register(&[device.public().unwrap()]);
    let client = server.client(&device);
    let location = format!("{}/v1/workpacks/{}/events/{}", server.base, workpack(50), event(2));
    server.reply_always(307, vec![("Location", location)], Vec::new());

    assert_eq!(client.put(workpack(50), &ObjectName::event(event(1)), b"x"), Err(SERVER_UNAVAILABLE));
    assert_eq!(server.requests().len(), 1);
}

#[test]
fn a_reply_larger_than_the_object_kind_allows_is_refused() {
    let server = FakeServer::start();
    let device = one_device();
    server.register(&[device.public().unwrap()]);
    let client = server.client(&device);
    server.reply_always(200, Vec::new(), vec![b' '; MAX_ENVELOPE_BYTES + 1]);

    assert_eq!(client.get(workpack(50), &ObjectName::event(event(1))), Err(TOO_LARGE));
    assert_eq!(client.list(workpack(50)), Err(TOO_LARGE));
    assert_eq!(
        client.get(workpack(50), &ObjectName::section_version(version(2))).unwrap().len(),
        MAX_ENVELOPE_BYTES + 1
    );
    // A key grant and a device directory are small, and a reply is bounded as such.
    for (name, limit) in [
        (ObjectName::key_grant(1, id(101)), MAX_GRANT_BYTES),
        (ObjectName::recovery_grant(1), MAX_GRANT_BYTES),
        (ObjectName::directory(1), MAX_DIRECTORY_BYTES),
    ] {
        server.reply_always(200, Vec::new(), vec![b' '; limit + 1]);
        assert_eq!(client.get(workpack(50), &name), Err(TOO_LARGE), "{}", name.as_str());
        server.reply_always(200, Vec::new(), vec![b' '; limit]);
        assert_eq!(client.get(workpack(50), &name).map(|bytes| bytes.len()), Ok(limit), "{}", name.as_str());
    }
    server.reply_always(200, Vec::new(), vec![b' '; MAX_ENVELOPE_BYTES + 1]);

    server.state.lock().unwrap().canned.as_mut().unwrap().with_length = false;
    assert_eq!(
        client.get(workpack(50), &ObjectName::event(event(1))),
        Err(TOO_LARGE),
        "a reply with no length is cut off"
    );
}

#[test]
fn a_device_the_server_does_not_know_is_refused() {
    let server = FakeServer::start();
    let registered = one_device();
    server.register(&[registered.public().unwrap()]);
    let impostor = Arc::new(DeviceIdentity::from_keystore_bytes(registered.device_id(), &[8; 64]));

    let client = server.client(&impostor);
    assert_eq!(client.put(workpack(50), &ObjectName::event(event(1)), b"x"), Err(NOT_AUTHORISED));
    assert_eq!(client.list(workpack(50)), Err(NOT_AUTHORISED));
}

#[test]
fn the_server_address_must_be_https_unless_it_is_a_loopback_ip() {
    let device = one_device();
    let clock = Arc::new(ManualClock::at(ts("2027-01-10T09:00:00Z")));
    let build =
        |url: &str| HostedTransport::new(url, device.clone(), clock.clone(), Duration::from_secs(1)).map(|_| ());
    for accepted in [
        "https://workpack.example.org",
        "https://workpack.example.org/kotev/",
        "http://127.0.0.1:8080",
        "http://[::1]:8080",
    ] {
        assert_eq!(build(accepted), Ok(()), "{accepted}");
    }
    for refused in [
        "http://workpack.example.org",
        "http://localhost:8080",
        "https://user:pass@workpack.example.org",
        "https://workpack.example.org/?token=x",
        "https://workpack.example.org/#x",
        "ftp://workpack.example.org",
        "not a url",
    ] {
        assert_eq!(build(refused), Err(BAD_BASE_URL), "{refused}");
    }
}

#[test]
fn g_40_fetch_signed_notice_is_bounded_no_redirect_and_sends_no_device_headers() {
    use kotev_sync::hosted::client::{SERVER_UNAVAILABLE, fetch_signed_notice};

    let serve_once = |status: &str, extra_headers: &[(&str, &str)], body: &[u8], with_length: bool| {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/reference-library-latest.json", listener.local_addr().unwrap());
        let status = status.to_owned();
        let extra: Vec<(String, String)> =
            extra_headers.iter().map(|(k, v)| ((*k).to_owned(), (*v).to_owned())).collect();
        let body = body.to_vec();
        let handle = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut header_names = Vec::new();
            loop {
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                let trimmed = line.trim_end();
                if trimmed.is_empty() {
                    break;
                }
                if let Some((name, _)) = trimmed.split_once(':') {
                    header_names.push(name.trim().to_ascii_lowercase());
                }
            }
            let mut reply = format!("HTTP/1.1 {status}\r\nConnection: close\r\n");
            if with_length {
                let _ = write!(reply, "Content-Length: {}\r\n", body.len());
            }
            for (name, value) in extra {
                let _ = write!(reply, "{name}: {value}\r\n");
            }
            reply.push_str("\r\n");
            let _ = stream.write_all(reply.as_bytes());
            let _ = stream.write_all(&body);
            header_names
        });
        (url, handle)
    };

    let payload = b"{\"v\":1,\"notice\":{}}";
    let (ok_url, ok_handle) = serve_once("200 OK", &[], payload, true);
    assert_eq!(fetch_signed_notice(&ok_url, 1024, Duration::from_secs(2)).unwrap(), payload);
    let headers = ok_handle.join().unwrap();
    assert!(!headers.iter().any(|name| name.starts_with("x-kotev-")), "{headers:?}");

    let (redir_url, redir_handle) = serve_once("302 Found", &[("Location", "https://example.org/other")], &[], true);
    assert_eq!(fetch_signed_notice(&redir_url, 1024, Duration::from_secs(2)), Err(SERVER_UNAVAILABLE));
    let _ = redir_handle.join().unwrap();

    let (big_url, big_handle) = serve_once("200 OK", &[], &[b'x'; 65], true);
    assert_eq!(fetch_signed_notice(&big_url, 64, Duration::from_secs(2)), Err(TOO_LARGE));
    let _ = big_handle.join().unwrap();

    let (stream_url, stream_handle) = serve_once("200 OK", &[], &[b'x'; 65], false);
    assert_eq!(fetch_signed_notice(&stream_url, 64, Duration::from_secs(2)), Err(TOO_LARGE));
    let _ = stream_handle.join().unwrap();

    assert_eq!(
        fetch_signed_notice("http://updates.example.org/reference-library-latest.json", 1024, Duration::from_secs(1)),
        Err(BAD_BASE_URL)
    );
}
