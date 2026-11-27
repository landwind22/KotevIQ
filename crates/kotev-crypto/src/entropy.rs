//! Randomness. Every key, nonce and share in this crate draws from one `Entropy`, so the
//! product reads the operating system through one function and a test can repeat a run.

use std::convert::Infallible;

// `hpke` and `vsss-rs` both take this `rand_core`, so one adapter serves both.
use hpke::rand_core::{TryCryptoRng, TryRng};
use kotev_app::ports::{PortError, PortErrorKind, PortResult};

/// The operating system could not supply random bytes.
pub const ENTROPY_UNAVAILABLE: PortError = PortError::new(PortErrorKind::Unavailable, "os entropy");

/// A source of secret random bytes.
pub trait Entropy: Send + Sync {
    /// Fills `out` completely, or fails. A caller never uses `out` after a failure.
    fn fill(&self, out: &mut [u8]) -> PortResult<()>;
}

/// The operating system's generator. This is the only source the product uses.
#[derive(Debug, Clone, Copy, Default)]
pub struct OsEntropy;

impl Entropy for OsEntropy {
    fn fill(&self, out: &mut [u8]) -> PortResult<()> {
        getrandom::fill(out).map_err(|_| ENTROPY_UNAVAILABLE)
    }
}

/// Repeatable bytes for tests: SHA-256 over a seed and a counter. It is not secret.
#[cfg(any(test, feature = "test-util"))]
#[derive(Debug)]
pub struct SeededEntropy {
    seed: u64,
    counter: std::sync::atomic::AtomicU64,
}

#[cfg(any(test, feature = "test-util"))]
impl SeededEntropy {
    pub const fn new(seed: u64) -> Self {
        Self { seed, counter: std::sync::atomic::AtomicU64::new(0) }
    }
}

#[cfg(any(test, feature = "test-util"))]
impl Entropy for SeededEntropy {
    fn fill(&self, out: &mut [u8]) -> PortResult<()> {
        for chunk in out.chunks_mut(32) {
            let counter = self.counter.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let block = crate::digest::sha256(&[self.seed.to_be_bytes(), counter.to_be_bytes()].concat());
            chunk.copy_from_slice(&block[..chunk.len()]);
        }
        Ok(())
    }
}

/// Runs a library call that wants an infallible generator.
///
/// The libraries cannot report a failed read, so the adapter records it and hands them zeros.
/// The result of the call is then dropped here and the failure returned in its place, which
/// is why the adapter can only be reached through this function.
pub(crate) fn with_rng<T>(entropy: &dyn Entropy, call: impl FnOnce(&mut EntropyRng<'_>) -> T) -> PortResult<T> {
    let mut rng = EntropyRng { entropy, failed: None };
    let out = call(&mut rng);
    match rng.failed {
        Some(failure) => Err(failure),
        None => Ok(out),
    }
}

pub(crate) struct EntropyRng<'a> {
    entropy: &'a dyn Entropy,
    failed: Option<PortError>,
}

impl TryRng for EntropyRng<'_> {
    type Error = Infallible;

    fn try_next_u32(&mut self) -> Result<u32, Infallible> {
        let mut bytes = [0u8; 4];
        self.try_fill_bytes(&mut bytes)?;
        Ok(u32::from_le_bytes(bytes))
    }

    fn try_next_u64(&mut self) -> Result<u64, Infallible> {
        let mut bytes = [0u8; 8];
        self.try_fill_bytes(&mut bytes)?;
        Ok(u64::from_le_bytes(bytes))
    }

    fn try_fill_bytes(&mut self, dst: &mut [u8]) -> Result<(), Infallible> {
        if let Err(failure) = self.entropy.fill(dst) {
            dst.fill(0);
            self.failed = Some(failure);
        }
        Ok(())
    }
}

impl TryCryptoRng for EntropyRng<'_> {}

#[cfg(test)]
pub(crate) mod tests {
    use hpke::rand_core::Rng as _;

    use super::*;

    /// A source that always fails, to prove no key is ever built from the zeros it leaves behind.
    #[derive(Debug)]
    pub(crate) struct NoEntropy;

    impl Entropy for NoEntropy {
        fn fill(&self, _out: &mut [u8]) -> PortResult<()> {
            Err(ENTROPY_UNAVAILABLE)
        }
    }

    #[test]
    fn the_operating_system_source_fills_the_buffer() {
        let (mut first, mut second) = ([0u8; 32], [0u8; 32]);
        OsEntropy.fill(&mut first).unwrap();
        OsEntropy.fill(&mut second).unwrap();
        assert_ne!(first, [0u8; 32]);
        assert_ne!(first, second);
    }

    #[test]
    fn the_seeded_source_repeats_for_one_seed_and_differs_for_another() {
        let draw = |seed| {
            let mut out = [0u8; 80];
            SeededEntropy::new(seed).fill(&mut out).unwrap();
            out
        };
        assert_eq!(draw(1), draw(1));
        assert_ne!(draw(1), draw(2));
    }

    #[test]
    fn a_failed_read_discards_what_the_library_made_from_it() {
        let result = with_rng(&NoEntropy, |rng| {
            let mut made_from_zeros = [0xffu8; 16];
            rng.fill_bytes(&mut made_from_zeros);
            made_from_zeros
        });
        assert_eq!(result, Err(ENTROPY_UNAVAILABLE));
    }

    #[test]
    fn a_good_read_passes_the_bytes_through_unchanged() {
        let mut expected = [0u8; 16];
        SeededEntropy::new(9).fill(&mut expected).unwrap();
        let drawn = with_rng(&SeededEntropy::new(9), |rng| {
            let mut out = [0u8; 16];
            rng.fill_bytes(&mut out);
            out
        });
        assert_eq!(drawn, Ok(expected));
    }
}
