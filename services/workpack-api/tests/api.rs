#![allow(clippy::unwrap_used, clippy::expect_used, reason = "a panic in a test is a failed assertion")]

mod common;

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Duration;

use axum::body::{Body, Bytes};
use axum::http::{Method, Request, StatusCode, header};
use common::{Device, NOW, Org, bytes, json, signed, team_workpack, workpack};
use http_body_util::BodyExt as _;
use kotev_app::ports::ObjectName as ClientName;
use kotev_crypto::digest;
use kotev_crypto::directory::{self, MAX_DIRECTORY_BYTES};
use kotev_crypto::grant::{self, MAX_GRANT_BYTES};
use kotev_domain::ids::{DeviceId, EventId, WorkpackId};
use kotev_domain::tender::Sha256Hex;
use kotev_testkit::fixtures::{self, id};
use kotev_workpack_api::api::{
    IDLE_TIMEOUT, INDEX_PAGE, MAX_CONCURRENT_REQUESTS, REQUEST_TIMEOUT, REQUESTS_PER_DEVICE, ROOM_TIMEOUT, SLOWEST_LINK,
};
use kotev_workpack_api::auth::{
    CONTENT_SHA256_HEADER, DEVICE_HEADER, MAX_CLOCK_SKEW_MS, SIGNATURE_HEADER, TIMESTAMP_HEADER,
};
use kotev_workpack_api::{App, IndexEntry, MemoryStore, ObjectName, Put, Registry, Store, StoreError, router};
use tokio::task::JoinHandle;
use tower::ServiceExt as _;

fn org() -> Org {
    Org::new(Arc::new(MemoryStore::new()))
}

fn event_path(workpack_id: WorkpackId, event_id: EventId) -> String {
    format!("/v1/workpacks/{workpack_id}/events/{event_id}")
}

fn index_path(workpack_id: WorkpackId) -> String {
    format!("/v1/workpacks/{workpack_id}/index")
}

#[tokio::test]
async fn fr_103_a_member_device_stores_and_fetches_an_event() {
    let org = org();
    let event = org.first_event();
    let sealed = org.seal(&event);
    let path = event_path(team_workpack(), event.meta.event_id);

    let put = org.call(&org.bid_manager, Method::PUT, &path, sealed.clone()).await;
    assert_eq!(put.status(), StatusCode::CREATED);

    // Another member's PC fetches what the Bid Manager's PC uploaded.
    let get = org.call(&org.hse_lead, Method::GET, &path, Vec::new()).await;
    assert_eq!(get.status(), StatusCode::OK);
    assert_eq!(get.headers()[header::CONTENT_TYPE], "application/octet-stream");
    assert_eq!(bytes(get).await, sealed);

    let index = json(org.call(&org.hse_lead, Method::GET, &index_path(team_workpack()), Vec::new()).await).await;
    assert_eq!(
        index,
        serde_json::json!({
            "items": [{ "name": format!("events/{}.json", event.meta.event_id), "size": sealed.len(), "stored_at": NOW }],
            "next": null,
        })
    );
}

