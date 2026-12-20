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

use chacha20poly1305::aead::AeadInOut as _;
use kotev_app::ports::{PortError, PortErrorKind, PortResult};
use kotev_domain::ids::{VersionId, WorkpackId};

use crate::content_key::{ContentKey, ContentKeyId, ENCRYPTION_FAILED, NONCE_LEN, TAG_LEN};
use crate::entropy::Entropy;
use crate::framing::Framed;
use crate::names;
use crate::vault::KeyVault;

/// The largest stored object this build writes or reads.
pub const MAX_OBJECT_BYTES: usize = 128 * 1024 * 1024;

/// Plaintext chunk size used by the streaming/chunked `KIQ2` AEAD format (64 KiB).
pub const CHUNK_SIZE: usize = 64 * 1024;

const MAGIC: &[u8; 4] = b"KIQ1";
const MAGIC_V2: &[u8; 4] = b"KIQ2";
const HEADER_LEN: usize = MAGIC.len() + size_of::<u32>() + NONCE_LEN;
const HEADER_V2_LEN: usize = MAGIC_V2.len() + size_of::<u32>() + NONCE_LEN + size_of::<u32>() + size_of::<u32>();
const AEAD_DOMAIN: &str = "KotevIQ/section-object/aead/v1";
const AEAD_DOMAIN_V2: &str = "KotevIQ/section-object/aead/v2";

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

fn chunk_associated_data(
    id: ContentKeyId,
    chunk_size: u32,
    chunk_count: u32,
    chunk_index: u32,
    is_final: bool,
) -> Framed {
    Framed::new(
        AEAD_DOMAIN_V2,
        &[
            &id.workpack_id.to_bytes(),
            &id.epoch.to_be_bytes(),
            &chunk_size.to_be_bytes(),
            &chunk_count.to_be_bytes(),
            &chunk_index.to_be_bytes(),
            &[u8::from(is_final)],
        ],
    )
}

fn chunk_nonce(base_nonce: &[u8; NONCE_LEN], chunk_index: u32) -> [u8; NONCE_LEN] {
    let mut nonce = *base_nonce;
    let counter = u64::from(chunk_index).to_be_bytes();
    for (slot, byte) in nonce[NONCE_LEN - 8..].iter_mut().zip(counter) {
        *slot ^= byte;
    }
    nonce
}

/// Encrypts one section version under the tender's current key and names it (`KIQ1` single-shot).
pub fn seal_object(draft: &[u8], key: &ContentKey, entropy: &dyn Entropy) -> PortResult<SealedObject> {
    if draft.len() > MAX_OBJECT_BYTES - HEADER_LEN - TAG_LEN {
        return Err(OBJECT_TOO_LARGE);
    }
    let (nonce, ciphertext) = key.encrypt(&associated_data(key.id()), draft, entropy)?;
    let bytes = [&MAGIC[..], &key.id().epoch.to_be_bytes(), &nonce, &ciphertext].concat();
    let version_id = names::version_id(&bytes);
    Ok(SealedObject { bytes, version_id })
}

