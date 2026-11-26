//! Hybrid logical clock. Orders synced events across PCs whose clocks disagree,
//! and always moves forward on one device (rule C-08).

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

use crate::error::DomainError;
use crate::time::UtcMillis;

/// Wall-clock milliseconds plus a counter that breaks ties within one millisecond.
/// Written as `1795262190981:0003`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Hlc {
    wall_ms: u64,
    counter: u16,
}

impl Hlc {
    pub const ZERO: Self = Self { wall_ms: 0, counter: 0 };

    pub const fn new(wall_ms: u64, counter: u16) -> Self {
        Self { wall_ms, counter }
    }

    /// The next clock value for an event written on this device.
    #[must_use]
    pub fn tick(self, now: UtcMillis) -> Self {
        let now_ms = u64::try_from(now.get()).unwrap_or(0);
        if now_ms > self.wall_ms { Self::new(now_ms, 0) } else { self.successor() }
    }

    /// The next clock value after this device has seen `remote`.
    /// The result is greater than both, so an event always sorts after what its author had seen.
    #[must_use]
    pub fn merge(self, remote: Self, now: UtcMillis) -> Self {
        self.max(remote).tick(now)
    }

    fn successor(self) -> Self {
        match self.counter.checked_add(1) {
            Some(counter) => Self::new(self.wall_ms, counter),
            None => Self::new(self.wall_ms.saturating_add(1), 0),
        }
    }
}

impl fmt::Display for Hlc {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{:04}", self.wall_ms, self.counter)
    }
}

impl FromStr for Hlc {
    type Err = DomainError;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let (wall, counter) = s.split_once(':').ok_or(DomainError::MalformedHlc)?;
        Ok(Self::new(
            wall.parse().map_err(|_| DomainError::MalformedHlc)?,
            counter.parse().map_err(|_| DomainError::MalformedHlc)?,
        ))
    }
}

impl TryFrom<String> for Hlc {
    type Error = DomainError;
    fn try_from(s: String) -> Result<Self, Self::Error> {
        s.parse()
    }
}

impl From<Hlc> for String {
    fn from(hlc: Hlc) -> Self {
        hlc.to_string()
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    fn at(ms: i64) -> UtcMillis {
        UtcMillis::new(ms).unwrap()
    }

    #[test]
    fn it_reads_and_writes_the_envelope_format() {
        let hlc: Hlc = "1795262190981:0003".parse().unwrap();
        assert_eq!(hlc, Hlc::new(1_795_262_190_981, 3));
        assert_eq!(hlc.to_string(), "1795262190981:0003");
        assert_eq!("no-colon".parse::<Hlc>(), Err(DomainError::MalformedHlc));
        assert_eq!("12:x".parse::<Hlc>(), Err(DomainError::MalformedHlc));
    }

    #[test]
    fn c_08_tick_moves_forward_even_when_the_wall_clock_goes_back() {
        let first = Hlc::ZERO.tick(at(5_000));
        let second = first.tick(at(4_000));
        assert_eq!(first, Hlc::new(5_000, 0));
        assert_eq!(second, Hlc::new(5_000, 1));
    }

    #[test]
    fn the_counter_rolls_into_the_wall_time_instead_of_wrapping() {
        let full = Hlc::new(5_000, u16::MAX);
        assert_eq!(full.tick(at(5_000)), Hlc::new(5_001, 0));
    }

    proptest! {
        #[test]
        fn c_08_tick_is_strictly_increasing(wall in 0u64..u64::MAX / 2, counter: u16, now in 0i64..4_000_000_000_000) {
            let before = Hlc::new(wall, counter);
            prop_assert!(before.tick(at(now)) > before);
        }

        #[test]
        fn merge_is_greater_than_both_inputs(a in 0u64..1 << 50, b in 0u64..1 << 50, ca: u16, cb: u16, now in 0i64..4_000_000_000_000) {
            let (local, remote) = (Hlc::new(a, ca), Hlc::new(b, cb));
            let merged = local.merge(remote, at(now));
            prop_assert!(merged > local && merged > remote);
        }

        #[test]
        fn text_form_round_trips(wall: u64, counter: u16) {
            let hlc = Hlc::new(wall, counter);
            prop_assert_eq!(hlc.to_string().parse::<Hlc>(), Ok(hlc));
        }
    }
}
