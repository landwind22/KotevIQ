//! The desktop client's hosted transport against this server, over a real socket on 127.0.0.1.
//! Both sides were written to one HTTP contract; this test is where they meet.
#![allow(clippy::unwrap_used, clippy::expect_used, reason = "a panic in a test is a failed assertion")]

mod common;

use std::sync::Arc;
use std::time::Duration;

use common::{Device, NOW, Org, team_workpack};
use kotev_app::ports::{ObjectName, Transport};
use kotev_crypto::object::seal_object_chunked;
use kotev_crypto::team_objects::{
    AlertAddressFile, DECISION_TRAIL_SIGNATURE, DecisionTrailFile, OFFERS_SIGNATURE, OffersFile, SealedAttemptsFile,
    SealedRoute, StandbyDeliveryFile, StandbyPcFile, address_signature_message, encode_sealed, sealed_attempts_message,
    standby_delivery_signature, standby_signature_message,
};
use kotev_domain::time::UtcMillis;
use kotev_sync::hosted::CLOCK_OFF;
use kotev_sync::hosted::client::{HostedTransport, NOT_AUTHORISED, NOT_ON_SERVER, REFUSED, SERVER_CONFLICT};
use kotev_testkit::fakes::ManualClock;
use kotev_testkit::fixtures::id;

use kotev_workpack_api::MemoryStore;
use kotev_workpack_api::auth::MAX_CLOCK_SKEW_MS;

fn client(base_url: &str, device: &Device) -> HostedTransport {
    client_at(NOW, base_url, device)
}

