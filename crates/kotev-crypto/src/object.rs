//! Section version files: the encrypted draft that travels beside its `SectionVersionPublished` event.
//!
//! # What names a version
//!
//! A version's ID is SHA-256 over the whole stored object, exactly the bytes [`seal_object`]
//! returns: header, nonce and ciphertext ([`crate::names::version_id`]). It is not a hash of
//! the draft. Three things follow:
//!
//! - nobody chooses a version ID, so one ID never names two drafts, in one Work Pack or
//!   across Work Packs;
//! - anyone who holds the event can check the object before decrypting it, and a host or a
//!   backup tool can check it without any key;
//! - the name reveals nothing about the draft, and the same draft published twice gets two
//!   unrelated names.
//!
//! The event is signed by its author's device, so the name also ties the object to that
//! author. The AEAD alone would only show that some key holder wrote it.
//!
//! # Layout
//!
//! `"KIQ1"`, the key epoch as four big-endian bytes, a 24-byte nonce, then the
//! XChaCha20-Poly1305 ciphertext. The Work Pack and the epoch are the associated data.

use std::fmt;

use kotev_app::ports::{PortError, PortErrorKind, PortResult};
use kotev_domain::ids::{VersionId, WorkpackId};

use crate::content_key::{ContentKey, ContentKeyId, NONCE_LEN, TAG_LEN};
use crate::entropy::Entropy;
use crate::framing::Framed;
use crate::names;
use crate::vault::KeyVault;

/// The largest stored object this build writes or reads.
// shortcut: the whole file is encrypted in memory in one AEAD call, upgrade to a chunked
// construction when a section file can exceed this size.
pub const MAX_OBJECT_BYTES: usize = 128 * 1024 * 1024;

const MAGIC: &[u8; 4] = b"KIQ1";
const HEADER_LEN: usize = MAGIC.len() + size_of::<u32>() + NONCE_LEN;
const AEAD_DOMAIN: &str = "KotevIQ/section-object/aead/v1";

/// The object is larger than [`MAX_OBJECT_BYTES`].
pub const OBJECT_TOO_LARGE: PortError = PortError::new(PortErrorKind::Invalid, "object too large");
/// The stored bytes do not hash to the version ID they are stored under.
pub const OBJECT_FINGERPRINT: PortError =
    PortError::new(PortErrorKind::Corrupt, "object not the bytes its name hashes");
/// The bytes are too short or do not start with the object header.
pub const OBJECT_MALFORMED: PortError = PortError::new(PortErrorKind::Corrupt, "object malformed");
/// This PC holds no key for the object's epoch.
pub const OBJECT_UNKNOWN_EPOCH: PortError = PortError::new(PortErrorKind::NotFound, "object key epoch unknown");
/// The ciphertext does not decrypt as an object of this Work Pack and epoch.
pub const OBJECT_CIPHERTEXT: PortError = PortError::new(PortErrorKind::Corrupt, "object ciphertext");

/// An encrypted section file and its name.
#[derive(Clone, PartialEq, Eq)]
pub struct SealedObject {
    /// The bytes to store under the version's object name.
    pub bytes: Vec<u8>,
    /// The hash of `bytes`, for `SectionVersionPublished.version_id`.
    pub version_id: VersionId,
}

impl fmt::Debug for SealedObject {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SealedObject").field("len", &self.bytes.len()).field("version_id", &self.version_id).finish()
    }
}

fn associated_data(id: ContentKeyId) -> Framed {
    Framed::new(AEAD_DOMAIN, &[&id.workpack_id.to_bytes(), &id.epoch.to_be_bytes()])
}

/// Encrypts one section version under the tender's current key and names it.
pub fn seal_object(draft: &[u8], key: &ContentKey, entropy: &dyn Entropy) -> PortResult<SealedObject> {
    if draft.len() > MAX_OBJECT_BYTES - HEADER_LEN - TAG_LEN {
        return Err(OBJECT_TOO_LARGE);
    }
    let (nonce, ciphertext) = key.encrypt(&associated_data(key.id()), draft, entropy)?;
    let bytes = [&MAGIC[..], &key.id().epoch.to_be_bytes(), &nonce, &ciphertext].concat();
    let version_id = names::version_id(&bytes);
    Ok(SealedObject { bytes, version_id })
}

