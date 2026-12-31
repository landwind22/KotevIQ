//! The Reference Library file: public standards and rules, signed by the vendor as one whole file (FR-94).
//!
//! ```json
//! {"v":1,
//!  "library":{"version":3,"sources":[
//!    {"name":"…","licence":"…","redistribution":"…","jurisdiction":"…","effective_date":"2025-07-01","text":"…"}]},
//!  "signature":"base64(Ed25519)"}
//! ```
//!
//! A person installs the whole file, so nobody learns which tender a PC works on. The signature is over the fields as a
//! framed message, not over the JSON text.

use std::collections::BTreeSet;

use jiff::civil::Date;
use kotev_crypto::{Framed, Signature, SigningKey, VerifyingKey, digest};
use serde::{Deserialize, Serialize};
use thiserror::Error;

/// The largest library file that a PC reads. A long act is under 2 MB of text.
pub const MAX_LIBRARY_BYTES: usize = 32 << 20;
pub const MAX_LIBRARY_NOTICE_BYTES: usize = 16 * 1024;

const FORMAT_VERSION: u16 = 1;
const SIGNATURE_DOMAIN: &str = "KotevIQ/reference-library/v1";
const NOTICE_SIGNATURE_DOMAIN: &str = "KotevIQ/reference-library-notice/v1";
const MAX_LABEL_CHARS: usize = 200;

/// Why a library was refused.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum LibraryError {
    /// Too large, not the expected JSON, or an unknown format version.
    #[error("the file is not a library this build can read")]
    Malformed,
    /// The signature does not match the content and the vendor's public key.
    #[error("the library was not signed by the vendor")]
    BadSignature,
    #[error("the library has no source, or its version is 0")]
    Empty,
    #[error("the library names {0} twice")]
    NamedTwice(String),
    /// A source ships only with its licence and its redistribution rights on record.
    #[error("{source_name}: {field} is empty, longer than 200 characters or not one line")]
    BadLabel { source_name: String, field: &'static str },
    #[error("{0} has no text")]
    NoText(String),
}

/// One public source.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LibrarySource {
    pub name: String,
    pub licence: String,
    /// What the vendor may pass on, and on which terms.
    pub redistribution: String,
    /// The country or region whose rule it is. None for an international standard.
    pub jurisdiction: Option<String>,
    pub effective_date: Option<Date>,
    pub text: String,
}

/// What the vendor signs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Library {
    /// Grows with each library, so an older one never replaces a newer one.
    pub version: u32,
    pub sources: Vec<LibrarySource>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct LibraryFile {
    v: u16,
    library: Library,
    signature: Signature,
}

impl Library {
    fn signed_message(&self) -> Framed {
        let version = self.version.to_be_bytes();
        let dates: Vec<String> =
            self.sources.iter().map(|s| s.effective_date.map_or_else(String::new, |date| date.to_string())).collect();
        let mut parts: Vec<&[u8]> = vec![&version];
        for (source, date) in self.sources.iter().zip(&dates) {
            // An empty jurisdiction or date never passes `check`, so an empty part always means none.
            let jurisdiction = source.jurisdiction.as_deref().unwrap_or_default();
            let fields =
                [&source.name, &source.licence, &source.redistribution, jurisdiction, date.as_str(), &source.text];
            parts.extend(fields.map(str::as_bytes));
        }
        Framed::new(SIGNATURE_DOMAIN, &parts)
    }

    fn check(&self) -> Result<(), LibraryError> {
        if self.version == 0 || self.sources.is_empty() {
            return Err(LibraryError::Empty);
        }
        let mut names = BTreeSet::new();
        for source in &self.sources {
            let labels = [
                ("name", Some(source.name.as_str())),
                ("licence", Some(source.licence.as_str())),
                ("redistribution", Some(source.redistribution.as_str())),
                ("jurisdiction", source.jurisdiction.as_deref()),
            ];
            for (field, label) in labels {
                if label.is_some_and(|label| !is_label(label)) {
                    return Err(LibraryError::BadLabel { source_name: source.name.clone(), field });
                }
            }
            if source.text.trim().is_empty() {
                return Err(LibraryError::NoText(source.name.clone()));
            }
            if !names.insert(source.name.to_lowercase()) {
                return Err(LibraryError::NamedTwice(source.name.clone()));
            }
        }
        Ok(())
    }
}

