//! The desktop client's hosted transport against this server, over a real socket on 127.0.0.1.
//! Both sides were written to one HTTP contract; this test is where they meet.
#![allow(clippy::unwrap_used, clippy::expect_used, reason = "a panic in a test is a failed assertion")]

mod common;

use std::sync::Arc;
use std::time::Duration;

use common::{Device, NOW, Org, team_workpack};
use kotev_app::ports::{ObjectName, Transport};
use kotev_domain::time::UtcMillis;
use kotev_sync::hosted::CLOCK_OFF;
use kotev_sync::hosted::client::{HostedTransport, NOT_AUTHORISED, NOT_ON_SERVER, REFUSED, SERVER_CONFLICT};
use kotev_testkit::fakes::ManualClock;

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
