//! One organisation on a hosted Work Pack server, and signed requests to it.
#![allow(dead_code, reason = "each test binary uses a different part of this module")]

use std::sync::Arc;

use axum::Router;
use axum::body::Body;
use axum::http::header::{CONTENT_LENGTH, HeaderValue};
use axum::http::{Method, Request, Response};
use kotev_app::ports::Digest as _;
use kotev_crypto::content_key::ContentKeyId;
use kotev_crypto::directory::{self, DeviceStatus, Directory, DirectoryEntry};
use kotev_crypto::entropy::SeededEntropy;
use kotev_crypto::grant::{self, GrantTo};
use kotev_crypto::recovery::{RecoveryKey, RecoveryPublic};
use kotev_crypto::request::request_message;
use kotev_crypto::{ContentKey, DeviceIdentity, Sha256Digest, Sha256Names, envelope, names};
use kotev_domain::event::RecordedEvent;
use kotev_domain::ids::{ContentHash, DeviceId, WorkpackId};
use kotev_domain::org::Role;
use kotev_domain::time::UtcMillis;
use kotev_testkit::World;
use kotev_testkit::fixtures::id;
use kotev_workpack_api::auth::{CONTENT_SHA256_HEADER, DEVICE_HEADER, SIGNATURE_HEADER, TIMESTAMP_HEADER};
use kotev_workpack_api::{App, Registry, Store, router};
use tower::ServiceExt as _;

/// The server clock in every test.
pub(crate) const NOW: u64 = 1_795_262_190_981;

/// A registered PC and its keys.
pub(crate) struct Device {
    pub(crate) identity: Arc<DeviceIdentity>,
}

impl Device {
    fn new(n: u64, entropy: &SeededEntropy) -> Self {
        Self { identity: Arc::new(DeviceIdentity::generate(id(n), entropy).unwrap()) }
    }

    pub(crate) fn id(&self) -> DeviceId {
        self.identity.device_id()
    }
}

/// Work Pack 50 belongs to the world's tender: the Authority's PC is device 101 and the team's
/// PCs are 102 to 104. Work Pack 51 belongs to device 201, with device 102 on its team.
/// Work Pack 52 is not registered at all.
pub(crate) struct Org {
    pub(crate) world: World,
    pub(crate) entropy: SeededEntropy,
    pub(crate) key: ContentKey,
    pub(crate) authority: Device,
    pub(crate) bid_manager: Device,
    pub(crate) hse_lead: Device,
    pub(crate) finance_lead: Device,
    pub(crate) outsider: Device,
    pub(crate) recovery_slot: RecoveryPublic,
    pub(crate) router: Router,
}

pub(crate) fn workpack(n: u64) -> WorkpackId {
    kotev_testkit::fixtures::workpack(n)
}

/// The scripted world with its tender, named as the real PCs name it.
fn world() -> World {
    let mut world = World::with_names(Arc::new(Sha256Names));
    world.create_tender();
    world
}

/// The team's Work Pack: the one the scripted world's Bid Manager PC creates.
pub(crate) fn team_workpack() -> WorkpackId {
    world().workpack_id
}

impl Org {
    pub(crate) fn new(store: Arc<dyn Store>) -> Self {
        let world = world();
        let entropy = SeededEntropy::new(7);
        let [authority, bid_manager, hse_lead, finance_lead, outsider] =
            [101, 102, 103, 104, 201].map(|n| Device::new(n, &entropy));
        let key = ContentKey::first(world.workpack_id, &entropy).unwrap();
        let devices = [&authority, &bid_manager, &hse_lead, &finance_lead, &outsider]
            .map(|device| device.identity.public().unwrap());
        let registry = serde_json::json!({
            "devices": devices,
            "workpacks": [
                {
                    "workpack_id": team_workpack(),
                    "authority_device_id": authority.id(),
                    "team_device_ids": [bid_manager.id(), hse_lead.id(), finance_lead.id()],
                },
                { "workpack_id": workpack(51), "authority_device_id": outsider.id(), "team_device_ids": [bid_manager.id()] },
            ],
        });
        let registry = Registry::from_json(&serde_json::to_vec(&registry).unwrap()).unwrap();
        let router = router(App::new(registry, store, Arc::new(|| NOW)));
        let recovery_slot = RecoveryKey::generate(&entropy).unwrap().public().unwrap();
        Self { world, entropy, key, authority, bid_manager, hse_lead, finance_lead, outsider, recovery_slot, router }
    }

