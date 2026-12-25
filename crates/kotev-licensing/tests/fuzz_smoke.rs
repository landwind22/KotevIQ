//! Untrusted licence bytes must not panic the verifier.
#![allow(clippy::unwrap_used, reason = "a panic in a test is a failed assertion")]

use kotev_crypto::SigningKey;
use kotev_crypto::entropy::SeededEntropy;
use kotev_licensing::verify;
use kotev_testkit::fixtures::{id, ts};

#[test]
fn fuzz_licence_bytes_never_panic() {
    let vendor = SigningKey::generate(&SeededEntropy::new(7)).unwrap().verifying_key();
    let pc = id(103);
    let now = ts("2027-06-01T00:00:00Z");
    for n in 0..64 {
        let bytes = vec![n; usize::from(n) * 13];
        let _ = verify(&bytes, &vendor, pc, now);
    }
    let _ = verify(b"{not a licence}", &vendor, pc, now);
}
