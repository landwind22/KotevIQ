//! Request signatures. A device proves itself with the Ed25519 key it already has: there are
//! no passwords, no tokens and no sessions.
//!
//! Every request for a Work Pack carries four headers:
//!
//! - `X-Kotev-Device`: the device ID, as a lower-case hyphenated UUID;
//! - `X-Kotev-Timestamp`: UTC milliseconds, as decimal digits with no sign or leading zero;
//! - `X-Kotev-Content-Sha256`: the SHA-256 of the body, as 64 lower-case hex digits, so that the
//!   signature is checked before the body is read, and the body against it afterwards;
//! - `X-Kotev-Signature`: standard padded base64 of the 64-byte Ed25519 signature over
//!   `kotev_crypto::request::request_message`, the one implementation the client signs with.
//!
//! The server refuses a timestamp more than [`MAX_CLOCK_SKEW_MS`] from its own clock, and says so in the challenge of
//! that `401`: the clock of the PC is for its user to set right (ADR-0098). An
//! exact replay inside that window is accepted, which is harmless because every request is
//! idempotent: objects are immutable and deletion is final.

use axum::http::HeaderMap;
use kotev_crypto::Signature;
use kotev_domain::ids::DeviceId;
use kotev_domain::tender::Sha256Hex;

use crate::canonical;

/// How far a request's timestamp may be from the server clock, either way.
pub const MAX_CLOCK_SKEW_MS: u64 = 5 * 60 * 1000;
/// The header that names the signing device.
pub const DEVICE_HEADER: &str = "x-kotev-device";
/// The header with the signing time.
pub const TIMESTAMP_HEADER: &str = "x-kotev-timestamp";
/// The header with the SHA-256 of the body.
pub const CONTENT_SHA256_HEADER: &str = "x-kotev-content-sha256";
/// The header with the signature.
pub const SIGNATURE_HEADER: &str = "x-kotev-signature";

/// What a request claims about its signer, before the signature is checked.
#[derive(Debug)]
pub(crate) struct Claim {
    pub(crate) device_id: DeviceId,
    pub(crate) timestamp: u64,
    pub(crate) body_sha256: Sha256Hex,
    pub(crate) signature: Signature,
}

/// Reads the four headers. Each must appear once, in its one accepted spelling.
pub(crate) fn claim(headers: &HeaderMap) -> Option<Claim> {
    let text = |name: &str| {
        let mut values = headers.get_all(name).iter();
        let value = values.next()?.to_str().ok()?;
        values.next().is_none().then_some(value)
    };
    Some(Claim {
        device_id: canonical(text(DEVICE_HEADER)?)?,
        timestamp: canonical(text(TIMESTAMP_HEADER)?)?,
        body_sha256: Sha256Hex::parse(text(CONTENT_SHA256_HEADER)?).ok()?,
        signature: Signature::try_from(text(SIGNATURE_HEADER)?.to_owned()).ok()?,
    })
}
