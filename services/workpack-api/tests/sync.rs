//! kotev-sync's scripted team syncs through this server over a real socket. The registry must
//! name the Work Pack, which is named by its creation event, so the PCs learn the address
//! before the server starts.
#![allow(clippy::unwrap_used, clippy::expect_used, reason = "a panic in a test is a failed assertion")]

#[path = "../../../crates/kotev-sync/tests/common/mod.rs"]
mod pcs;

use std::net::TcpListener;
use std::sync::Arc;
use std::time::Duration;

use kotev_app::ports::{ObjectName, WorkPackStore as _};
use kotev_crypto::ContentKey;
use kotev_crypto::grant::{self, GrantTo};
use kotev_domain::ids::WorkpackId;
use kotev_sync::hosted::HostedTransport;
use kotev_sync::hosted::client::{NOT_AUTHORISED, REFUSED};
use kotev_testkit::fakes::ManualClock;
use kotev_workpack_api::{App, MemoryStore, Registry, router};
use pcs::{Team, scripted};
use tokio::runtime::Runtime;

fn team_on_server(listener: &TcpListener) -> Team {
    let world = scripted();
    let (base_url, now) = (format!("http://{}", listener.local_addr().unwrap()), world.now);
    Team::new(world, move |identity| {
        let clock = Arc::new(ManualClock::at(now));
        Arc::new(HostedTransport::new(&base_url, identity.clone(), clock, Duration::from_secs(10)).unwrap())
    })
}

#[must_use = "the server stops when its runtime is dropped"]
fn serve(listener: TcpListener, team: &Team, workpack_id: WorkpackId) -> Runtime {
    let authority = team.peer(team.world.authority).device_id();
    let devices: Vec<_> = team.peers.values().map(|pc| pc.identity.public().unwrap()).collect();
    let others: Vec<_> = devices.iter().map(|d| d.device_id).filter(|id| *id != authority).collect();
    let registry = serde_json::json!({
        "devices": devices,
        "workpacks": [{ "workpack_id": workpack_id, "authority_device_id": authority, "team_device_ids": others }],
    });
    let registry = Registry::from_json(&serde_json::to_vec(&registry).unwrap()).unwrap();
    let now = u64::try_from(team.world.now.get()).unwrap();
    let app = App::new(registry, Arc::new(MemoryStore::new()), Arc::new(move || now));
    let runtime = Runtime::new().unwrap();
    listener.set_nonblocking(true).unwrap();
    let listener = runtime.block_on(async { tokio::net::TcpListener::from_std(listener) }).unwrap();
    runtime.spawn(axum::serve(listener, router(app)).into_future());
    runtime
}

#[test]
fn adr_0046_a_member_cannot_lock_a_pc_out_by_filling_its_key_grant_or_an_event_name_first() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let team = team_on_server(&listener);
    let created = team.world.events[0].clone();
    team.set_clocks(created.payload.written_at);
    let creation = team.write(created.payload.author_key_id, created.payload.body.clone());
    let wp = team.workpack_id();
    let _server = serve(listener, &team, wp);

    let (authority, hse, finance) =
        (team.peer(team.world.authority), team.peer(team.world.hse_lead), team.peer(team.world.finance_lead));
    let own_key = ContentKey::first(wp, team.entropy.as_ref()).unwrap();
    let to_hse = GrantTo::Device(&hse.identity.public().unwrap());
    let planted = grant::issue(&own_key, to_hse, &finance.identity, None, team.entropy.as_ref()).unwrap();
    let planted_grant = finance.sync.transport.put(wp, &planted.name, &planted.bytes);
    let planted_event = finance.sync.transport.put(wp, &ObjectName::event(creation), b"{}");

    team.round(created.payload.author_key_id);
    authority.pull(wp);
    let report = hse.pull(wp);

    assert!(hse.holds_key(wp, 1), "the HSE lead's PC holds the tender's first key: {report:?}");
    assert!(hse.store.event_ids(wp).unwrap().contains(&creation), "and the creation event: {report:?}");
    assert!(report.refused.is_empty(), "{report:?}");
    assert_eq!(planted_grant, Err(NOT_AUTHORISED), "the member may not grant the first key");
    assert_eq!(planted_event, Err(REFUSED), "bytes the author did not sign are no envelope");
}

#[test]
fn adr_0046_a_team_pc_puts_back_the_directory_it_holds_before_the_authoritys_pc_syncs() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let team = team_on_server(&listener);
    let created = team.world.events[0].clone();
    team.set_clocks(created.payload.written_at);
    team.write(created.payload.author_key_id, created.payload.body.clone());
    let wp = team.workpack_id();
    let _server = serve(listener, &team, wp);

    assert_eq!(team.peer(created.payload.author_key_id).sync.push().stopped, None);
    let report = team.peer(team.world.hse_lead).pull(wp);

    assert!(report.refused.is_empty(), "{report:?}");
    assert_eq!(report.put_back, [ObjectName::directory(1)]);
}
