//! Reference Library bundles (FR-94). A bundle is a whole signed file. Installing it sends
//! nothing about a tender. Each source records its licence and redistribution rights.

use kotev_crypto::{Framed, Signature, VerifyingKey};
use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};

const PURPOSE: &str = "KotevIQ/reference-library/v1";

/// Why a bundle was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LibraryError {
    /// The bytes are not a bundle this build reads.
    Malformed,
    /// The signature is missing or does not match the trusted key.
    Unsigned,
    /// A source hash does not match its text.
    Tampered,
    /// A source has no licence or no redistribution record.
    Unlicensed,
}

/// One public source inside a signed bundle.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LibrarySource {
    pub name: String,
    pub licence: String,
    pub redistribution: String,
    pub sha256: String,
    pub text: String,
}

/// The signed payload.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LibraryPayload {
    pub version: u32,
    pub sources: Vec<LibrarySource>,
}

/// The file on disk: payload plus the vendor signature.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SignedLibraryBundle {
    pub payload: LibraryPayload,
    pub signature_hex: String,
}

/// A bundle this PC accepted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstalledLibrary {
    pub version: u32,
    pub sources: Vec<LibrarySource>,
}

/// Checks the signature, the source hashes, and the licence records, then returns the sources.
pub fn install_signed_bundle(bytes: &[u8], trusted: &VerifyingKey) -> Result<InstalledLibrary, LibraryError> {
    let bundle: SignedLibraryBundle = serde_json::from_slice(bytes).map_err(|_| LibraryError::Malformed)?;
    if bundle.signature_hex.is_empty() {
        return Err(LibraryError::Unsigned);
    }
    let payload = serde_json::to_vec(&bundle.payload).map_err(|_| LibraryError::Malformed)?;
    let signature = decode_signature(&bundle.signature_hex)?;
    trusted.verify(&Framed::new(PURPOSE, &[&payload]), &signature).map_err(|_| LibraryError::Unsigned)?;
    if bundle.payload.sources.is_empty() {
        return Err(LibraryError::Malformed);
    }
    for source in &bundle.payload.sources {
        if source.licence.trim().is_empty() || source.redistribution.trim().is_empty() {
            return Err(LibraryError::Unlicensed);
        }
        let digest = hex::encode(Sha256::digest(source.text.as_bytes()));
        if digest != source.sha256 {
            return Err(LibraryError::Tampered);
        }
    }
    Ok(InstalledLibrary { version: bundle.payload.version, sources: bundle.payload.sources })
}

/// Signs a payload for tests and for the vendor tool.
pub fn sign_bundle(payload: &LibraryPayload, key: &kotev_crypto::SigningKey) -> Result<Vec<u8>, LibraryError> {
    let bytes = serde_json::to_vec(payload).map_err(|_| LibraryError::Malformed)?;
    let signature = key.sign(&Framed::new(PURPOSE, &[&bytes]));
    let bundle = SignedLibraryBundle { payload: payload.clone(), signature_hex: hex::encode(signature.to_bytes()) };
    serde_json::to_vec(&bundle).map_err(|_| LibraryError::Malformed)
}

fn decode_signature(hex_text: &str) -> Result<Signature, LibraryError> {
    let bytes = hex::decode(hex_text).map_err(|_| LibraryError::Unsigned)?;
    let array: [u8; 64] = bytes.try_into().map_err(|_| LibraryError::Unsigned)?;
    Ok(Signature::from_bytes(array))
}

#[cfg(test)]
#[allow(clippy::unwrap_used, reason = "a panic in a test is a failed assertion")]
mod tests {
    use kotev_crypto::SigningKey;
    use kotev_crypto::entropy::SeededEntropy;

    use super::*;

    fn source(text: &str) -> LibrarySource {
        LibrarySource {
            name: "Public Procurement Act".to_owned(),
            licence: "CC-BY-4.0".to_owned(),
            redistribution: "allowed with attribution".to_owned(),
            sha256: hex::encode(Sha256::digest(text.as_bytes())),
            text: text.to_owned(),
        }
    }

    #[test]
    fn fr_94_a_signed_library_bundle_installs_and_records_each_licence() {
        let key = SigningKey::generate(&SeededEntropy::new(41)).unwrap();
        let payload = LibraryPayload { version: 1, sources: vec![source("Bids stay sealed until opening.")] };
        let bytes = sign_bundle(&payload, &key).unwrap();
        let installed = install_signed_bundle(&bytes, &key.verifying_key()).unwrap();
        assert_eq!(installed.sources[0].licence, "CC-BY-4.0");
        assert_eq!(installed.sources[0].redistribution, "allowed with attribution");
    }

    #[test]
    fn fr_94_an_unsigned_or_tampered_bundle_is_refused() {
        let key = SigningKey::generate(&SeededEntropy::new(42)).unwrap();
        let payload = LibraryPayload { version: 1, sources: vec![source("Original rule text.")] };
        let mut bundle: SignedLibraryBundle = serde_json::from_slice(&sign_bundle(&payload, &key).unwrap()).unwrap();
        bundle.signature_hex.clear();
        let unsigned = serde_json::to_vec(&bundle).unwrap();
        assert_eq!(install_signed_bundle(&unsigned, &key.verifying_key()), Err(LibraryError::Unsigned));

        let mut tampered: SignedLibraryBundle = serde_json::from_slice(&sign_bundle(&payload, &key).unwrap()).unwrap();
        tampered.payload.sources[0].text = "Altered rule text.".to_owned();
        let bytes = serde_json::to_vec(&tampered).unwrap();
        assert_eq!(install_signed_bundle(&bytes, &key.verifying_key()), Err(LibraryError::Unsigned));
    }
}
