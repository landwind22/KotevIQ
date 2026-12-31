//! Licensing: signed licence files, offline activation and the key ring.
//!
//! A licence is a small file signed by the vendor with Ed25519. It ties one key to one PC
//! and carries the organisation's package and an expiry time. A PC checks it offline against
//! the vendor's public key, so no licence check ever contacts a server.
//!
//! The only facts that leave a PC for licensing are the two in an
//! [`challenge::ActivationChallenge`]: the key ID and a hash of the device ID (FR-70).
//!
//! The vendor's private key is never in this repository. [`licence::issue`] takes it as an
//! argument, the vendor's tool `kotev-licence` reads it from a file on the vendor's machine, and
//! the tests make their own throwaway key.

pub mod challenge;
pub mod library;
pub mod licence;
pub mod roster;

pub use challenge::{ActivationChallenge, ChallengeError};
pub use library::{
    Library, LibraryError, LibraryNotice, LibrarySource, MAX_LIBRARY_BYTES, MAX_LIBRARY_NOTICE_BYTES, read_library,
    read_library_notice, sign_library, sign_library_notice,
};
pub use licence::{
    DeviceHash, Licence, LicenceError, LicenceId, LicenceStanding, MAX_LICENCE_BYTES, VerifiedLicence, issue,
    read_accepted, verify,
};
pub use roster::KeyRingRoster;