fn is_label(text: &str) -> bool {
    !text.is_empty()
        && text.trim() == text
        && text.chars().count() <= MAX_LABEL_CHARS
        && !text.contains(char::is_control)
}

/// Makes the library file. Only the vendor's tool and tests hold a signing key.
pub fn sign_library(library: &Library, key: &SigningKey) -> Result<Vec<u8>, LibraryError> {
    library.check()?;
    let signature = key.sign(&library.signed_message());
    let file = LibraryFile { v: FORMAT_VERSION, library: library.clone(), signature };
    let bytes = serde_json::to_vec(&file).map_err(|_| LibraryError::Malformed)?;
    if bytes.len() > MAX_LIBRARY_BYTES { Err(LibraryError::Malformed) } else { Ok(bytes) }
}

/// Reads a library file that the vendor signed. The signature is checked before anything the file claims is looked at.
pub fn read_library(bytes: &[u8], vendor_public_key: &VerifyingKey) -> Result<Library, LibraryError> {
    if bytes.len() > MAX_LIBRARY_BYTES {
        return Err(LibraryError::Malformed);
    }
    let file: LibraryFile = serde_json::from_slice(bytes).map_err(|_| LibraryError::Malformed)?;
    if file.v != FORMAT_VERSION {
        return Err(LibraryError::Malformed);
    }
    vendor_public_key
        .verify(&file.library.signed_message(), &file.signature)
        .map_err(|_| LibraryError::BadSignature)?;
    file.library.check()?;
    Ok(file.library)
}

/// What the vendor signs to announce the newest Reference Library without sending its text.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LibraryNotice {
    pub version: u32,
    pub source_count: u32,
    pub library_sha256: String,
    pub published_on: Date,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct LibraryNoticeFile {
    v: u16,
    notice: LibraryNotice,
    signature: Signature,
}

impl LibraryNotice {
    /// Builds a notice from `library`'s version and source count and the SHA-256 of `signed_bytes` (does not verify that `signed_bytes` matches `library` or its signature).
    pub fn for_signed_library(
        library: &Library,
        signed_bytes: &[u8],
        published_on: Date,
    ) -> Result<Self, LibraryError> {
        library.check()?;
        let source_count = u32::try_from(library.sources.len()).map_err(|_| LibraryError::Malformed)?;
        let library_sha256 = hex::encode(digest::sha256(signed_bytes));
        let notice = Self { version: library.version, source_count, library_sha256, published_on };
        notice.check()?;
        Ok(notice)
    }

    fn signed_message(&self) -> Framed {
        let version = self.version.to_be_bytes();
        let source_count = self.source_count.to_be_bytes();
        let published_on = self.published_on.to_string();
        Framed::new(
            NOTICE_SIGNATURE_DOMAIN,
            &[&version, &source_count, self.library_sha256.as_bytes(), published_on.as_bytes()],
        )
    }

    fn check(&self) -> Result<(), LibraryError> {
        if self.version == 0 || self.source_count == 0 {
            return Err(LibraryError::Empty);
        }
        let valid_sha = self.library_sha256.len() == 64
            && self.library_sha256.bytes().all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte));
        if !valid_sha {
            return Err(LibraryError::Malformed);
        }
        Ok(())
    }
}

pub fn sign_library_notice(notice: &LibraryNotice, key: &SigningKey) -> Result<Vec<u8>, LibraryError> {
    notice.check()?;
    let signature = key.sign(&notice.signed_message());
    let file = LibraryNoticeFile { v: FORMAT_VERSION, notice: notice.clone(), signature };
    let bytes = serde_json::to_vec(&file).map_err(|_| LibraryError::Malformed)?;
    if bytes.len() > MAX_LIBRARY_NOTICE_BYTES { Err(LibraryError::Malformed) } else { Ok(bytes) }
}

