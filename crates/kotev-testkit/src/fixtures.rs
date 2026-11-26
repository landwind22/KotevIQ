//! Small deterministic values for tests.

use kotev_domain::ids::{EvidenceId, Uuid7};
use kotev_domain::tender::{EvidenceForm, EvidenceRef, NonEmptyText, Sha256Hex};
use kotev_domain::time::{PlainDate, TzName, UtcMillis};

/// A `UUIDv7` that depends only on `n`, so test runs are repeatable.
pub fn uuid7(n: u64) -> Uuid7 {
    let b = n.to_be_bytes();
    Uuid7::from_parts(1_790_000_000_000 + n, &[b[6], b[7], b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7]])
}

/// The `n`th identifier of any kind.
pub fn id<T: From<Uuid7>>(n: u64) -> T {
    uuid7(n).into()
}

/// An instant from RFC 3339 text such as `2027-01-10T09:00:00Z`.
pub fn ts(text: &str) -> UtcMillis {
    let timestamp: jiff::Timestamp = text.parse().expect("an RFC 3339 timestamp");
    UtcMillis::new(timestamp.as_millisecond()).expect("a timestamp in range")
}

/// A calendar date from text such as `2027-01-10`.
pub fn date(text: &str) -> PlainDate {
    text.parse().expect("an ISO 8601 date")
}

pub fn tz(name: &str) -> TzName {
    TzName::parse(name).expect("a named IANA zone")
}

pub fn text(value: &str) -> NonEmptyText {
    NonEmptyText::new(value).expect("non-empty text")
}

/// A well-formed fingerprint that depends only on `n`.
pub fn sha(n: u8) -> Sha256Hex {
    Sha256Hex::parse(&format!("{n:02x}").repeat(32)).expect("64 hex characters")
}

/// Evidence `n`, a whole reference file, expiring on the given date if any.
pub fn evidence(n: u8, expires_on: Option<&str>) -> EvidenceRef {
    EvidenceRef {
        evidence_id: id::<EvidenceId>(9_000 + u64::from(n)),
        form: EvidenceForm::WholeFile,
        content_hash: sha(n),
        doc_date: None,
        expires_on: expires_on.map(date),
    }
}
