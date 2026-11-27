//! Canonical bytes for everything this crate signs, fingerprints or binds as associated data.

use std::fmt;

use zeroize::Zeroizing;

/// A domain-separation tag and a list of fields, written so that no two different inputs
/// share a byte form.
///
/// Every part, the tag included, is its length as a big-endian `u64` followed by its bytes.
/// A signature or fingerprint is always taken over a `Framed`, never over re-serialised JSON,
/// so it does not depend on key order or white space. The tag names the purpose, so a
/// signature made for one purpose never verifies for another.
#[derive(Clone, PartialEq, Eq)]
pub struct Framed(Zeroizing<Vec<u8>>);

impl Framed {
    /// Frames `fields`, in order, under the purpose tag `domain`.
    pub fn new(domain: &'static str, fields: &[&[u8]]) -> Self {
        let parts = || std::iter::once(domain.as_bytes()).chain(fields.iter().copied());
        // One allocation of the exact size: a field may be secret, and a buffer that grows
        // would leave unwiped copies behind.
        let mut bytes = Zeroizing::new(Vec::with_capacity(parts().map(|part| 8 + part.len()).sum()));
        for part in parts() {
            bytes.extend_from_slice(&u64::try_from(part.len()).unwrap_or(u64::MAX).to_be_bytes());
            bytes.extend_from_slice(part);
        }
        Self(bytes)
    }

    /// The canonical bytes.
    pub fn as_bytes(&self) -> &[u8] {
        &self.0
    }
}

impl fmt::Debug for Framed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Framed").field("len", &self.0.len()).finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_part_is_written_as_its_length_then_its_bytes() {
        let framed = Framed::new("ab", &[b"c", b""]);
        let expected = [&[0, 0, 0, 0, 0, 0, 0, 2][..], b"ab", &[0, 0, 0, 0, 0, 0, 0, 1], b"c", &[0; 8]].concat();
        assert_eq!(framed.as_bytes(), expected);
    }

    #[test]
    fn moving_a_byte_between_fields_changes_the_bytes() {
        assert_ne!(Framed::new("d", &[b"ab", b"c"]), Framed::new("d", &[b"a", b"bc"]));
        assert_ne!(Framed::new("d", &[b"abc"]), Framed::new("d", &[b"abc", b""]));
    }

    #[test]
    fn the_same_fields_under_another_tag_give_other_bytes() {
        assert_ne!(Framed::new("licence", &[b"x"]), Framed::new("envelope", &[b"x"]));
    }

    #[test]
    fn debug_shows_no_field_bytes() {
        assert_eq!(format!("{:?}", Framed::new("d", &[b"secret"])), "Framed { len: 23, .. }");
    }
}