/// Encrypts one section version as a chunked streaming AEAD object (`KIQ2`, 64 KiB chunks).
///
/// Each chunk uses a distinct derived XChaCha20-Poly1305 nonce and binds `(workpack_id, epoch,
/// chunk_size, chunk_count, chunk_index, is_final)` into its associated data, preventing chunk
/// reordering, duplication, truncation, or cross-Work-Pack substitution.
pub fn seal_object_chunked(draft: &[u8], key: &ContentKey, entropy: &dyn Entropy) -> PortResult<SealedObject> {
    let chunk_size = u32::try_from(CHUNK_SIZE).map_err(|_| OBJECT_TOO_LARGE)?;
    let chunk_total = if draft.is_empty() { 1 } else { draft.len().div_ceil(CHUNK_SIZE) };
    let chunk_count = u32::try_from(chunk_total).map_err(|_| OBJECT_TOO_LARGE)?;
    let estimated = HEADER_V2_LEN
        .saturating_add(draft.len())
        .saturating_add(chunk_total.saturating_mul(size_of::<u32>() + TAG_LEN));
    if estimated > MAX_OBJECT_BYTES {
        return Err(OBJECT_TOO_LARGE);
    }

    let mut base_nonce = [0u8; NONCE_LEN];
    entropy.fill(&mut base_nonce)?;
    let mut bytes = Vec::with_capacity(estimated);
    bytes.extend_from_slice(MAGIC_V2);
    bytes.extend_from_slice(&key.id().epoch.to_be_bytes());
    bytes.extend_from_slice(&base_nonce);
    bytes.extend_from_slice(&chunk_size.to_be_bytes());
    bytes.extend_from_slice(&chunk_count.to_be_bytes());

    let cipher = key.cipher();
    for idx in 0..chunk_total {
        let start = idx * CHUNK_SIZE;
        let end = (start + CHUNK_SIZE).min(draft.len());
        let plain = if draft.is_empty() { &[][..] } else { &draft[start..end] };
        let chunk_index = u32::try_from(idx).map_err(|_| OBJECT_TOO_LARGE)?;
        let is_final = idx + 1 == chunk_total;
        let aad = chunk_associated_data(key.id(), chunk_size, chunk_count, chunk_index, is_final);
        let nonce = chunk_nonce(&base_nonce, chunk_index);
        let ct_len = u32::try_from(plain.len() + TAG_LEN).map_err(|_| OBJECT_TOO_LARGE)?;
        bytes.extend_from_slice(&ct_len.to_be_bytes());
        let payload_start = bytes.len();
        bytes.extend_from_slice(plain);
        let tag = cipher
            .encrypt_inout_detached((&nonce).into(), aad.as_bytes(), (&mut bytes[payload_start..]).into())
            .map_err(|_| ENCRYPTION_FAILED)?;
        bytes.extend_from_slice(&tag);
    }
    if bytes.len() > MAX_OBJECT_BYTES {
        return Err(OBJECT_TOO_LARGE);
    }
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

/// Checks and decrypts the object stored as `version_id` in `workpack_id` (`KIQ1` or `KIQ2`).
///
/// The name is checked first, over the stored bytes, so nothing is parsed or decrypted
/// unless it is what the author published.
pub fn open_object<V>(bytes: &[u8], workpack_id: WorkpackId, version_id: VersionId, vault: &V) -> PortResult<Vec<u8>>
where
    V: KeyVault + ?Sized,
{
    check_name(bytes, version_id)?;
    if bytes.starts_with(MAGIC_V2) {
        return open_object_v2(bytes, workpack_id, vault);
    }
    let (epoch, nonce, ciphertext) = parse(bytes).ok_or(OBJECT_MALFORMED)?;

    let id = ContentKeyId { workpack_id, epoch };
    let key = vault.load(id)?.ok_or(OBJECT_UNKNOWN_EPOCH)?;
    key.decrypt(&associated_data(id), nonce, ciphertext).ok_or(OBJECT_CIPHERTEXT)
}

fn open_object_v2<V>(bytes: &[u8], workpack_id: WorkpackId, vault: &V) -> PortResult<Vec<u8>>
where
    V: KeyVault + ?Sized,
{
    let (magic, rest) = bytes.split_first_chunk::<4>().ok_or(OBJECT_MALFORMED)?;
    if magic != MAGIC_V2 {
        return Err(OBJECT_MALFORMED);
    }
    let (epoch_bytes, rest) = rest.split_first_chunk::<4>().ok_or(OBJECT_MALFORMED)?;
    let (base_nonce, rest) = rest.split_first_chunk::<NONCE_LEN>().ok_or(OBJECT_MALFORMED)?;
    let (chunk_size_bytes, rest) = rest.split_first_chunk::<4>().ok_or(OBJECT_MALFORMED)?;
    let (chunk_count_bytes, mut rest) = rest.split_first_chunk::<4>().ok_or(OBJECT_MALFORMED)?;

    let epoch = u32::from_be_bytes(*epoch_bytes);
    let chunk_size = u32::from_be_bytes(*chunk_size_bytes);
    let chunk_count = u32::from_be_bytes(*chunk_count_bytes);
    let chunk_count_usize = usize::try_from(chunk_count).map_err(|_| OBJECT_MALFORMED)?;
    if usize::try_from(chunk_size).ok() != Some(CHUNK_SIZE) || chunk_count_usize == 0 {
        return Err(OBJECT_MALFORMED);
    }
    let non_final_frame = size_of::<u32>() + CHUNK_SIZE + TAG_LEN;
    let min_body = (chunk_count_usize - 1)
        .checked_mul(non_final_frame)
        .and_then(|n| n.checked_add(size_of::<u32>() + TAG_LEN))
        .ok_or(OBJECT_MALFORMED)?;
    if rest.len() < min_body {
        return Err(OBJECT_MALFORMED);
    }

    let id = ContentKeyId { workpack_id, epoch };
    let key = vault.load(id)?.ok_or(OBJECT_UNKNOWN_EPOCH)?;
    let cipher = key.cipher();
    let expected_plain = rest.len().saturating_sub(chunk_count_usize.saturating_mul(size_of::<u32>() + TAG_LEN));
    let mut out = Vec::with_capacity(expected_plain);
    for chunk_index in 0..chunk_count {
        let (ct_len_bytes, after_len) = rest.split_first_chunk::<4>().ok_or(OBJECT_MALFORMED)?;
        let ct_len = usize::try_from(u32::from_be_bytes(*ct_len_bytes)).map_err(|_| OBJECT_MALFORMED)?;
        let is_final = chunk_index + 1 == chunk_count;
        let valid_len =
            if is_final { (TAG_LEN..=CHUNK_SIZE + TAG_LEN).contains(&ct_len) } else { ct_len == CHUNK_SIZE + TAG_LEN };
        if !valid_len || ct_len > after_len.len() {
            return Err(OBJECT_MALFORMED);
        }
        let (ct, next) = after_len.split_at(ct_len);
        rest = next;
        let (ciphertext, tag_slice) = ct.split_at(ct_len - TAG_LEN);
        let tag_arr: &[u8; TAG_LEN] = tag_slice.try_into().map_err(|_| OBJECT_MALFORMED)?;
        let aad = chunk_associated_data(id, chunk_size, chunk_count, chunk_index, is_final);
        let nonce = chunk_nonce(base_nonce, chunk_index);
        let plain_start = out.len();
        out.extend_from_slice(ciphertext);
        cipher
            .decrypt_inout_detached((&nonce).into(), aad.as_bytes(), (&mut out[plain_start..]).into(), tag_arr.into())
            .map_err(|_| OBJECT_CIPHERTEXT)?;
    }
    if !rest.is_empty() {
        return Err(OBJECT_MALFORMED);
    }
    Ok(out)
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

    #[test]
    fn chunked_v2_roundtrips_empty_boundary_and_multi_chunk_and_rejects_reorder_or_truncation() {
        let here = ContentKeyId { workpack_id: WorkpackId::from_bytes([9; 32]), epoch: 1 };
        let elsewhere = ContentKeyId { workpack_id: WorkpackId::from_bytes([8; 32]), epoch: 1 };
        let vault = vault_with_one_secret_under([here, ContentKeyId { epoch: 2, ..here }, elsewhere]);
        let key = ContentKey::from_secret(here, &[7; 32]);

        for payload in [Vec::new(), vec![0x5Au8; CHUNK_SIZE], vec![0x3Cu8; CHUNK_SIZE * 2 + 137]] {
            let sealed = seal_object_chunked(&payload, &key, &SeededEntropy::new(83)).unwrap();
            assert!(sealed.bytes.starts_with(MAGIC_V2));
            let opened = open_object(&sealed.bytes, here.workpack_id, sealed.version_id, &vault).unwrap();
            assert_eq!(opened, payload);
            assert_eq!(
                open_object(&sealed.bytes, elsewhere.workpack_id, sealed.version_id, &vault),
                Err(OBJECT_CIPHERTEXT)
            );
        }

        let mut payload = vec![0x11u8; CHUNK_SIZE];
        payload.extend(vec![0x22u8; CHUNK_SIZE]);
        let sealed = seal_object_chunked(&payload, &key, &SeededEntropy::new(84)).unwrap();
        let chunk0_len =
            u32::from_be_bytes(sealed.bytes[HEADER_V2_LEN..HEADER_V2_LEN + 4].try_into().unwrap()) as usize;
        let split = HEADER_V2_LEN + 4 + chunk0_len;
        let mut reordered = Vec::with_capacity(sealed.bytes.len());
        reordered.extend_from_slice(&sealed.bytes[..HEADER_V2_LEN]);
        reordered.extend_from_slice(&sealed.bytes[split..]);
        reordered.extend_from_slice(&sealed.bytes[HEADER_V2_LEN..split]);
        let reordered_id = names::version_id(&reordered);
        assert_eq!(open_object(&reordered, here.workpack_id, reordered_id, &vault), Err(OBJECT_CIPHERTEXT));

        let mut truncated = sealed.bytes[..split].to_vec();
        truncated[HEADER_V2_LEN - 4..HEADER_V2_LEN].copy_from_slice(&1u32.to_be_bytes());
        let truncated_id = names::version_id(&truncated);
        assert_eq!(open_object(&truncated, here.workpack_id, truncated_id, &vault), Err(OBJECT_CIPHERTEXT));
    }

    #[test]
    fn chunked_v2_refuses_crafted_non_standard_chunk_size_before_decryption() {
        let here = ContentKeyId { workpack_id: WorkpackId::from_bytes([9; 32]), epoch: 1 };
        let vault = vault_with_one_secret_under([
            here,
            ContentKeyId { epoch: 2, ..here },
            ContentKeyId { workpack_id: WorkpackId::from_bytes([8; 32]), epoch: 1 },
        ]);
        let key = ContentKey::from_secret(here, &[7; 32]);
        let sealed = seal_object_chunked(&vec![0x11u8; CHUNK_SIZE + 1], &key, &SeededEntropy::new(85)).unwrap();
        let mut tiny_chunk = sealed.bytes.clone();
        tiny_chunk[HEADER_V2_LEN - 8..HEADER_V2_LEN - 4].copy_from_slice(&1u32.to_be_bytes());
        let tiny_id = names::version_id(&tiny_chunk);
        assert_eq!(open_object(&tiny_chunk, here.workpack_id, tiny_id, &vault), Err(OBJECT_MALFORMED));
    }
}