#[tokio::test]
async fn a_missing_object_is_404_for_a_member() {
    let org = org();
    let path = event_path(team_workpack(), fixtures::event(9_999));
    assert_eq!(org.call(&org.hse_lead, Method::GET, &path, Vec::new()).await.status(), StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn objects_are_immutable_an_identical_upload_is_200_and_different_bytes_are_409() {
    let org = org();
    let event = org.first_event();
    let (first, resealed) = (org.seal(&event), org.seal(&event));
    assert_ne!(first, resealed, "a second sealing draws a new nonce, so the bytes differ");
    let wp = team_workpack();
    // Sealing a grant draws fresh randomness too, so a second grant for a slot has other bytes.
    let device_grant = |()| org.grant(wp, 3, &org.authority, Some(&org.hse_lead));
    let recovery_grant = |()| org.grant(wp, 3, &org.authority, None);
    let cases: [(String, Vec<u8>, Vec<u8>); 3] = [
        (event_path(wp, event.meta.event_id), first, resealed),
        (device_grant(()).0, device_grant(()).1, device_grant(()).1),
        (recovery_grant(()).0, recovery_grant(()).1, recovery_grant(()).1),
    ];
    for (path, original, other) in cases {
        let put = |body: Vec<u8>| org.call(&org.bid_manager, Method::PUT, &path, body);
        assert_eq!(put(original.clone()).await.status(), StatusCode::CREATED, "{path}");
        assert_eq!(put(original.clone()).await.status(), StatusCode::OK, "{path}");
        let conflict = put(other).await;
        assert_eq!(conflict.status(), StatusCode::CONFLICT, "{path}");
        assert_eq!(bytes(conflict).await, br#"{"error":"conflict"}"#);
        let stored = org.call(&org.bid_manager, Method::GET, &path, Vec::new()).await;
        assert_eq!(bytes(stored).await, original, "{path}");
    }
}

/// A section object is named by the hash of its bytes, so other bytes under a held name are
/// not a conflict to resolve: the host refuses them with no key, as it refuses any bytes under a
/// name they do not hash to. So does an envelope stored under another event's name.
#[tokio::test]
async fn f6_f3_a_host_refuses_bytes_under_a_name_that_is_not_their_hash() {
    let org = org();
    let wp = team_workpack();
    let named = kotev_crypto::names::version_id(b"sealed v1");
    let object_path = format!("/v1/workpacks/{wp}/objects/{named}");
    assert_eq!(
        org.call(&org.bid_manager, Method::PUT, &object_path, b"sealed v1".to_vec()).await.status(),
        StatusCode::CREATED
    );
    assert_eq!(
        org.call(&org.bid_manager, Method::PUT, &object_path, b"sealed v1".to_vec()).await.status(),
        StatusCode::OK
    );
    assert_eq!(
        org.call(&org.bid_manager, Method::PUT, &object_path, b"sealed v2".to_vec()).await.status(),
        StatusCode::BAD_REQUEST
    );
    let decoy = format!("/v1/workpacks/{wp}/objects/{}", fixtures::version(77));
    assert_eq!(
        org.call(&org.bid_manager, Method::PUT, &decoy, b"THE INSIDER'S TEXT".to_vec()).await.status(),
        StatusCode::BAD_REQUEST
    );
    assert_eq!(org.call(&org.bid_manager, Method::GET, &decoy, Vec::new()).await.status(), StatusCode::NOT_FOUND);
    let stored = org.call(&org.bid_manager, Method::GET, &object_path, Vec::new()).await;
    assert_eq!(bytes(stored).await, b"sealed v1");

    let envelope = org.seal(&org.first_event());
    let elsewhere = event_path(wp, fixtures::event(9_999));
    assert_eq!(org.call(&org.bid_manager, Method::PUT, &elsewhere, envelope).await.status(), StatusCode::BAD_REQUEST);
    assert_eq!(org.call(&org.bid_manager, Method::GET, &elsewhere, Vec::new()).await.status(), StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn key_grants_are_listed_under_the_names_the_client_uses() {
    let org = org();
    let wp = team_workpack();
    let device = org.world.device(org.world.hse_lead);
    for (path, grant) in [org.grant(wp, 3, &org.authority, Some(&org.hse_lead)), org.grant(wp, 3, &org.authority, None)]
    {
        assert_eq!(org.call(&org.authority, Method::PUT, &path, grant).await.status(), StatusCode::CREATED);
    }
    let index = json(org.call(&org.authority, Method::GET, &index_path(wp), Vec::new()).await).await;
    let names: Vec<&str> =
        index["items"].as_array().unwrap().iter().map(|item| item["name"].as_str().unwrap()).collect();
    assert_eq!(names, [format!("keys/3-{device}.json"), "keys/3-recovery.json".to_owned()]);
}

#[tokio::test]
async fn a_non_member_gets_the_same_refusal_whether_or_not_the_workpack_exists() {
    let org = org();
    let event = org.first_event();
    let path = event_path(team_workpack(), event.meta.event_id);
    assert_eq!(org.call(&org.bid_manager, Method::PUT, &path, org.seal(&event)).await.status(), StatusCode::CREATED);

    // The outsider is a registered device: it is served in its own Work Pack.
    let own = org.call(&org.outsider, Method::GET, &index_path(workpack(51)), Vec::new()).await;
    assert_eq!(own.status(), StatusCode::OK);

    let mut refusals = Vec::new();
    for wp in [team_workpack(), workpack(52)] {
        for (method, path) in [
            (Method::GET, index_path(wp)),
            (Method::GET, event_path(wp, event.meta.event_id)),
            (Method::PUT, format!("/v1/workpacks/{wp}/objects/{}", fixtures::version(77))),
            (Method::DELETE, format!("/v1/workpacks/{wp}")),
        ] {
            let response = org.call(&org.outsider, method, &path, Vec::new()).await;
            let headers = format!("{:?}", response.headers());
            refusals.push((response.status(), headers, bytes(response).await));
        }
    }
    let (existing, unknown) = refusals.split_at(4);
    assert_eq!(existing, unknown);
    for (status, _, body) in existing {
        assert_eq!(*status, StatusCode::FORBIDDEN);
        assert_eq!(body, br#"{"error":"forbidden"}"#);
    }
}

#[tokio::test]
async fn a_request_without_valid_credentials_is_refused() {
    let org = org();
    let path = index_path(team_workpack());
    let good = || signed(&org.hse_lead, Method::GET, &path, Vec::new(), NOW);
    assert_eq!(org.send(good()).await.status(), StatusCode::OK);

    let unsigned = Request::builder().uri(&path).body(Body::empty()).unwrap();
    let mut other_key = signed(&org.finance_lead, Method::GET, &path, Vec::new(), NOW);
    other_key.headers_mut().insert(DEVICE_HEADER, org.hse_lead.id().to_string().parse().unwrap());
    let mut unknown_device = good();
    unknown_device.headers_mut().insert(DEVICE_HEADER, id::<DeviceId>(4_242).to_string().parse().unwrap());
    let mut doubled = good();
    doubled.headers_mut().append(TIMESTAMP_HEADER, NOW.to_string().parse().unwrap());
    let mut upper_case_device = good();
    upper_case_device
        .headers_mut()
        .insert(DEVICE_HEADER, org.hse_lead.id().to_string().to_uppercase().parse().unwrap());
    let mut without_the_hash = good();
    without_the_hash.headers_mut().remove(CONTENT_SHA256_HEADER);
    let mut short_signature = good();
    short_signature.headers_mut().insert(SIGNATURE_HEADER, "AAAA".parse().unwrap());

    for (case, request) in [
        ("no headers", unsigned),
        ("signed with another device's key", other_key),
        ("unregistered device", unknown_device),
        ("timestamp sent twice", doubled),
        ("device ID in another spelling", upper_case_device),
        ("no hash of the body", without_the_hash),
        ("signature of the wrong length", short_signature),
    ] {
        let response = org.send(request).await;
        assert_eq!(response.status(), StatusCode::UNAUTHORIZED, "{case}");
        assert_eq!(response.headers()[header::WWW_AUTHENTICATE], "KotevSignature", "{case}");
        assert_eq!(bytes(response).await, br#"{"error":"unauthenticated"}"#, "{case}");
    }
}

#[tokio::test]
async fn a_timestamp_more_than_five_minutes_from_the_server_clock_is_refused() {
    let org = org();
    let path = index_path(team_workpack());
    for (timestamp, expected) in [
        (NOW - MAX_CLOCK_SKEW_MS, StatusCode::OK),
        (NOW + MAX_CLOCK_SKEW_MS, StatusCode::OK),
        (NOW - MAX_CLOCK_SKEW_MS - 1, StatusCode::UNAUTHORIZED),
        (NOW + MAX_CLOCK_SKEW_MS + 1, StatusCode::UNAUTHORIZED),
    ] {
        let response = org.send(signed(&org.hse_lead, Method::GET, &path, Vec::new(), timestamp)).await;
        assert_eq!(response.status(), expected, "{timestamp}");
    }
}

/// The answer says that the clock is the reason, also to a device that nobody listed, so it tells nobody who is listed.
#[tokio::test]
async fn adr_0098_a_refusal_for_the_clock_says_so_and_does_not_tell_which_device_is_listed() {
    let org = org();
    let path = index_path(team_workpack());
    let late = NOW - MAX_CLOCK_SKEW_MS - 1;
    let mut nobody = signed(&org.hse_lead, Method::GET, &path, Vec::new(), late);
    nobody.headers_mut().insert(DEVICE_HEADER, id::<DeviceId>(4_242).to_string().parse().unwrap());
    for request in [signed(&org.hse_lead, Method::GET, &path, Vec::new(), late), nobody] {
        let response = org.send(request).await;
        assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
        assert_eq!(response.headers()[header::WWW_AUTHENTICATE], r#"KotevSignature error="clock_skew""#);
        assert_eq!(bytes(response).await, br#"{"error":"clock_skew"}"#);
    }
}

#[tokio::test]
async fn a_replayed_request_with_an_altered_body_is_refused() {
    let org = org();
    let path = format!("/v1/workpacks/{}/objects/{}", team_workpack(), fixtures::version(77));
    let original = signed(&org.hse_lead, Method::PUT, &path, b"sealed v1".to_vec(), NOW);
    let (parts, _) = original.into_parts();
    let altered = Request::from_parts(parts, Body::from("sealed v2"));

    assert_eq!(org.send(altered).await.status(), StatusCode::UNAUTHORIZED);
    let fetched = org.call(&org.hse_lead, Method::GET, &path, Vec::new()).await;
    assert_eq!(fetched.status(), StatusCode::NOT_FOUND, "nothing was stored");
}

#[tokio::test]
async fn a_request_signed_for_another_path_query_or_method_is_refused() {
    let org = org();
    let wp = team_workpack();
    let event = org.first_event();
    let sealed = org.seal(&event);
    let stored = event_path(wp, event.meta.event_id);
    assert_eq!(org.call(&org.bid_manager, Method::PUT, &stored, sealed).await.status(), StatusCode::CREATED);

    let resend = |signed_method: Method, signed_path: &str, sent_method: Method, sent_path: &str| {
        let (mut parts, body) = signed(&org.hse_lead, signed_method, signed_path, Vec::new(), NOW).into_parts();
        parts.method = sent_method;
        parts.uri = sent_path.parse().unwrap();
        Request::from_parts(parts, body)
    };
    for (case, request) in [
        ("another object", resend(Method::GET, &event_path(wp, fixtures::event(9_999)), Method::GET, &stored)),
        ("another query", resend(Method::GET, &format!("{}?after=1", index_path(wp)), Method::GET, &index_path(wp))),
        (
            "another method",
            resend(Method::GET, &format!("/v1/workpacks/{wp}"), Method::DELETE, &format!("/v1/workpacks/{wp}")),
        ),
    ] {
        assert_eq!(org.send(request).await.status(), StatusCode::UNAUTHORIZED, "{case}");
    }
}

#[tokio::test]
async fn an_envelope_is_refused_unless_a_device_of_the_workpack_signed_it_for_this_name() {
    let org = org();
    let event = org.first_event();
    let sealed = org.seal(&event);
    let event_id = event.meta.event_id;

    for (case, device, path, body, expected) in [
        (
            "for another work pack",
            &org.bid_manager,
            event_path(workpack(51), event_id),
            sealed.clone(),
            StatusCode::BAD_REQUEST,
        ),
        (
            "under another event ID",
            &org.bid_manager,
            event_path(team_workpack(), fixtures::event(9_999)),
            sealed.clone(),
            StatusCode::BAD_REQUEST,
        ),
        (
            "not an envelope",
            &org.bid_manager,
            event_path(team_workpack(), event_id),
            b"{}".to_vec(),
            StatusCode::BAD_REQUEST,
        ),
    ] {
        assert_eq!(org.call(device, Method::PUT, &path, body).await.status(), expected, "{case}");
    }

    let mut forged: serde_json::Value = serde_json::from_slice(&sealed).unwrap();
    forged["ciphertext"] = "AAAAAAAAAAAAAAAAAAAAAA==".into();
    let forged = serde_json::to_vec(&forged).unwrap();
    let response = org.call(&org.bid_manager, Method::PUT, &event_path(team_workpack(), event_id), forged).await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST, "a ciphertext the author did not sign");

    let index = json(org.call(&org.bid_manager, Method::GET, &index_path(team_workpack()), Vec::new()).await).await;
    assert_eq!(index["items"], serde_json::json!([]), "nothing refused was stored");
    let response = org.call(&org.bid_manager, Method::PUT, &event_path(team_workpack(), event_id), sealed).await;
    assert_eq!(response.status(), StatusCode::CREATED, "the author's own upload is accepted");
}

/// After a restore the PC that wrote an event can be lost, or its key holder can have left. Any member puts the
/// signed envelope back, and nobody can put anything under a name that no device of the tender signed.
#[tokio::test]
async fn adr_0090_a_member_puts_back_an_event_that_another_pc_of_the_tender_wrote() {
    let org = org();
    let event = org.first_event();
    let sealed = org.seal(&event);
    let path = event_path(team_workpack(), event.meta.event_id);
    let outsider = org.call(&org.outsider, Method::PUT, &path, sealed.clone()).await;
    assert_eq!(outsider.status(), StatusCode::FORBIDDEN, "not a member");
    let put_back = org.call(&org.hse_lead, Method::PUT, &path, sealed.clone()).await;
    assert_eq!(put_back.status(), StatusCode::CREATED);

    let registry = |former: &[DeviceId]| {
        let devices: Vec<_> =
            [&org.authority, &org.bid_manager, &org.hse_lead].iter().map(|d| d.identity.public().unwrap()).collect();
        let file = serde_json::json!({ "devices": devices, "workpacks": [{
            "workpack_id": team_workpack(),
            "authority_device_id": org.authority.id(),
            "team_device_ids": [org.hse_lead.id()],
            "former_device_ids": former,
        }]});
        Registry::from_json(&serde_json::to_vec(&file).unwrap()).unwrap()
    };
    for (former, expected) in [(vec![], StatusCode::FORBIDDEN), (vec![org.bid_manager.id()], StatusCode::CREATED)] {
        let restored = router(App::new(registry(&former), Arc::new(MemoryStore::new()), Arc::new(|| NOW)));
        let send = |device, method, body| restored.clone().oneshot(signed(device, method, &path, body, NOW));
        let own = send(&org.bid_manager, Method::GET, Vec::new()).await.unwrap();
        assert_eq!(own.status(), StatusCode::FORBIDDEN, "a PC that left asks for nothing any more");
        let put_back = send(&org.hse_lead, Method::PUT, sealed.clone()).await.unwrap();
        assert_eq!(put_back.status(), expected, "former: {former:?}");
    }
}

async fn index_names(org: &Org, wp: WorkpackId) -> Vec<String> {
    let index = json(org.call(&org.authority, Method::GET, &index_path(wp), Vec::new()).await).await;
    index["items"].as_array().unwrap().iter().map(|item| item["name"].as_str().unwrap().to_owned()).collect()
}

#[tokio::test]
async fn a_key_grant_is_refused_unless_a_device_of_the_workpack_signed_it_for_exactly_that_path() {
    let org = org();
    let wp = team_workpack();
    let (path, genuine) = org.grant(wp, 2, &org.authority, Some(&org.hse_lead));
    let (recovery_path, for_recovery) = org.grant(wp, 2, &org.authority, None);
    let (next_epoch_path, _) = org.grant(wp, 3, &org.authority, Some(&org.hse_lead));
    let (other_device_path, _) = org.grant(wp, 2, &org.authority, Some(&org.finance_lead));
    let (_, of_another_workpack) = org.grant(workpack(51), 2, &org.authority, Some(&org.hse_lead));
    // The outsider is registered, and a member of Work Pack 51 only.
    let (_, by_a_non_member) = org.grant(wp, 2, &org.outsider, Some(&org.hse_lead));
    let mut altered = genuine.clone();
    let at = altered.windows(10).position(|w| w == b"\"sealed\":\"").unwrap() + 10;
    altered[at] = if altered[at] == b'A' { b'B' } else { b'A' };

    let cases: [(&str, &str, Vec<u8>, StatusCode); 8] = [
        ("under another epoch's path", &next_epoch_path, genuine.clone(), StatusCode::BAD_REQUEST),
        ("under another device's path", &other_device_path, genuine.clone(), StatusCode::BAD_REQUEST),
        ("a device grant under the recovery path", &recovery_path, genuine.clone(), StatusCode::BAD_REQUEST),
        ("a recovery grant under a device path", &path, for_recovery, StatusCode::BAD_REQUEST),
        ("a grant of another Work Pack", &path, of_another_workpack, StatusCode::BAD_REQUEST),
        ("signed by a device outside the Work Pack", &path, by_a_non_member, StatusCode::FORBIDDEN),
        ("one byte of the sealed key changed", &path, altered, StatusCode::BAD_REQUEST),
        ("not a grant", &path, b"sealed key".to_vec(), StatusCode::BAD_REQUEST),
    ];
    for (case, path, body, refusal) in cases {
        let response = org.call(&org.bid_manager, Method::PUT, path, body).await;
        assert_eq!(response.status(), refusal, "{case}");
    }
    assert_eq!(index_names(&org, wp).await, Vec::<String>::new(), "nothing refused was stored");

    let stored = org.call(&org.finance_lead, Method::PUT, &path, genuine.clone()).await;
    assert_eq!(stored.status(), StatusCode::CREATED);
    assert_eq!(bytes(org.call(&org.hse_lead, Method::GET, &path, Vec::new()).await).await, genuine);
}

#[tokio::test]
async fn adr_0046_a_key_grant_is_stored_only_from_a_device_that_may_grant_its_epoch() {
    let org = org();
    let wp = team_workpack();
    let creation = Some(org.creation());
    let (hse, finance) = (Some(&org.hse_lead), Some(&org.finance_lead));
    let refused = [
        ("a member grants the first key", org.grant(wp, 1, &org.hse_lead, finance)),
        ("a member grants a later key", org.grant(wp, 2, &org.hse_lead, finance)),
        ("a member fills a recovery slot", org.grant(wp, 2, &org.hse_lead, None)),
        ("a member claims the creating PC's proof", org.grant_proving(wp, 1, &org.hse_lead, finance, creation)),
        ("the creating PC grants a later key", org.grant_proving(wp, 2, &org.bid_manager, hse, creation)),
        ("the creating PC grants without its proof", org.grant(wp, 1, &org.bid_manager, hse)),
        ("the Authority grants epoch 0", org.grant(wp, 0, &org.authority, hse)),
    ];
    for (case, (path, body)) in refused {
        let response = org.call(&org.finance_lead, Method::PUT, &path, body).await;
        assert_eq!(response.status(), StatusCode::FORBIDDEN, "{case}");
    }
    assert_eq!(index_names(&org, wp).await, Vec::<String>::new(), "nothing refused was stored");

    let (first_key, by_creator) = org.grant_proving(wp, 1, &org.bid_manager, hse, creation);
    let (later_key, by_authority) = org.grant(wp, 2, &org.authority, hse);
    for (path, body) in [(&first_key, by_creator), (&later_key, by_authority)] {
        assert_eq!(org.call(&org.finance_lead, Method::PUT, path, body).await.status(), StatusCode::CREATED, "{path}");
    }

    let event = org.first_event();
    let stored = org.call(&org.bid_manager, Method::PUT, &event_path(wp, event.meta.event_id), org.seal(&event)).await;
    assert_eq!(stored.status(), StatusCode::CREATED);
    let (late, by_creator) = org.grant_proving(wp, 1, &org.bid_manager, finance, creation);
    let response = org.call(&org.bid_manager, Method::PUT, &late, by_creator).await;
    assert_eq!(
        response.status(),
        StatusCode::FORBIDDEN,
        "the creating PC grants only until its creation event is stored"
    );
    let (_, by_authority) = org.grant(wp, 1, &org.authority, finance);
    assert_eq!(org.call(&org.bid_manager, Method::PUT, &late, by_authority).await.status(), StatusCode::CREATED);
}

#[tokio::test]
async fn adr_0046_the_server_stores_a_grant_exactly_when_a_pc_would_keep_its_key() {
    let wp = team_workpack();
    let mut kept = 0;
    for granter in 0..3 {
        for epoch in 0..3 {
            for proving in [false, true] {
                let org = org();
                let granter = [&org.authority, &org.bid_manager, &org.hse_lead][granter];
                let creation = proving.then(|| org.creation());
                let (path, bytes) = org.grant_proving(wp, epoch, granter, Some(&org.finance_lead), creation);
                let authority_key = org.authority.identity.public().unwrap().ed25519_public;
                let directory = directory::verify(&org.directory(1, &org.authority), &authority_key, 0).unwrap();
                let slot = ClientName::key_grant(epoch, org.finance_lead.id());
                let pc_keeps = grant::may_grant(&directory, &grant::verify(&bytes, &slot, wp, &directory).unwrap());
                let stored = org.call(&org.hse_lead, Method::PUT, &path, bytes).await.status() == StatusCode::CREATED;
                assert_eq!(stored, pc_keeps, "granter {}, epoch {epoch}, proof {proving}", granter.id());
                kept += usize::from(pc_keeps);
            }
        }
    }
    assert_eq!(kept, 5, "the Authority's epochs 1 and 2 with and without a proof, and the creating PC's first key");
}

/// An admitted limit of ADR-0053, pinned so that it is seen if it moves. A PC keeps a later key
/// that a team PC granted to the Authority device's own slot. The server's rule did not change, so
/// it refuses that grant, and a new Authority PC gets a later key here from the recovery slot alone.
#[tokio::test]
async fn adr_0053_the_server_still_refuses_a_team_pcs_grant_of_a_later_key_to_the_authoritys_slot() {
    let org = org();
    let wp = team_workpack();
    let (path, bytes) = org.grant(wp, 2, &org.bid_manager, Some(&org.authority));
    let authority_key = org.authority.identity.public().unwrap().ed25519_public;
    let directory = directory::verify(&org.directory(1, &org.authority), &authority_key, 0).unwrap();
    let slot = ClientName::key_grant(2, org.authority.id());
    assert!(
        grant::may_grant(&directory, &grant::verify(&bytes, &slot, wp, &directory).unwrap()),
        "control: a PC would keep this key"
    );
    assert_eq!(org.call(&org.bid_manager, Method::PUT, &path, bytes).await.status(), StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn adr_0046_a_member_can_neither_set_aside_nor_replace_a_grant_or_an_event_a_pc_holds() {
    let org = org();
    let wp = team_workpack();
    let event = org.first_event();
    let (grant_path, grant) = org.grant(wp, 2, &org.authority, Some(&org.hse_lead));
    let (_, other_grant) = org.grant(wp, 2, &org.authority, Some(&org.hse_lead));
    let held =
        [(event_path(wp, event.meta.event_id), org.seal(&event), org.seal(&event)), (grant_path, grant, other_grant)];
    for (path, original, other) in held {
        assert_eq!(
            org.call(&org.bid_manager, Method::PUT, &path, original.clone()).await.status(),
            StatusCode::CREATED
        );
        let replaced = org.call(&org.finance_lead, Method::PUT, &path, other).await;
        assert!(replaced.status() == StatusCode::CONFLICT || replaced.status() == StatusCode::FORBIDDEN, "{path}");
        let set_aside = org.call(&org.authority, Method::DELETE, &set_aside_path(&path, &original), Vec::new()).await;
        assert_eq!(set_aside.status(), StatusCode::FORBIDDEN, "DELETE {path}");
        let removed = org.call(&org.authority, Method::POST, &path, original.clone()).await;
        assert_eq!(removed.status(), StatusCode::METHOD_NOT_ALLOWED, "POST {path}");
        assert_eq!(bytes(org.call(&org.hse_lead, Method::GET, &path, Vec::new()).await).await, original, "{path}");
    }
}

fn set_aside_path(path: &str, bytes: &[u8]) -> String {
    format!("{path}?seen={}", Sha256Hex::from_digest(digest::sha256(bytes)).as_str())
}

/// A PC that the operator took out of the registry cannot ask for anything, so what is sealed for it would stay.
#[tokio::test]
async fn adr_0086_the_authoritys_pc_takes_out_a_grant_of_a_pc_that_the_registry_no_longer_lists() {
    let org = org();
    let wp = team_workpack();
    let (path, grant) = org.grant(wp, 2, &org.authority, Some(&org.outsider));
    assert_eq!(org.call(&org.authority, Method::PUT, &path, grant.clone()).await.status(), StatusCode::CREATED);
    for device in [&org.hse_lead, &org.bid_manager, &org.outsider] {
        let refused = org.call(device, Method::DELETE, &set_aside_path(&path, &grant), Vec::new()).await;
        assert_eq!(refused.status(), StatusCode::FORBIDDEN, "{}", device.id());
    }
    let taken = org.call(&org.authority, Method::DELETE, &set_aside_path(&path, &grant), Vec::new()).await;
    assert_eq!(taken.status(), StatusCode::NO_CONTENT);
    assert_eq!(index_names(&org, wp).await, Vec::<String>::new());
}

#[tokio::test]
async fn adr_0050_a_device_sets_aside_only_a_grant_in_its_own_slot_and_only_the_bytes_it_saw() {
    let org = org();
    let wp = team_workpack();
    let (hse, creation) = (Some(&org.hse_lead), Some(org.creation()));
    let (to_hse, by_creator) = org.grant_proving(wp, 1, &org.bid_manager, hse, creation);
    let event = org.first_event();
    let held = [
        (to_hse.clone(), by_creator.clone()),
        (event_path(wp, event.meta.event_id), org.seal(&event)),
        (format!("/v1/workpacks/{wp}/directory/1"), org.directory(1, &org.authority)),
    ];
    for (path, body) in &held {
        assert_eq!(org.call(&org.bid_manager, Method::PUT, path, body.clone()).await.status(), StatusCode::CREATED);
    }
    let names = index_names(&org, wp).await;
    let others = [&org.authority, &org.bid_manager, &org.finance_lead, &org.outsider];
    for device in others.into_iter().chain([&org.hse_lead]) {
        for (path, body) in held.iter().filter(|(path, _)| device.id() != org.hse_lead.id() || *path != to_hse) {
            let refused = org.call(device, Method::DELETE, &set_aside_path(path, body), Vec::new()).await;
            assert_eq!(refused.status(), StatusCode::FORBIDDEN, "{} sets aside {path}", device.id());
        }
    }
    let hash = Sha256Hex::from_digest(digest::sha256(&by_creator)).as_str().to_owned();
    for query in ["", "?seen=", "?seen=00", "?other=00", &format!("?seen={}", hash.to_uppercase())] {
        let malformed = org.call(&org.hse_lead, Method::DELETE, &format!("{to_hse}{query}"), Vec::new()).await;
        assert_eq!(malformed.status(), StatusCode::BAD_REQUEST, "{query:?}");
    }
    assert_eq!(index_names(&org, wp).await, names, "nothing was set aside");

    let other = org.call(&org.hse_lead, Method::DELETE, &set_aside_path(&to_hse, b"another grant"), Vec::new()).await;
    assert_eq!(other.status(), StatusCode::NO_CONTENT);
    assert_eq!(bytes(org.call(&org.hse_lead, Method::GET, &to_hse, Vec::new()).await).await, by_creator);
    for again in [false, true] {
        let set_aside =
            org.call(&org.hse_lead, Method::DELETE, &set_aside_path(&to_hse, &by_creator), Vec::new()).await;
        assert_eq!(set_aside.status(), StatusCode::NO_CONTENT, "again: {again}");
    }
    assert_eq!(org.call(&org.hse_lead, Method::GET, &to_hse, Vec::new()).await.status(), StatusCode::NOT_FOUND);
    assert_eq!(index_names(&org, wp).await.len(), names.len() - 1);

    let response = org.call(&org.bid_manager, Method::PUT, &to_hse, by_creator).await;
    assert_eq!(response.status(), StatusCode::FORBIDDEN, "the creating PC's window closed with its creation");
    let (_, granted_again) = org.grant(wp, 1, &org.authority, hse);
    assert_eq!(org.call(&org.finance_lead, Method::PUT, &to_hse, granted_again).await.status(), StatusCode::CREATED);
}

#[tokio::test]
async fn adr_0016_a_directory_is_stored_only_when_the_authority_device_signed_it_under_its_serial() {
    let org = org();
    let wp = team_workpack();
    let path = |serial: u64| format!("/v1/workpacks/{wp}/directory/{serial}");
    let genuine = org.directory(4, &org.authority);
    // A team PC lists itself as the Authority and signs that list with its own key.
    let coup = org.directory(4, &org.bid_manager);
    let mut altered = genuine.clone();
    let at = altered.windows(9).position(|w| w == b"\"serial\":").unwrap() + 9;
    altered[at] = b'5';

    assert_eq!(org.call(&org.outsider, Method::PUT, &path(4), genuine.clone()).await.status(), StatusCode::FORBIDDEN);
    let cases: [(&str, u64, Vec<u8>, StatusCode); 5] = [
        ("signed by another device", 4, coup, StatusCode::BAD_REQUEST),
        ("under another serial", 5, genuine.clone(), StatusCode::BAD_REQUEST),
        ("the serial changed after signing", 5, altered, StatusCode::BAD_REQUEST),
        ("not a directory", 4, b"{}".to_vec(), StatusCode::BAD_REQUEST),
        ("larger than a directory may be", 4, vec![b' '; MAX_DIRECTORY_BYTES + 1], StatusCode::PAYLOAD_TOO_LARGE),
    ];
    for (case, serial, body, refusal) in cases {
        let response = org.call(&org.bid_manager, Method::PUT, &path(serial), body).await;
        assert_eq!(response.status(), refusal, "{case}");
    }
    assert_eq!(index_names(&org, wp).await, Vec::<String>::new(), "nothing refused was stored");

    assert_eq!(org.call(&org.bid_manager, Method::PUT, &path(4), genuine.clone()).await.status(), StatusCode::CREATED);
    assert_eq!(org.call(&org.authority, Method::PUT, &path(4), genuine.clone()).await.status(), StatusCode::OK);
    let newer = org.directory(5, &org.authority);
    assert_eq!(org.call(&org.authority, Method::PUT, &path(5), newer).await.status(), StatusCode::CREATED);
    assert_eq!(bytes(org.call(&org.hse_lead, Method::GET, &path(4), Vec::new()).await).await, genuine);
    assert_eq!(index_names(&org, wp).await, ["directory/4.json", "directory/5.json"]);
    assert_eq!(org.call(&org.outsider, Method::GET, &path(4), Vec::new()).await.status(), StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn an_oversized_body_is_refused_before_it_is_read() {
    let org = org();
    let device = org.world.device(org.world.hse_lead);
    let path = format!("/v1/workpacks/{}/keys/1/{device}", team_workpack());

    let pulled = Arc::new(AtomicUsize::new(0));
    let counter = Arc::clone(&pulled);
    let chunks = futures_util::stream::iter((0..1_000).map(move |_| {
        counter.fetch_add(1, Ordering::SeqCst);
        Ok::<_, std::convert::Infallible>(Bytes::from(vec![0u8; 16 * 1024]))
    }));
    let (mut parts, _) = signed(&org.bid_manager, Method::PUT, &path, Vec::new(), NOW).into_parts();
    parts.headers.insert(header::CONTENT_LENGTH, 1024.into());
    let response = org.send(Request::from_parts(parts.clone(), Body::from_stream(chunks))).await;
    assert_eq!(response.status(), StatusCode::PAYLOAD_TOO_LARGE, "more than it declared");
    assert_eq!(pulled.load(Ordering::SeqCst), 1);

    for (length, expected, error) in [
        (Some(MAX_GRANT_BYTES + 1), StatusCode::PAYLOAD_TOO_LARGE, "too_large"),
        (None, StatusCode::LENGTH_REQUIRED, "length_required"),
    ] {
        let mut parts = parts.clone();
        parts.headers.remove(header::CONTENT_LENGTH);
        parts.headers.extend(length.map(|length| (header::CONTENT_LENGTH, length.into())));
        let unread = Body::from_stream(futures_util::stream::once(async {
            panic!("the body was read") as Result<Bytes, std::convert::Infallible>
        }));
        let response = org.send(Request::from_parts(parts, unread)).await;
        assert_eq!(response.status(), expected);
        assert_eq!(bytes(response).await, format!(r#"{{"error":"{error}"}}"#).into_bytes());
    }

    // A body of exactly the limit passes the size check. It is then judged as a grant.
    let at_limit = org.call(&org.bid_manager, Method::PUT, &path, vec![7; MAX_GRANT_BYTES]).await;
    assert_eq!(at_limit.status(), StatusCode::BAD_REQUEST, "not too large, and not a grant");
}

#[tokio::test]
async fn fr_88_only_the_authority_device_deletes_a_workpack_and_then_nothing_can_be_fetched() {
    let org = org();
    let wp = team_workpack();
    let event = org.first_event();
    let path = event_path(wp, event.meta.event_id);
    assert_eq!(org.call(&org.bid_manager, Method::PUT, &path, org.seal(&event)).await.status(), StatusCode::CREATED);
    let delete = format!("/v1/workpacks/{wp}");

    for team in [&org.bid_manager, &org.hse_lead] {
        assert_eq!(org.call(team, Method::DELETE, &delete, Vec::new()).await.status(), StatusCode::FORBIDDEN);
    }
    assert_eq!(org.call(&org.hse_lead, Method::GET, &path, Vec::new()).await.status(), StatusCode::OK);

    assert_eq!(org.call(&org.authority, Method::DELETE, &delete, Vec::new()).await.status(), StatusCode::NO_CONTENT);
    assert_eq!(org.call(&org.hse_lead, Method::GET, &path, Vec::new()).await.status(), StatusCode::NOT_FOUND);
    let index = json(org.call(&org.hse_lead, Method::GET, &index_path(wp), Vec::new()).await).await;
    assert_eq!(index, serde_json::json!({ "items": [], "next": null }));
    let late = org.call(&org.bid_manager, Method::PUT, &path, org.seal(&event)).await;
    assert_eq!(late.status(), StatusCode::GONE, "a straggling upload does not bring the Work Pack back");
    assert_eq!(org.call(&org.authority, Method::DELETE, &delete, Vec::new()).await.status(), StatusCode::NO_CONTENT);

    let other = org.call(&org.outsider, Method::GET, &index_path(workpack(51)), Vec::new()).await;
    assert_eq!(other.status(), StatusCode::OK, "other Work Packs are untouched");
}

#[tokio::test]
async fn the_index_pages_oldest_first_and_never_repeats_or_skips_an_entry() {
    let store = Arc::new(MemoryStore::new());
    let org = Org::new(store.clone());
    let wp = team_workpack();
    // Clock values that stand still and go backwards: the order of storing still wins.
    let mut stored = Vec::new();
    for n in 0..2_001u64 {
        let name = match n % 3 {
            0 => ObjectName::Event(fixtures::event(10_000 + n)),
            1 => ObjectName::SectionVersion(fixtures::version(10_000 + n)),
            _ => ObjectName::RecoveryGrant { epoch: u32::try_from(n).unwrap() },
        };
        assert_eq!(store.put(wp, name, b"x", NOW - (n % 7) * 3).unwrap(), Put::Created);
        stored.push(name.to_string());
    }

    let mut listed = Vec::new();
    let mut page_sizes = Vec::new();
    let mut path = index_path(wp);
    loop {
        let page = json(org.call(&org.hse_lead, Method::GET, &path, Vec::new()).await).await;
        let items = page["items"].as_array().unwrap();
        page_sizes.push(items.len());
        listed.extend(items.iter().map(|item| item["name"].as_str().unwrap().to_owned()));
        let Some(next) = page["next"].as_str() else { break };
        path = format!("{}?after={next}", index_path(wp));
    }
    assert_eq!(page_sizes, [1_000, 1_000, 1]);
    assert_eq!(listed, stored);

    for query in ["?after=", "?after=01", "?after=-1", "?cursor=1", "?after=1&after=2"] {
        let response = org.call(&org.hse_lead, Method::GET, &format!("{}{query}", index_path(wp)), Vec::new()).await;
        assert_eq!(response.status(), StatusCode::BAD_REQUEST, "{query}");
    }
}

/// A store that counts every call that reaches it, and holds each read up for a while when `slow` is set.
#[derive(Default)]
struct CountingStore {
    calls: AtomicUsize,
    slow: AtomicBool,
    inner: MemoryStore,
}

impl Store for CountingStore {
    fn put(&self, wp: WorkpackId, name: ObjectName, bytes: &[u8], now: u64) -> Result<Put, StoreError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        self.inner.put(wp, name, bytes, now)
    }
    fn get(&self, wp: WorkpackId, name: ObjectName) -> Result<Option<Vec<u8>>, StoreError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        let started = std::time::Instant::now();
        while self.slow.load(Ordering::SeqCst) && started.elapsed() < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(1));
        }
        self.inner.get(wp, name)
    }
    fn size(&self, wp: WorkpackId, name: ObjectName) -> Result<Option<u64>, StoreError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        self.inner.size(wp, name)
    }
    fn index(&self, wp: WorkpackId, after: Option<u64>, limit: usize) -> Result<Vec<IndexEntry>, StoreError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        self.inner.index(wp, after, limit)
    }
    fn set_aside(&self, wp: WorkpackId, name: ObjectName, seen: &[u8]) -> Result<(), StoreError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        self.inner.set_aside(wp, name, seen)
    }
    fn delete(&self, wp: WorkpackId) -> Result<(), StoreError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        self.inner.delete(wp)
    }
}

#[tokio::test]
async fn a_path_with_dot_dot_or_a_segment_that_is_not_a_name_never_reaches_storage() {
    let store = Arc::new(CountingStore::default());
    let org = Org::new(store.clone());
    let wp = team_workpack();
    let uuid = fixtures::event(5);
    let upper = uuid.to_string().to_uppercase();
    let version_4 = "6f1c8e0a-1b2c-4d3e-8f40-5a6b7c8d9e0f";
    for path in [
        format!("/v1/workpacks/{wp}/events/.."),
        format!("/v1/workpacks/{wp}/events/../objects/{uuid}"),
        format!("/v1/workpacks/{wp}/events/%2e%2e%2f{uuid}"),
        format!("/v1/workpacks/{wp}/events/{uuid}%2f.."),
        format!("/v1/workpacks/../events/{uuid}"),
        format!("/v1/workpacks/{upper}/events/{uuid}"),
        format!("/v1/workpacks/{wp}/events/not-a-uuid"),
        format!("/v1/workpacks/{wp}/events/{upper}"),
        format!("/v1/workpacks/{wp}/events/{version_4}"),
        format!("/v1/workpacks/{wp}/events/{uuid}.json"),
        format!("/v1/workpacks/{wp}/events/{uuid}/x"),
        format!("/v1/workpacks/{wp}/secrets/{uuid}"),
        format!("/v1/workpacks/{wp}/keys/03/recovery"),
        format!("/v1/workpacks/{wp}/keys/-1/recovery"),
        format!("/v1/workpacks/{wp}/keys/4294967296/recovery"),
        format!("/v1/workpacks/{wp}/keys/3/RECOVERY"),
        format!("/v1/workpacks/{wp}/keys/3"),
        format!("/v1/workpacks/{wp}/keys/3/recovery/x"),
        format!("/v1/workpacks/{wp}/directory/07"),
        format!("/v1/workpacks/{wp}/directory/-1"),
        format!("/v1/workpacks/{wp}/directory/+1"),
        format!("/v1/workpacks/{wp}/directory/18446744073709551616"),
        format!("/v1/workpacks/{wp}/directory/latest"),
        format!("/v1/workpacks/{wp}/directory/1.json"),
        format!("/v1/workpacks/{wp}/directory/1/x"),
        format!("/v1/workpacks/{wp}/directory"),
    ] {
        for method in [Method::PUT, Method::GET, Method::DELETE] {
            let response = org.call(&org.bid_manager, method.clone(), &path, b"x".to_vec()).await;
            assert_eq!(response.status(), StatusCode::BAD_REQUEST, "{method} {path}");
        }
    }
    assert_eq!(store.calls.load(Ordering::SeqCst), 0);

    let (good, grant) = org.grant(wp, 3, &org.authority, None);
    assert_eq!(org.call(&org.bid_manager, Method::PUT, &good, grant).await.status(), StatusCode::CREATED);
    assert_eq!(store.calls.load(Ordering::SeqCst), 1, "a well-formed path does reach storage");
}

#[tokio::test]
async fn every_response_carries_the_security_headers() {
    let org = org();
    let wp = team_workpack();
    let responses = [
        org.send(Request::builder().uri("/healthz").body(Body::empty()).unwrap()).await,
        org.send(Request::builder().uri("/nowhere").body(Body::empty()).unwrap()).await,
        org.send(Request::builder().method(Method::POST).uri("/healthz").body(Body::empty()).unwrap()).await,
        org.send(Request::builder().uri(index_path(wp)).body(Body::empty()).unwrap()).await,
        org.call(&org.hse_lead, Method::GET, &index_path(wp), Vec::new()).await,
        org.call(&org.hse_lead, Method::PUT, &format!("/v1/workpacks/{wp}/keys/1/recovery"), b"g".to_vec()).await,
        org.call(&org.outsider, Method::PUT, &format!("/v1/workpacks/{wp}/directory/1"), b"d".to_vec()).await,
    ];
    let statuses: Vec<u16> = responses.iter().map(|response| response.status().as_u16()).collect();
    assert_eq!(statuses, [200, 404, 405, 401, 200, 400, 403]);
    for response in &responses {
        let headers = response.headers();
        assert_eq!(headers[header::X_CONTENT_TYPE_OPTIONS], "nosniff");
        assert_eq!(headers[header::CACHE_CONTROL], "no-store");
        assert_eq!(headers[header::CONTENT_SECURITY_POLICY], "default-src 'none'; frame-ancestors 'none'");
        assert_eq!(headers[header::REFERRER_POLICY], "no-referrer");
        assert_eq!(headers[header::X_FRAME_OPTIONS], "DENY");
        assert_eq!(headers[header::STRICT_TRANSPORT_SECURITY], "max-age=31536000; includeSubDomains");
    }
}

#[tokio::test]
async fn healthz_needs_no_credentials_and_says_nothing_but_alive() {
    let org = org();
    let response = org.send(Request::builder().uri("/healthz").body(Body::empty()).unwrap()).await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(bytes(response).await, b"");
}

#[tokio::test]
async fn a_device_over_its_rate_is_told_to_slow_down() {
    let org = org();
    let path = index_path(team_workpack());
    for n in 0..1_000 {
        let response = org.call(&org.hse_lead, Method::GET, &path, Vec::new()).await;
        assert_eq!(response.status(), StatusCode::OK, "request {n}");
    }
    let limited = org.call(&org.hse_lead, Method::GET, &path, Vec::new()).await;
    assert_eq!(limited.status(), StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(limited.headers()[header::RETRY_AFTER], "1");
    let other = org.call(&org.finance_lead, Method::GET, &path, Vec::new()).await;
    assert_eq!(other.status(), StatusCode::OK, "the limit is per device");
}

/// A signed upload of `length` bytes of which one arrives every `pause`.
fn slow_upload(device: &Device, n: u64, length: usize, pause: Duration) -> Request<Body> {
    upload_in_pieces(device, n, length, pause, b"x")
}

/// A signed upload of `length` bytes that arrives in `piece`s, one after each `pause`.
fn upload_in_pieces(device: &Device, n: u64, length: usize, pause: Duration, piece: &'static [u8]) -> Request<Body> {
    let path = format!("/v1/workpacks/{}/objects/{}", team_workpack(), fixtures::version(n));
    let (mut parts, _) = signed(device, Method::PUT, &path, Vec::new(), NOW).into_parts();
    parts.headers.insert(header::CONTENT_LENGTH, length.into());
    let bytes = futures_util::stream::unfold(length.div_ceil(piece.len()), move |left| async move {
        tokio::time::sleep(pause).await;
        (left > 0).then(|| (Ok::<_, std::convert::Infallible>(Bytes::from_static(piece)), left - 1))
    });
    Request::from_parts(parts, Body::from_stream(bytes))
}

/// A signed upload whose body never arrives.
fn stalled_upload(device: &Device, n: u64) -> Request<Body> {
    slow_upload(device, n, 1024, Duration::MAX)
}

/// Sends `requests` side by side, and comes back once each of them waits for something.
async fn begin(org: &Org, requests: Vec<Request<Body>>) -> Vec<JoinHandle<StatusCode>> {
    let begun = requests
        .into_iter()
        .map(|request| {
            let answer = org.router.clone().oneshot(request);
            tokio::spawn(async move { answer.await.unwrap().status() })
        })
        .collect();
    tokio::task::yield_now().await;
    begun
}

#[tokio::test(start_paused = true)]
async fn an_upload_that_stalls_or_outlasts_its_time_is_cut_off() {
    let org = org();
    let large = 128 * 1024 * 1024;
    let every_second = Duration::from_secs(1);
    for (length, pause, expected) in [
        (1024, Duration::MAX, IDLE_TIMEOUT),
        (1024, every_second, REQUEST_TIMEOUT),
        // What it declares gives it no time. Only what arrives does.
        (large, every_second, REQUEST_TIMEOUT),
    ] {
        let started = tokio::time::Instant::now();
        let response = org.send(slow_upload(&org.bid_manager, 1, length, pause)).await;
        assert_eq!(response.status(), StatusCode::REQUEST_TIMEOUT);
        assert_eq!(started.elapsed(), expected, "{length} bytes, one every {pause:?}");
    }
}

/// At 64 KiB a second the largest file needs 34 minutes, and it gets them. A link of half that speed is cut off.
#[tokio::test(start_paused = true)]
async fn an_upload_over_a_slow_link_has_the_time_that_its_bytes_need() {
    static PIECE: [u8; SLOWEST_LINK] = [7; SLOWEST_LINK];
    let org = org();
    let large = 128 * 1024 * 1024;
    for (pause, expected, status) in [(1, 2049, StatusCode::UNAUTHORIZED), (2, 239, StatusCode::REQUEST_TIMEOUT)] {
        let started = tokio::time::Instant::now();
        let upload = upload_in_pieces(&org.bid_manager, 1, large, Duration::from_secs(pause), &PIECE);
        assert_eq!(org.send(upload).await.status(), status, "the hash is judged once the whole body is there");
        assert_eq!(started.elapsed(), Duration::from_secs(expected));
    }
}

/// Two uploads of the largest size take all the memory for large bodies. A third waits for a while, and the events and
/// keys of the other PCs go through.
#[tokio::test(start_paused = true)]
async fn large_uploads_take_turns_for_the_memory_and_hold_up_no_small_request() {
    let org = org();
    let largest = |device| slow_upload(device, 1, 128 * 1024 * 1024, Duration::MAX);
    let first = begin(&org, vec![largest(&org.bid_manager), largest(&org.hse_lead)]).await;

    let event = org.first_event();
    let path = event_path(team_workpack(), event.meta.event_id);
    assert_eq!(org.call(&org.bid_manager, Method::PUT, &path, org.seal(&event)).await.status(), StatusCode::CREATED);
    let started = tokio::time::Instant::now();
    let body = vec![7; 2 * 1024 * 1024];
    let path = format!("/v1/workpacks/{}/objects/{}", team_workpack(), fixtures::version(9));
    let turned_away = org.call(&org.finance_lead, Method::PUT, &path, body.clone()).await;
    assert_eq!(turned_away.status(), StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(started.elapsed(), ROOM_TIMEOUT, "before the PC gives up on an answer");
    let waited = org.call(&org.finance_lead, Method::PUT, &path, body).await;
    assert_eq!(waited.status(), StatusCode::BAD_REQUEST, "read and judged, once there was room");
    assert_eq!(started.elapsed(), IDLE_TIMEOUT, "when the first two were cut off");
    for upload in first {
        assert_eq!(upload.await.unwrap(), StatusCode::REQUEST_TIMEOUT);
    }
}

/// A PC that asks for a large file and does not read it takes neither the memory nor the time of the others.
#[tokio::test(start_paused = true)]
async fn a_reply_that_nobody_reads_is_cut_off_and_its_memory_is_free_again() {
    let store = Arc::new(MemoryStore::new());
    let org = Org::new(store.clone());
    let version = fixtures::version(1);
    let file = vec![7; 65 * 1024 * 1024];
    store.put(team_workpack(), ObjectName::SectionVersion(version), &file, 1).unwrap();
    let path = format!("/v1/workpacks/{}/objects/{version}", team_workpack());
    let fetch = |device| org.call(device, Method::GET, &path, Vec::new());
    let started = tokio::time::Instant::now();

    let unread = fetch(&org.bid_manager).await;
    assert_eq!(unread.headers()[header::CONTENT_LENGTH], file.len().to_string());
    assert!(bytes(fetch(&org.hse_lead).await).await == file);
    assert_eq!(started.elapsed(), Duration::ZERO, "another PC does not wait");
    assert_eq!(
        fetch(&org.bid_manager).await.status(),
        StatusCode::SERVICE_UNAVAILABLE,
        "one PC has half of the memory"
    );
    assert_eq!(started.elapsed(), ROOM_TIMEOUT);
    assert!(bytes(fetch(&org.bid_manager).await).await == file);
    assert_eq!(started.elapsed(), IDLE_TIMEOUT, "the second file of one PC waits for the first");
    assert!(
        axum::body::to_bytes(unread.into_body(), usize::MAX).await.is_err(),
        "nobody takes the beginning for the whole"
    );
}

/// A PC with a long list that asks for it again and again, and reads none of the replies, uses up its own turns only.
#[tokio::test(start_paused = true)]
async fn a_list_that_nobody_reads_counts_for_the_pc_that_asked() {
    let store = Arc::new(MemoryStore::new());
    let org = Org::new(store.clone());
    for n in 0..INDEX_PAGE as u64 {
        store.put(team_workpack(), ObjectName::SectionVersion(fixtures::version(n + 1)), &[7], n + 1).unwrap();
    }
    let path = index_path(team_workpack());
    let index = |device| org.call(device, Method::GET, &path, Vec::new());
    let mut unread = Vec::new();
    for _ in 0..REQUESTS_PER_DEVICE {
        unread.push(index(&org.bid_manager).await);
    }
    assert!(unread.iter().all(|reply| reply.status() == StatusCode::OK));
    assert_eq!(index(&org.bid_manager).await.status(), StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(index(&org.hse_lead).await.status(), StatusCode::OK, "and holds up nobody else");
    let page = bytes(unread.remove(0)).await;
    assert!(page.len() > 64 * 1024, "a reply that waits for its reader: {} bytes", page.len());
    assert_eq!(index(&org.bid_manager).await.status(), StatusCode::OK, "one reply was read");
}

/// One piece now and then is not enough to hold the memory for as long as the whole file would take.
#[tokio::test(start_paused = true)]
async fn a_reply_that_is_read_too_slowly_is_cut_off() {
    let store = Arc::new(MemoryStore::new());
    let org = Org::new(store.clone());
    let version = fixtures::version(1);
    store.put(team_workpack(), ObjectName::SectionVersion(version), &vec![7; 65 * 1024 * 1024], 1).unwrap();
    let path = format!("/v1/workpacks/{}/objects/{version}", team_workpack());
    let mut body = org.call(&org.bid_manager, Method::GET, &path, Vec::new()).await.into_body();
    let started = tokio::time::Instant::now();
    while let Some(Ok(_)) = body.frame().await {
        tokio::time::sleep(Duration::from_secs(10)).await;
    }
    // The pieces that were on their way still arrive.
    let expected = REQUEST_TIMEOUT..REQUEST_TIMEOUT + Duration::from_secs(40);
    assert!(expected.contains(&started.elapsed()), "{:?}, and not 19 minutes", started.elapsed());
}

/// The disk goes on reading for a client that hung up. Until it is done the request still counts, or one PC could fill
/// the memory with requests that it gives up at once.
#[tokio::test]
async fn a_request_counts_until_the_disk_is_done_also_when_the_client_hangs_up() {
    let store = Arc::new(CountingStore::default());
    let org = Org::new(store.clone());
    let version = fixtures::version(1);
    store.inner.put(team_workpack(), ObjectName::SectionVersion(version), &[7; 9], 1).unwrap();
    let path = format!("/v1/workpacks/{}/objects/{version}", team_workpack());
    let index = index_path(team_workpack());
    let index = || org.call(&org.bid_manager, Method::GET, &index, Vec::new());
    store.slow.store(true, Ordering::SeqCst);
    let fetches = (0..REQUESTS_PER_DEVICE).map(|_| signed(&org.bid_manager, Method::GET, &path, Vec::new(), NOW));
    let running = begin(&org, fetches.collect()).await;
    while store.calls.load(Ordering::SeqCst) < 2 * REQUESTS_PER_DEVICE {
        tokio::time::sleep(Duration::from_millis(1)).await;
    }
    for request in running {
        request.abort();
        assert!(request.await.unwrap_err().is_cancelled());
    }
    assert_eq!(index().await.status(), StatusCode::SERVICE_UNAVAILABLE);
    store.slow.store(false, Ordering::SeqCst);
    while index().await.status() != StatusCode::OK {
        tokio::time::sleep(Duration::from_millis(1)).await;
    }
}

/// An upload over a slow link can take half an hour. A PC that is taken off the list meanwhile stores nothing.
#[tokio::test]
async fn a_pc_that_leaves_the_team_during_its_upload_stores_nothing() {
    let (org, dir) = (org(), tempfile::tempdir().unwrap());
    let file = dir.path().join("registry.json");
    let devices = [&org.authority, &org.bid_manager, &org.hse_lead].map(|pc| pc.identity.public().unwrap());
    let registry = |team: &[&Device]| {
        serde_json::to_vec(&serde_json::json!({
            "devices": devices,
            "workpacks": [{
                "workpack_id": team_workpack(),
                "authority_device_id": org.authority.id(),
                "team_device_ids": team.iter().map(|pc| pc.id()).collect::<Vec<_>>(),
            }],
        }))
        .unwrap()
    };
    std::fs::write(&file, registry(&[&org.bid_manager, &org.hse_lead])).unwrap();
    let without = registry(&[&org.bid_manager]);
    let store = Arc::new(MemoryStore::new());
    let server = router(App::with_registry_file(file.clone(), store.clone(), Arc::new(|| NOW)).unwrap());

    let event = org.first_event();
    let path = event_path(team_workpack(), event.meta.event_id);
    let sealed = Bytes::from(org.seal(&event));
    let (parts, _) = signed(&org.hse_lead, Method::PUT, &path, sealed.to_vec(), NOW).into_parts();
    let body = futures_util::stream::once(async move { std::fs::write(file, without).map(|()| sealed) });
    let put = server.oneshot(Request::from_parts(parts, Body::from_stream(body))).await.unwrap();
    assert_eq!(put.status(), StatusCode::FORBIDDEN);
    assert_eq!(store.index(team_workpack(), None, 9).unwrap(), vec![]);
}

/// `/healthz` says that the server runs, and `/readyz` that it can store an upload. The server asks for the free space
/// only on Unix, where it is hosted.
#[cfg(unix)]
#[tokio::test]
async fn a_full_store_refuses_uploads_with_507_and_is_not_ready() {
    use kotev_workpack_api::FsStore;

    let dir = tempfile::tempdir().unwrap();
    let probe = |path: &str| Request::builder().uri(path).body(Body::empty()).unwrap();
    for (min_free, put, ready) in [
        (0, StatusCode::CREATED, StatusCode::OK),
        (u64::MAX, StatusCode::INSUFFICIENT_STORAGE, StatusCode::SERVICE_UNAVAILABLE),
    ] {
        let org =
            Org::new(Arc::new(FsStore::open(&dir.path().join(min_free.to_string())).unwrap().with_min_free(min_free)));
        let event = org.first_event();
        let path = event_path(team_workpack(), event.meta.event_id);
        assert_eq!(org.send(probe("/readyz")).await.status(), ready);
        assert_eq!(org.send(probe("/healthz")).await.status(), StatusCode::OK);
        assert_eq!(org.call(&org.bid_manager, Method::PUT, &path, org.seal(&event)).await.status(), put);
        let delete = format!("/v1/workpacks/{}", team_workpack());
        let deleted = org.call(&org.authority, Method::DELETE, &delete, Vec::new()).await;
        assert_eq!(deleted.status(), StatusCode::NO_CONTENT, "a deletion always goes through");
    }
}

#[tokio::test(start_paused = true)]
async fn requests_beyond_the_concurrency_limit_are_refused_at_once() {
    let org = org();
    let path = index_path(team_workpack());
    let index = |device| org.call(device, Method::GET, &path, Vec::new());
    let stalled = |device| (0..REQUESTS_PER_DEVICE).map(|n| stalled_upload(device, n as u64)).collect();
    let mut running = begin(&org, stalled(&org.bid_manager)).await;
    let busy = index(&org.bid_manager).await;
    assert_eq!(busy.status(), StatusCode::SERVICE_UNAVAILABLE, "one PC has its part");
    assert_eq!(busy.headers()[header::RETRY_AFTER], "1");
    assert_eq!(index(&org.hse_lead).await.status(), StatusCode::OK, "and holds up nobody else");

    for device in [&org.authority, &org.hse_lead, &org.finance_lead] {
        running.extend(begin(&org, stalled(device)).await);
    }
    assert_eq!(running.len(), MAX_CONCURRENT_REQUESTS);
    let busy = index(&org.outsider).await;
    assert_eq!(busy.status(), StatusCode::SERVICE_UNAVAILABLE, "before anybody asks who it is");
    for request in running {
        assert_eq!(request.await.unwrap(), StatusCode::REQUEST_TIMEOUT);
    }
    assert_eq!(index(&org.bid_manager).await.status(), StatusCode::OK, "each permit comes back when its request ends");
}
