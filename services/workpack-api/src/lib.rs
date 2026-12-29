//! Phase 3 hosted Work Pack API (FR-103). It stores ciphertext only.
//!
//! A client keeps its Work Pack here, in a region it chooses, instead of in a shared folder.
//! The server holds no content key and never decrypts. It learns object sizes, times and
//! identifiers, and nothing else (spec section 2.7: the operator sees only ciphertext).
//!
//! # What it serves
//!
//! | Request | Meaning |
//! |---|---|
//! | `PUT`, `GET /v1/workpacks/{workpack_id}/events/{event_id}` | one sync envelope, at most 8 MiB |
//! | `PUT`, `GET /v1/workpacks/{workpack_id}/objects/{version_id}` | one sealed section version, at most 128 MiB |
//! | `PUT`, `GET /v1/workpacks/{workpack_id}/keys/{epoch}/{device_id or recovery}` | one key grant, at most 8 KiB, signed for exactly that slot by a device that may grant its epoch: the Authority's device, or for epoch 1 the PC that created the Work Pack until its creation event is stored |
//! | `DELETE /v1/workpacks/{workpack_id}/keys/{epoch}/{device_id or recovery}?seen={sha256}` | takes out the grant in the requesting device's own slot, or for the Authority's device that of the recovery kit or of a device that the Work Pack does not list, while the slot holds the bytes whose SHA-256 is `seen`; `204` whether or not anything was there |
//! | `PUT`, `GET /v1/workpacks/{workpack_id}/directory/{serial}` | one serial of the signed device directory, at most 64 KiB, signed by the Authority's device under that serial; any member may `PUT` it |
//! | `GET /v1/workpacks/{workpack_id}/index?after={cursor}` | the stored names, oldest first, in pages |
//! | `DELETE /v1/workpacks/{workpack_id}` | early deletion (FR-88), by the Authority's device only |
//! | `GET /healthz` | liveness, unauthenticated, bypasses sync concurrency semaphore |
//! | `GET /readyz` | `200` when an upload would be stored now, else `503`; unauthenticated, bypasses the sync semaphore |
//! | `GET /metrics` | Prometheus counters, bypasses sync semaphore; requires `Authorization: Bearer <KOTEV_METRICS_TOKEN>` when configured |
//!
//! Objects are immutable: `201` when created, `200` when the same bytes are already stored,
//! `409` when other bytes are. The one exception is a key grant, which the device it is sealed to
//! or the Authority's device may take out. Every request except `/healthz`, `/readyz` and `/metrics` is signed by a registered
//! device, over the hash of its body too ([`auth`]). Any member may `PUT` an event that a member or a
//! former member signed (ADR-0090). The devices of each Work Pack come from a hot-reloading [`RegistrySource`] file.
//!
//! Refusals: `400` malformed path or query, or an envelope, grant or directory that does not
//! verify for its path, or a set-aside without one `seen`; `401` unauthenticated; `403` not a
//! member, a grant signed by a device that may not grant its epoch, a `DELETE` of anything
//! but a grant that the device may take out, or not the Authority's device for a delete; `404` nothing stored;
//! `408` past [`api::REQUEST_TIMEOUT`], which an upload gets longer by its size, or past
//! [`api::IDLE_TIMEOUT`] without a byte; `410` a `PUT` into a deleted Work Pack; `411` an upload
//! without its length; `413` over the size limit; `429` over the device's rate; `503` busy, with
//! [`api::REQUESTS_PER_DEVICE`] of the device or [`api::MAX_CONCURRENT_REQUESTS`] of all; `507` too
//! little free space. Each body is `{"error":"<kind>"}` and nothing else. A download has the same
//! two times, and ends short of its `Content-Length` past them.
//!
//! # Storage backends
//!
//! - [`SiaStore`] (ADR-0056) pairs a [`SiaBlobClient`] (`SiaS3dClient` for Sia `S3d`/`renterd`
//!   with AWS `SigV4` and multipart uploads, or `InMemorySiaClient` for simulations) with an indexed
//!   SQLite WAL metadata store and durable `pending_unpins` garbage-collection queue.
//! - [`FsStore`] provides local-filesystem immutable object storage with per-Work-Pack weak locks.
//! - [`MemoryStore`] is used by in-memory unit tests.
//! - Registry management over the API and WebSocket push notifications remain future phases.

pub mod api;
pub mod auth;
pub mod fs_store;
pub mod registry;
pub mod sia_s3d;
pub mod sia_store;
pub mod store;

pub use api::{App, Clock, router};
pub use fs_store::FsStore;
pub use registry::{Registry, RegistrySource, Role};
pub use sia_s3d::{SiaS3dClient, SiaS3dConfig};
pub use sia_store::{InMemorySiaClient, SiaBlobClient, SiaConfig, SiaObjectRef, SiaStats, SiaStore};
pub use store::{IndexEntry, MemoryStore, ObjectName, Put, Store, StoreError};

/// Parses `text` only if it is the one spelling `T` writes for that value: no leading zeros,
/// no `+`, no upper-case or braced UUIDs. One value, one name.
pub(crate) fn canonical<T: std::str::FromStr + std::fmt::Display>(text: &str) -> Option<T> {
    text.parse().ok().filter(|value: &T| value.to_string() == text)
}