pub fn read_library_notice(bytes: &[u8], vendor_public_key: &VerifyingKey) -> Result<LibraryNotice, LibraryError> {
    if bytes.len() > MAX_LIBRARY_NOTICE_BYTES {
        return Err(LibraryError::Malformed);
    }
    let file: LibraryNoticeFile = serde_json::from_slice(bytes).map_err(|_| LibraryError::Malformed)?;
    if file.v != FORMAT_VERSION {
        return Err(LibraryError::Malformed);
    }
    vendor_public_key.verify(&file.notice.signed_message(), &file.signature).map_err(|_| LibraryError::BadSignature)?;
    file.notice.check()?;
    Ok(file.notice)
}

#[cfg(test)]
mod tests {
    use kotev_crypto::entropy::SeededEntropy;

    use super::*;

    fn key(seed: u64) -> SigningKey {
        SigningKey::generate(&SeededEntropy::new(seed)).unwrap()
    }

    fn library() -> Library {
        let source = |name: &str, jurisdiction: Option<&str>, date: Option<&str>| LibrarySource {
            name: name.to_owned(),
            licence: "CC-BY-4.0".to_owned(),
            redistribution: "allowed with attribution".to_owned(),
            jurisdiction: jurisdiction.map(str::to_owned),
            effective_date: date.map(|date| date.parse().unwrap()),
            text: format!("{name}: bids stay sealed until the opening."),
        };
        Library {
            version: 3,
            sources: vec![
                source("Public Procurement Act", Some("Exampleland"), Some("2025-07-01")),
                source("Open standard", None, None),
            ],
        }
    }

    #[test]
    fn fr_94_a_library_keeps_the_licence_the_rights_the_place_and_the_date_of_each_source() {
        let bytes = sign_library(&library(), &key(41)).unwrap();
        assert_eq!(read_library(&bytes, &key(41).verifying_key()), Ok(library()));
        assert_eq!(read_library(&bytes, &key(42).verifying_key()), Err(LibraryError::BadSignature));
    }

    #[test]
    fn fr_94_a_library_that_changed_after_signing_is_refused() {
        let bytes = String::from_utf8(sign_library(&library(), &key(41)).unwrap()).unwrap();
        let vendor = key(41).verifying_key();
        for (from, to) in [
            ("\"version\":3", "\"version\":4"),
            ("sealed", "opened"),
            ("CC-BY-4.0", "CC0-1.0"),
            ("allowed with", "refused with"),
            ("\"jurisdiction\":null", "\"jurisdiction\":\"Exampleland\""),
            ("\"effective_date\":null", "\"effective_date\":\"2026-01-01\""),
        ] {
            let changed = bytes.replacen(from, to, 1);
            assert_ne!(changed, bytes, "{from}");
            assert_eq!(read_library(changed.as_bytes(), &vendor), Err(LibraryError::BadSignature), "{from}");
        }
        for unreadable in
            ["{}", "", &bytes.replacen("\"v\":1", "\"v\":2", 1), &bytes.replacen("\"v\":1", "\"v\":1,\"w\":1", 1)]
        {
            assert_eq!(read_library(unreadable.as_bytes(), &vendor), Err(LibraryError::Malformed));
        }
        assert_eq!(read_library(&vec![b' '; MAX_LIBRARY_BYTES + 1], &vendor), Err(LibraryError::Malformed));
    }