fn client_at(now: u64, base_url: &str, device: &Device) -> HostedTransport {
    let clock = Arc::new(ManualClock::at(UtcMillis::new(i64::try_from(now).unwrap()).unwrap()));
    HostedTransport::new(base_url, device.identity.clone(), clock, Duration::from_secs(10)).unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn fr_103_the_desktop_clients_hosted_transport_speaks_this_servers_contract() {
    let org = Org::new(Arc::new(MemoryStore::new()));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base_url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(axum::serve(listener, org.router.clone()).into_future());

    tokio::task::spawn_blocking(move || {
        let wp = team_workpack();
        let bid_manager = client(&base_url, &org.bid_manager);
        let event = org.first_event();
        let (sealed, resealed) = (org.seal(&event), org.seal(&event));
        let event_name = ObjectName::event(event.meta.event_id);
        let grant = ObjectName::key_grant(2, org.hse_lead.id());
        let recovery = ObjectName::recovery_grant(2);
        let directory = ObjectName::directory(1);
        let (_, grant_bytes) = org.grant(wp, 2, &org.authority, Some(&org.hse_lead));
        let (_, recovery_bytes) = org.grant(wp, 2, &org.authority, None);
        let signed_directory = org.directory(1, &org.authority);

        assert_eq!(bid_manager.put(wp, &event_name, &sealed), Ok(()));
        assert_eq!(bid_manager.put(wp, &event_name, &sealed), Ok(()), "a retried upload");
        assert_eq!(bid_manager.put(wp, &event_name, &resealed), Err(SERVER_CONFLICT));
        assert_eq!(bid_manager.put(wp, &grant, &grant_bytes), Ok(()));
        assert_eq!(bid_manager.put(wp, &recovery, &recovery_bytes), Ok(()));
        assert_eq!(bid_manager.put(wp, &grant, b"not a grant"), Err(REFUSED));
        let coup = org.directory(1, &org.bid_manager);
        assert_eq!(bid_manager.put(wp, &directory, &coup), Err(REFUSED), "signed by the Authority's device only");
        assert_eq!(bid_manager.put(wp, &directory, &signed_directory), Ok(()), "carried by any member");
        assert_eq!(client(&base_url, &org.authority).put(wp, &directory, &signed_directory), Ok(()));

        let hse_lead = client(&base_url, &org.hse_lead);
        assert_eq!(hse_lead.list(wp), Ok(vec![directory.clone(), event_name.clone(), grant.clone(), recovery]));
        assert_eq!(hse_lead.get(wp, &event_name), Ok(sealed.clone()));
        assert_eq!(hse_lead.get(wp, &grant), Ok(grant_bytes.clone()));
        assert_eq!(hse_lead.get(wp, &directory), Ok(signed_directory));
        assert_eq!(hse_lead.get(wp, &ObjectName::event(kotev_testkit::fixtures::event(9_999))), Err(NOT_ON_SERVER));

        assert_eq!(bid_manager.set_aside(wp, &grant, &grant_bytes), Err(NOT_AUTHORISED), "not sealed to it");
        assert_eq!(hse_lead.set_aside(wp, &event_name, &sealed), Err(NOT_AUTHORISED), "an event stays");
        assert_eq!(hse_lead.set_aside(wp, &grant, b"other bytes"), Ok(()));
        assert_eq!(hse_lead.get(wp, &grant), Ok(grant_bytes.clone()), "bytes it did not see stay");
        assert_eq!(hse_lead.set_aside(wp, &grant, &grant_bytes), Ok(()));
        assert_eq!(hse_lead.get(wp, &grant), Err(NOT_ON_SERVER), "the grant in its own slot is set aside");

        let outsider = client(&base_url, &org.outsider);
        assert_eq!(outsider.list(wp), Err(NOT_AUTHORISED));
        assert_eq!(outsider.get(wp, &event_name), Err(NOT_AUTHORISED));

        check_team_objects(&base_url, &org, wp, &bid_manager, &hse_lead);

        for off in [NOW - MAX_CLOCK_SKEW_MS - 1, NOW + MAX_CLOCK_SKEW_MS + 1] {
            let with_a_wrong_clock = client_at(off, &base_url, &org.hse_lead);
            assert_eq!(with_a_wrong_clock.list(wp), Err(CLOCK_OFF));
            assert_eq!(with_a_wrong_clock.get(wp, &event_name), Err(CLOCK_OFF));
            assert_eq!(with_a_wrong_clock.put(wp, &event_name, &sealed), Err(CLOCK_OFF));
            assert_eq!(with_a_wrong_clock.set_aside(wp, &event_name, &sealed), Err(CLOCK_OFF));
        }
    })
    .await
    .unwrap();
}

fn check_team_objects(
    base_url: &str,
    org: &Org,
    wp: kotev_domain::ids::WorkpackId,
    bid_manager: &HostedTransport,
    hse_lead: &HostedTransport,
) {
    let ts_ms = UtcMillis::new(i64::try_from(NOW).unwrap()).unwrap();
    let authority_client = client(base_url, &org.authority);
    let offers_name = ObjectName::offers(org.bid_manager.id(), NOW);
    let route = SealedRoute {
        tender_id: wp,
        signer_device_id: org.bid_manager.id(),
        sealed_for: org.authority.id(),
        written_at: ts_ms,
    };
    let offers_sig = org.bid_manager.identity.sign(&route.framed(OFFERS_SIGNATURE, b"c2VhbGVk"));
    let offers_bytes =
        serde_json::to_vec(&OffersFile { route, sealed: "c2VhbGVk".to_owned(), signature: offers_sig }).unwrap();
    assert_eq!(bid_manager.put(wp, &offers_name, &offers_bytes), Ok(()));
    assert_eq!(bid_manager.put(wp, &offers_name, &offers_bytes), Ok(()));
    assert_eq!(hse_lead.put(wp, &offers_name, &offers_bytes), Err(NOT_AUTHORISED));
    assert_eq!(authority_client.get(wp, &offers_name), Ok(offers_bytes));

    let alert_name = ObjectName::alert_address(org.bid_manager.id(), NOW);
    let alert_msg = address_signature_message(org.bid_manager.id(), org.authority.id(), ts_ms, id(2), "c2VhbGVk");
    let alert_bytes = serde_json::to_vec(&AlertAddressFile {
        device_id: org.bid_manager.id(),
        sealed_for: org.authority.id(),
        saved_at: ts_ms,
        key_id: id(2),
        sealed: "c2VhbGVk".to_owned(),
        signature: org.bid_manager.identity.sign(&alert_msg),
    })
    .unwrap();
    assert_eq!(bid_manager.put(wp, &alert_name, &alert_bytes), Ok(()));
    assert_eq!(hse_lead.put(wp, &alert_name, &alert_bytes), Err(NOT_AUTHORISED));
    assert_eq!(authority_client.get(wp, &alert_name), Ok(alert_bytes));

    let now_i64 = i64::try_from(NOW).unwrap();
    let standby_name = check_standby_objects(&authority_client, bid_manager, org, wp, now_i64);

    let sealed_attempts = seal_object_chunked(b"[]", &org.key, &org.entropy).unwrap().bytes;
    let encoded_attempts = encode_sealed(&sealed_attempts);
    let attempts_name = ObjectName::reminder_attempts(org.authority.id(), NOW);
    let attempts_msg = sealed_attempts_message(wp, org.authority.id(), now_i64, &encoded_attempts);
    let attempts_bytes = serde_json::to_vec(&SealedAttemptsFile {
        signer_device_id: org.authority.id(),
        updated_at: now_i64,
        sealed: encoded_attempts,
        signature: org.authority.identity.sign(&attempts_msg),
    })
    .unwrap();
    assert_eq!(bid_manager.put(wp, &attempts_name, &attempts_bytes), Err(NOT_AUTHORISED));
    assert_eq!(authority_client.put(wp, &attempts_name, &attempts_bytes), Ok(()));
    assert_eq!(bid_manager.get(wp, &attempts_name), Ok(attempts_bytes));
    assert_eq!(authority_client.put(wp, &attempts_name, b"{\"signer_device_id\":\"bad\"}"), Err(REFUSED));
    let listed = hse_lead.list(wp).unwrap();
    assert!(listed.contains(&offers_name) && listed.contains(&alert_name) && listed.contains(&attempts_name));
    assert!(listed.contains(&standby_name));

    let trail_name = ObjectName::decision_trail(org.authority.id(), NOW);
    let trail_route = SealedRoute {
        tender_id: wp,
        signer_device_id: org.authority.id(),
        sealed_for: org.bid_manager.id(),
        written_at: ts_ms,
    };
    let trail_sig = org.authority.identity.sign(&trail_route.framed(DECISION_TRAIL_SIGNATURE, b"c2VhbGVk"));
    let trail_bytes = serde_json::to_vec(&DecisionTrailFile {
        route: trail_route,
        sealed: "c2VhbGVk".to_owned(),
        signature: trail_sig,
    })
    .unwrap();
    assert_eq!(bid_manager.put(wp, &trail_name, &trail_bytes), Err(NOT_AUTHORISED));
    assert_eq!(authority_client.put(wp, &trail_name, &trail_bytes), Ok(()));
    assert_eq!(bid_manager.get(wp, &trail_name), Ok(trail_bytes));
    let bad_trail = serde_json::to_vec(&DecisionTrailFile {
        route: trail_route,
        sealed: "dGFtcGVyZWQ=".to_owned(),
        signature: trail_sig,
    })
    .unwrap();
    assert_eq!(
        authority_client.put(wp, &ObjectName::decision_trail(org.authority.id(), NOW + 1), &bad_trail),
        Err(REFUSED)
    );
    assert!(hse_lead.list(wp).unwrap().contains(&trail_name));
}

fn check_standby_objects(
    authority_client: &HostedTransport,
    bid_manager: &HostedTransport,
    org: &Org,
    wp: kotev_domain::ids::WorkpackId,
    now_i64: i64,
) -> ObjectName {
    let standby_name = ObjectName::standby_pc(NOW);
    let standby_msg = standby_signature_message(org.authority.id(), Some(org.bid_manager.id()), now_i64);
    let standby_bytes = serde_json::to_vec(&StandbyPcFile {
        signer_device_id: org.authority.id(),
        device_id: Some(org.bid_manager.id()),
        updated_at: now_i64,
        signature: org.authority.identity.sign(&standby_msg),
    })
    .unwrap();
    let rogue_standby_msg = standby_signature_message(org.bid_manager.id(), Some(org.hse_lead.id()), now_i64);
    let rogue_standby = serde_json::to_vec(&StandbyPcFile {
        signer_device_id: org.bid_manager.id(),
        device_id: Some(org.hse_lead.id()),
        updated_at: now_i64,
        signature: org.bid_manager.identity.sign(&rogue_standby_msg),
    })
    .unwrap();
    assert_eq!(bid_manager.put(wp, &standby_name, &rogue_standby), Err(NOT_AUTHORISED));
    assert_eq!(bid_manager.put(wp, &standby_name, &standby_bytes), Err(NOT_AUTHORISED));
    assert_eq!(authority_client.put(wp, &standby_name, &standby_bytes), Ok(()));
    assert_eq!(bid_manager.get(wp, &standby_name), Ok(standby_bytes));
    for (target, ts_off) in [(org.authority.id(), 1u64), (org.outsider.id(), 2u64)] {
        let bad_at = now_i64 + i64::try_from(ts_off).unwrap();
        let bad_msg = standby_signature_message(org.authority.id(), Some(target), bad_at);
        let bad_bytes = serde_json::to_vec(&StandbyPcFile {
            signer_device_id: org.authority.id(),
            device_id: Some(target),
            updated_at: bad_at,
            signature: org.authority.identity.sign(&bad_msg),
        })
        .unwrap();
        assert_eq!(authority_client.put(wp, &ObjectName::standby_pc(NOW + ts_off), &bad_bytes), Err(REFUSED));
    }

    let delivery_name = ObjectName::standby_delivery(org.bid_manager.id(), NOW);
    let delivery_msg = standby_delivery_signature(org.authority.id(), org.bid_manager.id(), now_i64, "c2VhbGVk");
    let delivery_bytes = serde_json::to_vec(&StandbyDeliveryFile {
        signer_device_id: org.authority.id(),
        device_id: org.bid_manager.id(),
        sealed: "c2VhbGVk".to_owned(),
        updated_at: now_i64,
        signature: org.authority.identity.sign(&delivery_msg),
    })
    .unwrap();
    assert_eq!(bid_manager.put(wp, &delivery_name, &delivery_bytes), Err(NOT_AUTHORISED));
    assert_eq!(authority_client.put(wp, &delivery_name, &delivery_bytes), Ok(()));
    assert_eq!(bid_manager.get(wp, &delivery_name), Ok(delivery_bytes.clone()));
    assert_eq!(bid_manager.destroy(wp, &delivery_name, &delivery_bytes), Err(NOT_AUTHORISED));
    assert_eq!(authority_client.destroy(wp, &delivery_name, &delivery_bytes), Ok(()));
    assert_eq!(bid_manager.put(wp, &delivery_name, &delivery_bytes), Err(NOT_AUTHORISED));
    assert_eq!(bid_manager.get(wp, &delivery_name), Err(NOT_ON_SERVER));
    assert!(!bid_manager.list(wp).unwrap().contains(&delivery_name));
    let outsider_delivery_msg = standby_delivery_signature(org.authority.id(), org.outsider.id(), now_i64, "c2VhbGVk");
    let outsider_delivery = serde_json::to_vec(&StandbyDeliveryFile {
        signer_device_id: org.authority.id(),
        device_id: org.outsider.id(),
        sealed: "c2VhbGVk".to_owned(),
        updated_at: now_i64,
        signature: org.authority.identity.sign(&outsider_delivery_msg),
    })
    .unwrap();
    assert_eq!(
        authority_client.put(wp, &ObjectName::standby_delivery(org.outsider.id(), NOW), &outsider_delivery),
        Err(REFUSED)
    );
    standby_name
}
