#![no_main]

use std::sync::OnceLock;

use kotev_crypto::{SigningKey, VerifyingKey};
use kotev_licensing::verify;
use kotev_testkit::fixtures::{id, ts};
use libfuzzer_sys::fuzz_target;

fn vendor() -> VerifyingKey {
    static KEY: OnceLock<VerifyingKey> = OnceLock::new();
    *KEY.get_or_init(|| SigningKey::from_seed(&[7; 32]).verifying_key())
}

fuzz_target!(|data: &[u8]| {
    let _ = verify(data, &vendor(), id(103), ts("2027-06-01T00:00:00Z"));
});
