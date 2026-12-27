//! The licence file, and the offline check every PC runs on it.
//!
//! ```json
//! {"v":1,
//!  "licence":{"licence_id":"…","org_id":"…","key_id":"…","device_hash":"32 hex characters",
//!             "package":"core","expires_at":1830000000000},
//!  "signature":"base64(Ed25519)"}
//! ```
//!
//! The signature is over the six licence fields as a framed message under a licensing tag,
//! not over the JSON text. The file has one byte form: apart from white space around it,
//! [`verify`] accepts only the bytes [`issue`] wrote.

use std::fmt;

use kotev_crypto::digest::sha256;
use kotev_crypto::{Framed, Signature, SigningKey, VerifyingKey};
use kotev_domain::ids::{DeviceId, KeyId, OrgId, Uuid7};
use kotev_domain::org::Package;
use kotev_domain::time::UtcMillis;
use serde::{Deserialize, Serialize};
use thiserror::Error;

/// The largest licence file this build reads. A real one is under 500 bytes.
pub const MAX_LICENCE_BYTES: usize = 4096;

const FORMAT_VERSION: u16 = 1;
const SIGNATURE_DOMAIN: &str = "KotevIQ/licence/v1";
const DEVICE_HASH_DOMAIN: &str = "KotevIQ/licence/device-hash/v1";
const MILLIS_PER_DAY: i64 = 86_400_000;

/// Why a licence file was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum LicenceError {
    /// Too large, not the expected JSON, an unknown format version, or not in its one byte form.
    #[error("the licence file is not a licence this build can read")]
    Malformed,
    /// The signature does not match the licence fields and the vendor's public key.
    #[error("the licence was not signed by the vendor")]
    BadSignature,
    /// The licence is genuine and names another device.
    #[error("the licence was issued for another PC (FR-70)")]
    WrongDevice,
    /// The licence is genuine, names this device, and its time has run out.
    #[error("the licence has expired")]
    Expired,
}

/// One issued licence.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct LicenceId(Uuid7);

impl LicenceId {
    /// The underlying identifier.
    pub const fn get(self) -> Uuid7 {
        self.0
    }
}

impl From<Uuid7> for LicenceId {
    fn from(id: Uuid7) -> Self {
        Self(id)
    }
}

impl fmt::Display for LicenceId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

/// The "PC ID" the vendor sees: the first 128 bits of SHA-256 over the device ID under a
/// licensing tag. The vendor never receives the device ID itself.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct DeviceHash([u8; 16]);

impl DeviceHash {
    /// The hash of one device ID.
    pub fn of(device_id: DeviceId) -> Self {
        let digest = sha256(Framed::new(DEVICE_HASH_DOMAIN, &[&device_id.get().get().into_bytes()]).as_bytes());
        let mut hash = [0u8; 16];
        hash.copy_from_slice(&digest[..16]);
        Self(hash)
    }

    /// Wraps a hash read from a challenge code.
    pub const fn from_bytes(bytes: [u8; 16]) -> Self {
        Self(bytes)
    }

    /// The 16 hash bytes.
    pub const fn to_bytes(self) -> [u8; 16] {
        self.0
    }
}

impl TryFrom<String> for DeviceHash {
    type Error = LicenceError;
    fn try_from(text: String) -> Result<Self, LicenceError> {
        // Lower case only, so a hash has one text form.
        let canonical = text.len() == 32 && text.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'));
        let mut hash = [0u8; 16];
        match hex::decode_to_slice(&text, &mut hash) {
            Ok(()) if canonical => Ok(Self(hash)),
            _ => Err(LicenceError::Malformed),
        }
    }
}

impl From<DeviceHash> for String {
    fn from(hash: DeviceHash) -> Self {
        hex::encode(hash.0)
    }
}

impl fmt::Debug for DeviceHash {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "DeviceHash({})", hex::encode(self.0))
    }
}

/// What the vendor signs: one key, on one PC, for one organisation's package, until a time.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Licence {
    /// The vendor's reference for this licence.
    pub licence_id: LicenceId,
    /// The organisation that holds the package.
    pub org_id: OrgId,
    /// The one key this licence activates.
    pub key_id: KeyId,
    /// The one PC it activates the key on.
    pub device_hash: DeviceHash,
    /// Licences are sold per organisation in packages, not per seat (FR-104).
    pub package: Package,
    /// The first instant at which the licence is no longer valid.
    pub expires_at: UtcMillis,
}