    #[test]
    fn fr_94_no_source_ships_without_its_licence_and_its_rights() {
        let refused = |change: &dyn Fn(&mut Library)| {
            let mut library = library();
            change(&mut library);
            let refused = sign_library(&library, &key(41)).unwrap_err();
            // A vendor key that signed it anyway changes nothing on the PC that reads it.
            let signature = key(41).sign(&library.signed_message());
            let bytes = serde_json::to_vec(&LibraryFile { v: FORMAT_VERSION, library, signature }).unwrap();
            assert_eq!(read_library(&bytes, &key(41).verifying_key()).unwrap_err(), refused);
            refused
        };
        let label = |field| LibraryError::BadLabel { source_name: "Open standard".to_owned(), field };
        assert_eq!(refused(&|l| l.sources[1].licence.clear()), label("licence"));
        assert_eq!(refused(&|l| l.sources[1].redistribution = " ".to_owned()), label("redistribution"));
        assert_eq!(refused(&|l| l.sources[1].jurisdiction = Some(String::new())), label("jurisdiction"));
        assert_eq!(refused(&|l| l.sources[1].text = "\n".to_owned()), LibraryError::NoText("Open standard".to_owned()));
        assert_eq!(
            refused(&|l| l.sources[1].name = "public procurement act".to_owned()),
            LibraryError::NamedTwice("public procurement act".to_owned())
        );
        assert_eq!(refused(&|l| l.sources.clear()), LibraryError::Empty);
        assert_eq!(refused(&|l| l.version = 0), LibraryError::Empty);
    }

    #[test]
    fn g_40_a_library_notice_verifies_the_version_count_digest_and_date() {
        let signing = key(51);
        let vendor = signing.verifying_key();
        let lib = library();
        let lib_bytes = sign_library(&lib, &signing).unwrap();
        let notice = LibraryNotice::for_signed_library(&lib, &lib_bytes, "2026-12-31".parse().unwrap()).unwrap();
        let bytes = sign_library_notice(&notice, &signing).unwrap();
        assert_eq!(read_library_notice(&bytes, &vendor), Ok(notice.clone()));
        assert_eq!(read_library_notice(&bytes, &key(52).verifying_key()), Err(LibraryError::BadSignature));

        let text = String::from_utf8(bytes.clone()).unwrap();
        for (from, to) in [
            ("\"version\":3", "\"version\":4"),
            ("\"source_count\":2", "\"source_count\":3"),
            ("2026-12-31", "2027-01-01"),
            (&notice.library_sha256, &"a".repeat(64)),
        ] {
            let changed = text.replacen(from, to, 1);
            assert_ne!(changed, text, "{from}");
            assert_eq!(read_library_notice(changed.as_bytes(), &vendor), Err(LibraryError::BadSignature), "{from}");
        }
        for unreadable in [
            "{}".to_owned(),
            String::new(),
            text.replacen("\"v\":1", "\"v\":2", 1),
            text.replacen("\"v\":1", "\"v\":1,\"x\":1", 1),
        ] {
            assert_eq!(read_library_notice(unreadable.as_bytes(), &vendor), Err(LibraryError::Malformed));
        }
        assert_eq!(
            read_library_notice(&vec![b' '; MAX_LIBRARY_NOTICE_BYTES + 1], &vendor),
            Err(LibraryError::Malformed)
        );

        let refused_notice = |bad: LibraryNotice| {
            let err = sign_library_notice(&bad, &signing).unwrap_err();
            let signature = signing.sign(&bad.signed_message());
            let raw = serde_json::to_vec(&LibraryNoticeFile { v: FORMAT_VERSION, notice: bad, signature }).unwrap();
            assert_eq!(read_library_notice(&raw, &vendor).unwrap_err(), err);
            err
        };
        assert_eq!(refused_notice(LibraryNotice { version: 0, ..notice.clone() }), LibraryError::Empty);
        assert_eq!(refused_notice(LibraryNotice { source_count: 0, ..notice.clone() }), LibraryError::Empty);
        assert_eq!(
            refused_notice(LibraryNotice { library_sha256: notice.library_sha256.to_uppercase(), ..notice.clone() }),
            LibraryError::Malformed
        );
        assert_eq!(
            refused_notice(LibraryNotice { library_sha256: "abc".to_owned(), ..notice }),
            LibraryError::Malformed
        );
    }
}
