use std::num::NonZeroU32;

use kotev_app::ports::{PortError, PortErrorKind, PortResult};
use kotev_domain::ids::{KeyId, Uuid7, WorkpackId};
use kotev_domain::org::Department;
use kotev_domain::readiness::Band;
use kotev_domain::time::{PlainDate, TzName, UtcMillis};
use kotev_store::InAppAlert;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReleaseMeta {
    pub round: u32,
    pub insertions: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum AlertDetail {
    DeadlineReminder,
    DeadlineConfirmed { tender_title: String },
    DeadlineUpdated { tender_title: String },
    MilestoneReminder { milestone: Option<String> },
    SectionPublished { department: Department },
    ReadinessChanged { from: Band, to: Band, blocked: bool },
    MandatoryGateOpen,
    AddendumUpdated { added: u32, changed: u32, removed: u32 },
    MissingItemDue { brief: String, due_at: UtcMillis, due_tz: TzName },
    ReleaseApproved { tender_title: String, release: Option<ReleaseMeta> },
    ReviewRelease { tender_title: String },
    WithAuthority,
    KeyRotatedHere,
    TenderKeyEpoch { epoch: NonZeroU32 },
    PersonRemoved,
    KeyHandedOver,
    LicenceExpiring { days_left: u32 },
    LicenceExpired,
    IndexingFinished { files_indexed: u32, files_locked: u32 },
    RetentionEnding { tender_title: String, ends_on: PlainDate, auto_delete: bool },
    EvidenceExpiring { clause_ref: Option<String>, expires_on: PlainDate },
    Legacy { summary: String },
}

impl AlertDetail {
    pub fn from_stored(detail_json: Option<&str>, legacy_summary: String) -> PortResult<Self> {
        match detail_json {
            None => Ok(Self::Legacy { summary: legacy_summary }),
            Some(raw) => serde_json::from_str::<Self>(raw)
                .map_err(|_| PortError::new(PortErrorKind::Corrupt, "in_app_alert detail_json")),
        }
    }
}

pub fn new_in_app_alert(
    alert_id: Uuid7,
    tender_id: Option<WorkpackId>,
    code: &str,
    recipient_key: Option<KeyId>,
    detail: &AlertDetail,
    created_at: UtcMillis,
    dedupe_key: String,
) -> PortResult<InAppAlert> {
    let encoded = serde_json::to_string(detail)
        .map_err(|_| PortError::new(PortErrorKind::Invalid, "serialize in_app_alert detail"))?;
    Ok(InAppAlert {
        alert_id,
        tender_id,
        code: code.to_owned(),
        recipient_key,
        summary: code.to_owned(),
        detail_json: Some(encoded),
        created_at,
        acknowledged_at: None,
        dedupe_key,
    })
}

#[cfg(test)]
mod tests {
    use kotev_testkit::fixtures::{date, id, ts, workpack};

    use super::*;

    #[test]
    fn alert_detail_round_trips_all_structured_variants_and_falls_back_on_legacy() {
        let cases = vec![
            AlertDetail::DeadlineReminder,
            AlertDetail::DeadlineConfirmed { tender_title: "Lot 2".to_owned() },
            AlertDetail::DeadlineUpdated { tender_title: "Lot 2".to_owned() },
            AlertDetail::MilestoneReminder { milestone: Some("Review".to_owned()) },
            AlertDetail::MilestoneReminder { milestone: None },
            AlertDetail::SectionPublished { department: Department::Hse },
            AlertDetail::ReadinessChanged { from: Band::NoGo, to: Band::Intermediate, blocked: true },
            AlertDetail::MandatoryGateOpen,
            AlertDetail::AddendumUpdated { added: 2, changed: 1, removed: 0 },
            AlertDetail::MissingItemDue {
                brief: "ISO 45001".to_owned(),
                due_at: ts("2027-03-10T15:00:00Z"),
                due_tz: TzName::parse("Africa/Lagos").unwrap(),
            },
            AlertDetail::ReleaseApproved {
                tender_title: "Lot 2".to_owned(),
                release: Some(ReleaseMeta { round: 1, insertions: 3 }),
            },
            AlertDetail::ReleaseApproved { tender_title: "Lot 2".to_owned(), release: None },
            AlertDetail::ReviewRelease { tender_title: "Lot 2".to_owned() },
            AlertDetail::WithAuthority,
            AlertDetail::KeyRotatedHere,
            AlertDetail::TenderKeyEpoch { epoch: NonZeroU32::new(2).unwrap() },
            AlertDetail::PersonRemoved,
            AlertDetail::KeyHandedOver,
            AlertDetail::LicenceExpiring { days_left: 7 },
            AlertDetail::LicenceExpired,
            AlertDetail::IndexingFinished { files_indexed: 12, files_locked: 1 },
            AlertDetail::RetentionEnding {
                tender_title: "Lot 2".to_owned(),
                ends_on: date("2027-05-02"),
                auto_delete: true,
            },
            AlertDetail::EvidenceExpiring { clause_ref: Some("4.1".to_owned()), expires_on: date("2027-04-01") },
            AlertDetail::EvidenceExpiring { clause_ref: None, expires_on: date("2027-04-01") },
        ];
        assert_eq!(cases.len(), 24);
        for case in cases {
            let stored = new_in_app_alert(
                id(1),
                Some(workpack(2)),
                "N-01",
                None,
                &case,
                ts("2027-02-01T10:00:00Z"),
                "k".to_owned(),
            )
            .unwrap();
            assert_eq!(stored.summary, "N-01");
            assert_eq!(AlertDetail::from_stored(stored.detail_json.as_deref(), stored.summary).unwrap(), case);
        }

        assert_eq!(
            AlertDetail::from_stored(None, "Old English".to_owned()).unwrap(),
            AlertDetail::Legacy { summary: "Old English".to_owned() }
        );
        assert_eq!(
            AlertDetail::from_stored(Some("{bad json"), "Fallback".to_owned()).unwrap_err().kind,
            PortErrorKind::Corrupt
        );
        assert_eq!(
            AlertDetail::from_stored(Some(r#"{"kind":"tender_key_epoch","epoch":0}"#), "Fallback".to_owned())
                .unwrap_err()
                .kind,
            PortErrorKind::Corrupt
        );
    }
}
