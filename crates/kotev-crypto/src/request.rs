//! The message a device signs for one request to the hosted Work Pack API.
//!
//! The desktop client signs it and the server checks it, so there is one implementation,
//! here, where both may depend on it.

use kotev_app::ports::Digest as _;
use kotev_domain::ids::DeviceId;
use kotev_domain::tender::Sha256Hex;
use kotev_domain::time::UtcMillis;

use crate::digest::Sha256Digest;
use crate::framing::Framed;

/// The purpose tag of a request signature. A request signature never verifies as anything else.
pub const REQUEST_TAG: &str = "kotev-api-v1";

/// The `WWW-Authenticate` challenge of a `401` for a signing time too far from the server's clock. Any other `401`
/// carries the scheme alone.
pub const CLOCK_SKEW_CHALLENGE: &str = r#"KotevSignature error="clock_skew""#;

/// The message a device signs for one API request.
///
/// It is a [`Framed`] message under [`REQUEST_TAG`] with five fields, each the UTF-8 text
/// exactly as it travels:
///
/// 1. the method in upper case, such as `PUT`;
/// 2. the path with its query, as on the request line, such as
///    `/v1/workpacks/{id}/index?after=abc`; no query means no `?`;
/// 3. the SHA-256 of the body as 64 lowercase hex characters, as in the content header; an empty
///    body hashes the empty string;
/// 4. the signing time in UTC epoch milliseconds, in decimal, as in the timestamp header;
/// 5. the device ID as a hyphenated lowercase UUID, as in the device header.
pub fn request_message(
    method: &str,
    path_and_query: &str,
    body: &[u8],
    timestamp: UtcMillis,
    device_id: DeviceId,
) -> Framed {
    request_message_for(method, path_and_query, &Sha256Digest.sha256(body), timestamp, device_id)
}

/// Same as [`request_message`], for a body of which only the SHA-256 is known. The server checks
/// a signature with it before it reads the body.
pub fn request_message_for(
    method: &str,
    path_and_query: &str,
    body_sha256: &Sha256Hex,
    timestamp: UtcMillis,
    device_id: DeviceId,
) -> Framed {
    Framed::new(
        REQUEST_TAG,
        &[
            method.as_bytes(),
            path_and_query.as_bytes(),
            body_sha256.as_str().as_bytes(),
            timestamp.get().to_string().as_bytes(),
            device_id.to_string().as_bytes(),
        ],
    )
}

#[cfg(test)]
mod tests {
    use kotev_testkit::fixtures::id;

    use super::*;

    const DEVICE: &str = "0193c4aa-1234-7f00-9abc-def012345678";
    const PATH: &str = "/v1/workpacks/0193c5e2-6f00-7aa0-8b3c-1d2e3f405162/index?after=abc";

    fn at(millis: i64) -> UtcMillis {
        UtcMillis::new(millis).unwrap()
    }

    /// One length-prefixed part of a framed message, written out by hand.
    fn part(bytes: &[u8]) -> Vec<u8> {
        [&(bytes.len() as u64).to_be_bytes()[..], bytes].concat()
    }

    #[test]
    fn the_request_message_is_five_framed_text_fields_under_the_api_tag() {
        let message = request_message("GET", PATH, b"abc", at(1_795_262_190_981), DEVICE.parse().unwrap());
        let expected = [
            part(b"kotev-api-v1"),
            part(b"GET"),
            part(PATH.as_bytes()),
            // FIPS 180-4 test vector: SHA-256 of "abc".
            part(b"ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"),
            part(b"1795262190981"),
            part(DEVICE.as_bytes()),
        ]
        .concat();
        assert_eq!(message.as_bytes(), expected);
    }

    #[test]
    fn the_request_message_has_this_known_answer() {
        // Computed independently from the framing rule, for an empty body.
        let message = request_message("GET", PATH, b"", at(1_795_262_190_981), DEVICE.parse().unwrap());
        assert_eq!(
            Sha256Digest.sha256(message.as_bytes()).as_str(),
            "60f7da3c95985f38c1435f2abe1765704a648d98fa9145f957a0fa1e536350ae"
        );
    }

    #[test]
    fn changing_any_field_changes_the_message() {
        let now = at(1_795_262_190_981);
        let base = request_message("PUT", "/v1/a", b"body", now, id(101));
        for other in [
            request_message("GET", "/v1/a", b"body", now, id(101)),
            request_message("PUT", "/v1/b", b"body", now, id(101)),
            request_message("PUT", "/v1/a", b"bodz", now, id(101)),
            request_message("PUT", "/v1/a", b"body", at(now.get() + 1), id(101)),
            request_message("PUT", "/v1/a", b"body", now, id(102)),
        ] {
            assert_ne!(other, base);
        }
    }
}