impl Licence {
    fn signed_message(&self) -> Framed {
        // An exhaustive match: a new package cannot be added without deciding its signed form.
        let package: &[u8] = match self.package {
            Package::Core => b"core",
            Package::Extended => b"extended",
        };
        Framed::new(
            SIGNATURE_DOMAIN,
            &[
                &self.licence_id.get().get().into_bytes(),
                &self.org_id.get().get().into_bytes(),
                &self.key_id.get().get().into_bytes(),
                &self.device_hash.0,
                package,
                &self.expires_at.get().to_be_bytes(),
            ],
        )
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct LicenceFile {
    v: u16,
    licence: Licence,
    signature: Signature,
}

/// Where a licence stands at one instant. The Authority is alerted 30 and 7 days before
/// expiry (handler E-11, alert N-14).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LicenceStanding {
    /// More than 30 days left.
    Current,
    /// 30 days or less, and more than 7.
    ExpiresWithin30Days,
    /// 7 days or less.
    ExpiresWithin7Days,
    /// The expiry time has passed.
    Expired,
}

/// A licence that carried the vendor's signature, named this PC and had not expired when it
/// was checked. Only [`verify`] makes one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VerifiedLicence(Licence);

impl VerifiedLicence {
    /// The signed claims.
    pub const fn licence(&self) -> &Licence {
        &self.0
    }

    /// Whole days left, rounded down. Zero on the last day, negative after expiry.
    pub const fn days_to_expiry(&self, now: UtcMillis) -> i64 {
        (self.0.expires_at.get() - now.get()).div_euclid(MILLIS_PER_DAY)
    }

    /// A licence that was valid when checked can expire while the app runs, so ask again
    /// with the current time.
    pub const fn standing(&self, now: UtcMillis) -> LicenceStanding {
        let remaining = self.0.expires_at.get() - now.get();
        if remaining <= 0 {
            LicenceStanding::Expired
        } else if remaining <= 7 * MILLIS_PER_DAY {
            LicenceStanding::ExpiresWithin7Days
        } else if remaining <= 30 * MILLIS_PER_DAY {
            LicenceStanding::ExpiresWithin30Days
        } else {
            LicenceStanding::Current
        }
    }
}

/// Checks a licence file on this PC, offline.
///
/// The signature is checked before anything the file claims is looked at, so a file the
/// vendor did not sign says nothing about devices or dates.
pub fn verify(
    bytes: &[u8],
    vendor_public_key: &VerifyingKey,
    this_device: DeviceId,
    now: UtcMillis,
) -> Result<VerifiedLicence, LicenceError> {
    if bytes.len() > MAX_LICENCE_BYTES {
        return Err(LicenceError::Malformed);
    }
    let bytes = bytes.trim_ascii();
    let file: LicenceFile = serde_json::from_slice(bytes).map_err(|_| LicenceError::Malformed)?;
    if file.v != FORMAT_VERSION || serde_json::to_vec(&file).ok().as_deref() != Some(bytes) {
        return Err(LicenceError::Malformed);
    }
    let licence = file.licence;
    vendor_public_key.verify(&licence.signed_message(), &file.signature).map_err(|_| LicenceError::BadSignature)?;
    if licence.device_hash != DeviceHash::of(this_device) {
        return Err(LicenceError::WrongDevice);
    }
    if now >= licence.expires_at {
        return Err(LicenceError::Expired);
    }
    Ok(VerifiedLicence(licence))
}

/// What a licence file says, with nothing checked: for a file that [`verify`] accepted when it was
/// installed and that only the encrypted store has held since. The package an organisation bought
/// still counts after the licence ends.
pub fn read_accepted(bytes: &[u8]) -> Result<Licence, LicenceError> {
    serde_json::from_slice::<LicenceFile>(bytes).map(|file| file.licence).map_err(|_| LicenceError::Malformed)
}

/// Signs a licence. Only the vendor's tool and the tests call this.
///
/// The vendor's private key is an argument and lives outside this repository. The error
/// arm exists because the JSON writer returns a `Result`; these types cannot make it fail.
pub fn issue(licence: &Licence, vendor_key: &SigningKey) -> Result<Vec<u8>, LicenceError> {
    let file =
        LicenceFile { v: FORMAT_VERSION, licence: *licence, signature: vendor_key.sign(&licence.signed_message()) };
    serde_json::to_vec(&file).map_err(|_| LicenceError::Malformed)
}
