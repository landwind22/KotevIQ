//! Cryptography for KotevIQ. This crate is what makes "KotevIQ cannot read what is published" true.
//!
//! # The key hierarchy
//!
//! - Each registered PC has a [`device::DeviceIdentity`]: an Ed25519 key that signs its
//!   events and an X25519 key that receives content keys. The private half stays on the PC.
//! - Each tender has one [`content_key::ContentKey`] per key epoch. It encrypts the tender's
//!   events ([`envelope`]) and section files ([`object`]) with XChaCha20-Poly1305.
//! - Which PCs belong to the organisation is the Authority's signed word ([`directory`]).
//!   Keys are sealed only to devices in a directory that verifies against the Authority key
//!   the PC pinned when its key holder confirmed that key's code ([`enrolment`]).
//! - A content key reaches a PC sealed to that PC's X25519 key ([`wrap`]), in a signed grant
//!   stored beside the events ([`grant`]). Grants are the only way a key travels. Removing a
//!   PC means a new epoch whose key is not granted to it, and an event in the tender's
//!   stream that names the PC removed ([`rotation`]).
//! - Events, Work Packs and section versions are named by the hash of their content
//!   ([`names`]). A Work Pack's ID is the name of its creation event, so only the PC that
//!   wrote that event can grant the first key, and a second creation event opens another one.
//! - A PC keeps its content keys in a [`vault::KeyVault`]. Deleting a tender's keys is how
//!   the tender is destroyed.
//! - The organisation's recovery key is split two-of-three into a printed kit ([`recovery`]).
//!   Every content key is also granted to the recovery slot derived from it, so the kit gives
//!   back every tender when the Authority's PC is lost.
//!
//! # Conventions
//!
//! - Every failure is a `PortError` constant declared next to the function that returns it,
//!   so a caller can match on the exact refusal and no error ever carries content.
//! - Private keys and content keys are wiped when dropped and print as redacted. Their bytes
//!   leave this crate only through the `to_keystore_bytes` functions, for protected storage.
//! - Whatever is signed, fingerprinted or bound as associated data is a [`framing::Framed`]
//!   message with a purpose tag, never re-serialised JSON.
//! - Randomness comes from one [`entropy::Entropy`], which the product backs with the
//!   operating system and a test backs with a seed.

mod b64;
pub mod content_key;
pub mod device;
pub mod digest;
pub mod directory;
pub mod enrolment;
pub mod entropy;
pub mod envelope;
pub mod framing;
pub mod grant;
pub mod names;
pub mod object;
pub mod readable;
pub mod recovery;
pub mod request;
pub mod rotation;
pub mod signature;
pub mod team_objects;
pub mod vault;
pub mod wrap;

pub use content_key::{ContentKey, ContentKeyId};
pub use device::{DeviceDirectory, DeviceIdentity, DevicePublic, Offices};
pub use digest::Sha256Digest;
pub use entropy::{Entropy, OsEntropy};
pub use framing::Framed;
pub use names::Sha256Names;
pub use signature::{Signature, SigningKey, VerifyingKey};
// The hosted Work Pack API may depend on this crate and the domain only. It has to name these
// to implement `DeviceDirectory`, to read a refusal, and to say which object it is checking.
pub use kotev_app::ports::{ObjectKind, ObjectName, PortError, PortErrorKind, PortResult};
pub use vault::{KeyVault, MemoryKeyVault};
