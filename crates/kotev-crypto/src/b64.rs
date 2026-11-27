//! Standard base64 with padding, as the envelope specification writes it.
//! The engine refuses non-canonical padding and stray trailing bits, so one value has one text form.

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;

pub(crate) fn encode(bytes: &[u8]) -> String {
    STANDARD.encode(bytes)
}

pub(crate) fn decode(text: &str) -> Option<Vec<u8>> {
    STANDARD.decode(text).ok()
}

/// Decodes a value of a known size. The text length is checked first, so a fixed-size field
/// cannot make the decoder allocate more than that field needs.
pub(crate) fn decode_array<const N: usize>(text: &str) -> Option<[u8; N]> {
    if text.len() != N.div_ceil(3) * 4 {
        return None;
    }
    decode(text)?.try_into().ok()
}