    /// The tender's first event, written on the Bid Manager's PC.
    pub(crate) fn first_event(&self) -> RecordedEvent {
        self.world.events[0].clone()
    }

    pub(crate) fn creation(&self) -> ContentHash {
        names::payload_hash(&self.first_event().payload).unwrap()
    }

    /// `event` sealed on the Bid Manager's PC. Each call draws a fresh nonce.
    pub(crate) fn seal(&self, event: &RecordedEvent) -> Vec<u8> {
        envelope::seal(event, &self.key, &self.bid_manager.identity, &self.entropy).unwrap()
    }

    /// A key grant for `epoch` of a Work Pack, signed by `granter`, with the path it belongs
    /// under. `recipient` is a PC, or `None` for the recovery slot. Each call seals afresh.
    pub(crate) fn grant(
        &self,
        workpack_id: WorkpackId,
        epoch: u32,
        granter: &Device,
        recipient: Option<&Device>,
    ) -> (String, Vec<u8>) {
        self.grant_proving(workpack_id, epoch, granter, recipient, None)
    }

    pub(crate) fn grant_proving(
        &self,
        workpack_id: WorkpackId,
        epoch: u32,
        granter: &Device,
        recipient: Option<&Device>,
        creation: Option<ContentHash>,
    ) -> (String, Vec<u8>) {
        let key = ContentKey::from_keystore_bytes(ContentKeyId { workpack_id, epoch }, &[0x42; 32]);
        let public = recipient.map(|device| device.identity.public().unwrap());
        let to = public.as_ref().map_or(GrantTo::Recovery(&self.recovery_slot), GrantTo::Device);
        let grant = grant::issue(&key, to, &granter.identity, creation, &self.entropy).unwrap();
        let slot = recipient.map_or("recovery".to_owned(), |device| device.id().to_string());
        (format!("/v1/workpacks/{workpack_id}/keys/{epoch}/{slot}"), grant.bytes)
    }

    /// The organisation's device directory with this serial, in which `authority` holds the
    /// Authority role, signed by that device.
    pub(crate) fn directory(&self, serial: u64, authority: &Device) -> Vec<u8> {
        let team = [&self.authority, &self.bid_manager, &self.hse_lead, &self.finance_lead];
        let devices = team
            .iter()
            .zip(1..)
            .map(|(device, key)| DirectoryEntry {
                device: device.identity.public().unwrap(),
                key_id: id(key),
                role: if device.id() == authority.id() { Role::Authority } else { Role::DepartmentLead },
                status: DeviceStatus::Active,
            })
            .collect();
        let listed = Directory {
            org_id: id(71),
            serial,
            recovery_public: self.recovery_slot,
            recovery_change: None,
            earlier_recovery_changes: Vec::new(),
            earlier_attested: None,
            devices,
        };
        directory::sign(&listed, &authority.identity, kotev_domain::org::Package::Core).unwrap()
    }

    pub(crate) async fn send(&self, request: Request<Body>) -> Response<Body> {
        self.router.clone().oneshot(request).await.unwrap()
    }

    /// Sends a request signed by `device` now.
    pub(crate) async fn call(&self, device: &Device, method: Method, path: &str, body: Vec<u8>) -> Response<Body> {
        self.send(signed(device, method, path, body, NOW)).await
    }
}

/// A request signed by `device` at `timestamp`.
pub(crate) fn signed(device: &Device, method: Method, path: &str, body: Vec<u8>, timestamp: u64) -> Request<Body> {
    let signed_at = UtcMillis::new(i64::try_from(timestamp).unwrap()).unwrap();
    let signature = device.identity.sign(&request_message(method.as_str(), path, &body, signed_at, device.id()));
    let length = (method == Method::PUT).then(|| (CONTENT_LENGTH, HeaderValue::from(body.len())));
    let mut request = Request::builder()
        .method(method)
        .uri(path)
        .header(CONTENT_SHA256_HEADER, Sha256Digest.sha256(&body).as_str())
        .header(DEVICE_HEADER, device.id().to_string())
        .header(TIMESTAMP_HEADER, timestamp.to_string())
        .header(SIGNATURE_HEADER, String::from(signature))
        .body(Body::from(body))
        .unwrap();
    request.headers_mut().extend(length);
    request
}

pub(crate) async fn bytes(response: Response<Body>) -> Vec<u8> {
    axum::body::to_bytes(response.into_body(), usize::MAX).await.unwrap().to_vec()
}

pub(crate) async fn json(response: Response<Body>) -> serde_json::Value {
    serde_json::from_slice(&bytes(response).await).unwrap()
}