/// Checks the stored bytes against the version ID they are stored under. A host runs this
/// with no key before it accepts an upload, and so does a PC before it puts or opens one.
pub fn check_name(bytes: &[u8], version_id: VersionId) -> PortResult<()> {
    if bytes.len() > MAX_OBJECT_BYTES {
        return Err(OBJECT_TOO_LARGE);
    }
    if names::version_id(bytes) == version_id { Ok(()) } else { Err(OBJECT_FINGERPRINT) }
}

/// Checks and decrypts the object stored as `version_id` in `workpack_id`.
///
/// The name is checked first, over the stored bytes, so nothing is parsed or decrypted
/// unless it is what the author published.
pub fn open_object<V>(bytes: &[u8], workpack_id: WorkpackId, version_id: VersionId, vault: &V) -> PortResult<Vec<u8>>
where
    V: KeyVault + ?Sized,
{
    check_name(bytes, version_id)?;
    let (epoch, nonce, ciphertext) = parse(bytes).ok_or(OBJECT_MALFORMED)?;

    let id = ContentKeyId { workpack_id, epoch };
    let key = vault.load(id)?.ok_or(OBJECT_UNKNOWN_EPOCH)?;
    key.decrypt(&associated_data(id), nonce, ciphertext).ok_or(OBJECT_CIPHERTEXT)
}

/// Splits a stored object into its epoch, nonce and ciphertext.
fn parse(bytes: &[u8]) -> Option<(u32, &[u8; NONCE_LEN], &[u8])> {
    let (magic, rest) = bytes.split_first_chunk::<4>()?;
    let (epoch, rest) = rest.split_first_chunk::<4>()?;
    let (nonce, ciphertext) = rest.split_first_chunk::<NONCE_LEN>()?;
    (magic == MAGIC && ciphertext.len() >= TAG_LEN).then_some((u32::from_be_bytes(*epoch), nonce, ciphertext))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entropy::SeededEntropy;
    use crate::vault::MemoryKeyVault;

    /// The same 32 key bytes filed under three names, so a refusal below can only come
    /// from the associated data.
    fn vault_with_one_secret_under(ids: [ContentKeyId; 3]) -> MemoryKeyVault {
        let vault = MemoryKeyVault::new();
        for id in ids {
            vault.store(&ContentKey::from_secret(id, &[7; 32])).unwrap();
        }
        vault
    }

    #[test]
    fn a_section_file_is_bound_to_its_work_pack_and_to_the_epoch_in_its_header() {
        let here = ContentKeyId { workpack_id: WorkpackId::from_bytes([1; 32]), epoch: 1 };
        let next_epoch = ContentKeyId { epoch: 2, ..here };
        let elsewhere = ContentKeyId { workpack_id: WorkpackId::from_bytes([2; 32]), epoch: 1 };
        let vault = vault_with_one_secret_under([here, next_epoch, elsewhere]);

        let key = ContentKey::from_secret(here, &[7; 32]);
        let sealed = seal_object(b"draft", &key, &SeededEntropy::new(80)).unwrap();
        let name = sealed.version_id;
        assert_eq!(open_object(&sealed.bytes, here.workpack_id, name, &vault).as_deref(), Ok(&b"draft"[..]));

        // Copied into another Work Pack whose key happens to be the same bytes.
        assert_eq!(open_object(&sealed.bytes, elsewhere.workpack_id, name, &vault), Err(OBJECT_CIPHERTEXT));

        // The header's epoch rewritten, and stored under the name the new bytes hash to.
        let mut rewritten = sealed.bytes.clone();
        rewritten[4..8].copy_from_slice(&2u32.to_be_bytes());
        let renamed = names::version_id(&rewritten);
        assert_eq!(open_object(&rewritten, here.workpack_id, renamed, &vault), Err(OBJECT_CIPHERTEXT));
    }

    #[test]
    fn f6_an_object_is_refused_under_a_version_id_it_does_not_hash_to() {
        let key =
            ContentKey::from_secret(ContentKeyId { workpack_id: WorkpackId::from_bytes([1; 32]), epoch: 1 }, &[7; 32]);
        let (real, decoy) = (
            seal_object(b"the HSE lead's method statement", &key, &SeededEntropy::new(81)).unwrap(),
            seal_object(b"THE INSIDER'S TEXT", &key, &SeededEntropy::new(82)).unwrap(),
        );
        assert_ne!(real.version_id, decoy.version_id);
        assert_eq!(check_name(&decoy.bytes, real.version_id), Err(OBJECT_FINGERPRINT));
        assert_eq!(check_name(&real.bytes, real.version_id), Ok(()));
    }
}
