//! Section version files: the encrypted draft that travels beside its `SectionVersionPublished` event.
//!
//! # What the event's `sha256` fingerprints
//!
//! The fingerprint in `SectionVersionPublished.sha256` is SHA-256 over the whole stored
//! object, exactly the bytes [`seal_object`] returns: header, nonce and ciphertext. It is not
//! a hash of the draft. Two things follow:
//!
//! - anyone who holds the event can check the object before decrypting it, and a host or a
//!   backup tool can check it without any key;
//! - the fingerprint reveals nothing about the draft, and the same draft published twice
//!   gets two unrelated fingerprints.
//!
//! The event is signed by its author's device, so the fingerprint also ties the object to
//! that author. The AEAD alone would only show that some key holder wrote it.
//!
//! # Layout
//!
//! `"KIQ1"`, the key epoch as four big-endian bytes, a 24-byte nonce, then the
//! XChaCha20-Poly1305 ciphertext. The Work Pack, the epoch and the version ID are the
//! associated data.

use std::fmt;

use kotev_app::ports::{PortError, PortErrorKind, PortResult};
use kotev_domain::event::SectionVersionPublished;
use kotev_domain::ids::{VersionId, WorkpackId};
use kotev_domain::tender::Sha256Hex;

use crate::content_key::{ContentKey, ContentKeyId, NONCE_LEN, TAG_LEN};
use crate::digest::sha256_hex;
use crate::entropy::Entropy;
use crate::framing::Framed;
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
/// The stored bytes are not the bytes the signed event fingerprints.
pub const OBJECT_FINGERPRINT: PortError = PortError::new(PortErrorKind::Corrupt, "object fingerprint");
/// The bytes are too short or do not start with the object header.
pub const OBJECT_MALFORMED: PortError = PortError::new(PortErrorKind::Corrupt, "object malformed");
/// This PC holds no key for the object's epoch.
pub const OBJECT_UNKNOWN_EPOCH: PortError = PortError::new(PortErrorKind::NotFound, "object key epoch unknown");
/// The ciphertext does not decrypt as this version of this Work Pack.
pub const OBJECT_CIPHERTEXT: PortError = PortError::new(PortErrorKind::Corrupt, "object ciphertext");

/// An encrypted section file and the fingerprint to publish with it.
#[derive(Clone, PartialEq, Eq)]
pub struct SealedObject {
    /// The bytes to store under the version's object name.
    pub bytes: Vec<u8>,
    /// The value for `SectionVersionPublished.sha256`.
    pub sha256: Sha256Hex,
}

impl fmt::Debug for SealedObject {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SealedObject").field("len", &self.bytes.len()).field("sha256", &self.sha256).finish()
    }
}

fn associated_data(id: ContentKeyId, version_id: VersionId) -> Framed {
    Framed::new(
        AEAD_DOMAIN,
        &[&id.workpack_id.get().get().into_bytes(), &id.epoch.to_be_bytes(), &version_id.get().get().into_bytes()],
    )
}

/// Encrypts one section version under the tender's current key.
pub fn seal_object(
    version_id: VersionId,
    draft: &[u8],
    key: &ContentKey,
    entropy: &dyn Entropy,
) -> PortResult<SealedObject> {
    if draft.len() > MAX_OBJECT_BYTES - HEADER_LEN - TAG_LEN {
        return Err(OBJECT_TOO_LARGE);
    }
    let (nonce, ciphertext) = key.encrypt(&associated_data(key.id(), version_id), draft, entropy)?;
    let bytes = [&MAGIC[..], &key.id().epoch.to_be_bytes(), &nonce, &ciphertext].concat();
    let sha256 = sha256_hex(&bytes);
    Ok(SealedObject { bytes, sha256 })
}

/// Checks and decrypts the object that `published` names.
///
/// The fingerprint from the signed event is checked first, over the stored bytes, so
/// nothing is parsed or decrypted unless it is what the author published.
pub fn open_object<V>(
    bytes: &[u8],
    workpack_id: WorkpackId,
    published: &SectionVersionPublished,
    vault: &V,
) -> PortResult<Vec<u8>>
where
    V: KeyVault + ?Sized,
{
    if bytes.len() > MAX_OBJECT_BYTES {
        return Err(OBJECT_TOO_LARGE);
    }
    if sha256_hex(bytes) != published.sha256 {
        return Err(OBJECT_FINGERPRINT);
    }
    let (epoch, nonce, ciphertext) = parse(bytes).ok_or(OBJECT_MALFORMED)?;

    let id = ContentKeyId { workpack_id, epoch };
    let key = vault.load(id)?.ok_or(OBJECT_UNKNOWN_EPOCH)?;
    key.decrypt(&associated_data(id, published.version_id), nonce, ciphertext).ok_or(OBJECT_CIPHERTEXT)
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
    use kotev_testkit::World;
    use kotev_testkit::fixtures::id;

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
        let mut world = World::new();
        world.create_tender();
        let here = ContentKeyId { workpack_id: world.workpack_id, epoch: 1 };
        let next_epoch = ContentKeyId { epoch: 2, ..here };
        let elsewhere = ContentKeyId { workpack_id: id(9_000), epoch: 1 };
        let vault = vault_with_one_secret_under([here, next_epoch, elsewhere]);

        let version = world.version_body(world.hse_section);
        let key = ContentKey::from_secret(here, &[7; 32]);
        let sealed = seal_object(version.version_id, b"draft", &key, &SeededEntropy::new(80)).unwrap();
        let event = SectionVersionPublished { sha256: sealed.sha256.clone(), ..version };
        assert_eq!(open_object(&sealed.bytes, here.workpack_id, &event, &vault).as_deref(), Ok(&b"draft"[..]));

        // Copied into another Work Pack whose key happens to be the same bytes.
        assert_eq!(open_object(&sealed.bytes, elsewhere.workpack_id, &event, &vault), Err(OBJECT_CIPHERTEXT));

        // The header's epoch rewritten, and the event's fingerprint recomputed to match.
        let mut rewritten = sealed.bytes.clone();
        rewritten[4..8].copy_from_slice(&2u32.to_be_bytes());
        let vouched = SectionVersionPublished { sha256: sha256_hex(&rewritten), ..event };
        assert_eq!(open_object(&rewritten, here.workpack_id, &vouched, &vault), Err(OBJECT_CIPHERTEXT));
    }
}
