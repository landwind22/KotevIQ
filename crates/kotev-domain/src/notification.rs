//! Alerts. Anything that leaves the app carries the tender title, the deadline and the days
//! remaining, and nothing else (rule C-12). `ExternalPayload` has exactly those three fields,
//! so an external channel cannot be handed more.

use serde::{Deserialize, Serialize};

use crate::error::DomainError;
use crate::tender::{Channel, Tender};
use crate::time::{Deadline, UtcMillis};

/// The only extra wording an external alert may carry.
pub const ACTION_NEEDED: &str = "Action needed in KotevIQ";

/// The whole content of an email, SMS, phone push or calendar entry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExternalPayload {
    pub tender_title: String,
    pub deadline: Deadline,
    pub days_remaining: i32,
}

impl ExternalPayload {
    /// `None` until the Authority has confirmed the deadline: reminders start only after that.
    pub fn for_tender(tender: &Tender, now: UtcMillis) -> Option<Self> {
        let deadline = tender.confirmed.as_ref()?.deadline.clone();
        Some(Self {
            tender_title: tender.title.as_str().to_owned(),
            days_remaining: deadline.days_remaining(now),
            deadline,
        })
    }
}

/// The alerts catalogue, N-01 to N-20.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum AlertCode {
    #[serde(rename = "N-01")]
    DeadlineReminder,
    #[serde(rename = "N-02")]
    DeadlineConfirmedOrChanged,
    #[serde(rename = "N-03")]
    InternalMilestone,
    #[serde(rename = "N-04")]
    Countdown,
    #[serde(rename = "N-05")]
    NewSectionVersion,
    #[serde(rename = "N-06")]
    ReadinessBandChanged,
    #[serde(rename = "N-07")]
    TenderBlocked,
    #[serde(rename = "N-08")]
    AddendumAffectsSection,
    #[serde(rename = "N-09")]
    MissingItemOverdue,
    #[serde(rename = "N-10")]
    ReleaseApproved,
    #[serde(rename = "N-11")]
    ReviewNeeded,
    #[serde(rename = "N-12")]
    WithAuthority,
    #[serde(rename = "N-13")]
    KeyChanged,
    #[serde(rename = "N-14")]
    LicenceExpiring,
    #[serde(rename = "N-15")]
    IndexingFinished,
    #[serde(rename = "N-16")]
    ModeBSendAwaitingConfirmation,
    #[serde(rename = "N-17")]
    SyncProblem,
    #[serde(rename = "N-18")]
    ShredComingUp,
    #[serde(rename = "N-19")]
    ClockWrong,
    #[serde(rename = "N-20")]
    ProvenDocumentExpiring,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NotificationStatus {
    Scheduled,
    /// Claimed by one sender, so two processes never send the same reminder.
    Sending,
    Sent,
    Delivered,
    Failed,
    /// Every retry and every route failed. The Authority Desk shows it.
    Escalated,
    /// Withdrawn, for example because the deadline moved.
    Cancelled,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeliveryStep {
    Claim,
    Sent,
    Delivered,
    Failed,
    Escalate,
    Cancel,
}

impl NotificationStatus {
    /// The status after `step`, or an error when the step is not allowed from here.
    pub fn after(self, step: DeliveryStep) -> Result<Self, DomainError> {
        match (self, step) {
            (Self::Scheduled | Self::Failed, DeliveryStep::Claim) => Ok(Self::Sending),
            (Self::Sending, DeliveryStep::Sent) => Ok(Self::Sent),
            (Self::Sent, DeliveryStep::Delivered) => Ok(Self::Delivered),
            (Self::Sending, DeliveryStep::Failed) => Ok(Self::Failed),
            (Self::Failed, DeliveryStep::Escalate) => Ok(Self::Escalated),
            (Self::Scheduled | Self::Failed, DeliveryStep::Cancel) => Ok(Self::Cancelled),
            _ => Err(DomainError::WrongNotificationState),
        }
    }
}

/// How many times a channel is tried before the alert moves to the next route.
/// Email is retried 3 times over 30 minutes, and SMS twice.
pub const fn max_attempts(channel: Channel) -> u32 {
    match channel {
        Channel::Email => 3,
        Channel::Sms => 2,
        Channel::InApp | Channel::Os | Channel::Ics | Channel::Push => 1,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn c_12_an_external_payload_has_exactly_the_three_allowed_fields() {
        let payload = ExternalPayload {
            tender_title: "Pipeline EPC".into(),
            deadline: Deadline {
                at: UtcMillis::new(1_800_000_000_000).unwrap(),
                tz: crate::time::TzName::parse("Africa/Lagos").unwrap(),
            },
            days_remaining: 3,
        };
        let json = serde_json::to_value(&payload).unwrap();
        let mut fields: Vec<_> = json.as_object().unwrap().keys().cloned().collect();
        fields.sort();
        assert_eq!(fields, ["days_remaining", "deadline", "tender_title"]);
    }

    #[test]
    fn c_12_an_external_payload_refuses_any_extra_field() {
        let with_readiness = r#"{"tender_title":"T","deadline":{"at":1,"tz":"UTC"},"days_remaining":1,"readiness":97}"#;
        assert!(serde_json::from_str::<ExternalPayload>(with_readiness).is_err());
    }

    #[test]
    fn a_reminder_follows_the_delivery_state_machine() {
        use DeliveryStep::{Cancel, Claim, Delivered, Escalate, Failed, Sent};
        use NotificationStatus as S;
        assert_eq!(S::Scheduled.after(Claim), Ok(S::Sending));
        assert_eq!(S::Sending.after(Sent), Ok(S::Sent));
        assert_eq!(S::Sent.after(Delivered), Ok(S::Delivered));
        assert_eq!(S::Sending.after(Failed), Ok(S::Failed));
        assert_eq!(S::Failed.after(Claim), Ok(S::Sending));
        assert_eq!(S::Failed.after(Escalate), Ok(S::Escalated));
        assert_eq!(S::Scheduled.after(Cancel), Ok(S::Cancelled));
    }

    #[test]
    fn a_reminder_is_never_claimed_twice_or_revived() {
        use NotificationStatus as S;
        assert_eq!(S::Sending.after(DeliveryStep::Claim), Err(DomainError::WrongNotificationState));
        for done in [S::Sent, S::Delivered, S::Escalated, S::Cancelled] {
            assert_eq!(done.after(DeliveryStep::Claim), Err(DomainError::WrongNotificationState));
            assert_eq!(done.after(DeliveryStep::Cancel), Err(DomainError::WrongNotificationState));
        }
    }

    #[test]
    fn retries_follow_the_delivery_rules() {
        assert_eq!(max_attempts(Channel::Email), 3);
        assert_eq!(max_attempts(Channel::Sms), 2);
        assert_eq!(max_attempts(Channel::Push), 1);
    }

    #[test]
    fn alert_codes_serialise_as_the_catalogue_writes_them() {
        assert_eq!(serde_json::to_string(&AlertCode::DeadlineReminder).unwrap(), "\"N-01\"");
        assert_eq!(serde_json::from_str::<AlertCode>("\"N-20\"").unwrap(), AlertCode::ProvenDocumentExpiring);
    }
}
