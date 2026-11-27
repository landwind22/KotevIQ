//! SHA-256 (FIPS 180-4), the fingerprint behind every `Sha256Hex` in the domain.

use kotev_app::ports::Digest;
use kotev_domain::tender::Sha256Hex;
use sha2::{Digest as _, Sha256};

/// The real implementation of the `Digest` port.
#[derive(Debug, Clone, Copy, Default)]
pub struct Sha256Digest;

impl Digest for Sha256Digest {
    fn sha256(&self, bytes: &[u8]) -> Sha256Hex {
        sha256_hex(bytes)
    }
}

/// The 32 digest bytes, for callers that need them raw.
pub fn sha256(bytes: &[u8]) -> [u8; 32] {
    Sha256::digest(bytes).into()
}

pub(crate) fn sha256_hex(bytes: &[u8]) -> Sha256Hex {
    Sha256Hex::from_digest(sha256(bytes))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fips_180_4_sha256_of_abc_matches_the_standard() {
        assert_eq!(
            Sha256Digest.sha256(b"abc").as_str(),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn fips_180_4_sha256_of_the_empty_message_matches_the_standard() {
        assert_eq!(
            Sha256Digest.sha256(b"").as_str(),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
    }
}
