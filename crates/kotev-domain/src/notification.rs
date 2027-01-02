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

/// How long a claim holds before another process may take the reminder over.
///
/// A claim outlives the process that made it when that process crashes, is killed or loses
/// power, so a claim that never lapsed would strand the reminder for good. A claim this old
/// belongs to a process that stopped, as long as every route gives up within a minute or two:
/// the HTTP routes take one timeout for the whole request, and SMTP one per command, so the
/// caller keeps those timeouts to seconds. Five minutes is also the SMS retry interval, so a
/// crash delays a reminder no more than one failed SMS try does. A sender that crashed after
/// its message left, but before it recorded the send, causes one duplicate, which is better
/// than a missed deadline. A live sender slower than the lease causes one too.
pub const CLAIM_LEASE_MS: i64 = 5 * 60_000;

/// The longest a stored retry time may hold a reminder back: the longest retry interval, the
/// fifteen minutes between email tries. A retry dated further ahead was written by a clock that
/// was fast, or has since stepped back, and is due at once.
pub const MAX_RETRY_WAIT_MS: i64 = 15 * 60_000;

/// Where a reminder row stands. Every status that has a way out carries the instant that way
/// opens, so whichever process reads the row next can act on it with nothing held in memory.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NotificationStatus {
    Scheduled,
    /// Claimed by one sender at `claimed_at`, so two processes never send the same reminder.
    /// The claim lapses after [`CLAIM_LEASE_MS`] (see [`NotificationStatus::as_of`]).
    Sending {
        claimed_at: UtcMillis,
    },
    Sent,
    Delivered,
    /// An attempt failed and the next one is due at `retry_at`.
    Failed {
        retry_at: UtcMillis,
    },
    /// Every retry and every route failed, or no retry could run before the deadline. The
    /// Authority Desk shows it.
    Escalated,
    /// Withdrawn, for example because the deadline moved.
    Cancelled,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeliveryStep {
    /// A sender takes the row at `at`.
    Claim {
        at: UtcMillis,
    },
    Sent,
    Delivered,
    /// The attempt failed and the next one is due at `retry_at`.
    Failed {
        retry_at: UtcMillis,
    },
    /// No retry is left on any route, or none can run before the deadline.
    Escalate,
    Cancel,
}

impl NotificationStatus {
    /// The status as it stands at `now`. Read a stored status through this before deciding what
    /// to do with the row; the store's claim, cancel and escalate then compare against the stored
    /// value, so two processes cannot both act on one row.
    ///
    /// - A claim [`CLAIM_LEASE_MS`] or more away from `now` has lapsed: the process that made it
    ///   stopped, or the clock stepped back after it. Whether its message left is unknown, so it
    ///   reads as a failed attempt whose retry is due when the claim lapsed, or now for a claim
    ///   dated ahead, which would otherwise hold for the whole step back.
    /// - A retry dated more than [`MAX_RETRY_WAIT_MS`] ahead is due now, for the same reason.
    #[must_use]
    pub fn as_of(self, now: UtcMillis) -> Self {
        match self {
            Self::Sending { claimed_at } if now.get().abs_diff(claimed_at.get()) >= CLAIM_LEASE_MS.unsigned_abs() => {
                let lapsed = UtcMillis::new(claimed_at.get().saturating_add(CLAIM_LEASE_MS)).unwrap_or(now);
                Self::Failed { retry_at: lapsed.min(now) }
            }
            Self::Failed { retry_at } if retry_at.get().saturating_sub(now.get()) > MAX_RETRY_WAIT_MS => {
                Self::Failed { retry_at: now }
            }
            status => status,
        }
    }

    /// The status after `step`, or an error when the step is not allowed from here.
    pub fn after(self, step: DeliveryStep) -> Result<Self, DomainError> {
        match (self, step) {
            (Self::Scheduled | Self::Failed { .. }, DeliveryStep::Claim { at }) => Ok(Self::Sending { claimed_at: at }),
            (Self::Sending { .. }, DeliveryStep::Sent) => Ok(Self::Sent),
            (Self::Sent, DeliveryStep::Delivered) => Ok(Self::Delivered),
            (Self::Sending { .. }, DeliveryStep::Failed { retry_at }) => Ok(Self::Failed { retry_at }),
            // From `Failed` when the route order changed and the pending retry has no route left.
            (Self::Sending { .. } | Self::Failed { .. }, DeliveryStep::Escalate) => Ok(Self::Escalated),
            (Self::Scheduled | Self::Failed { .. }, DeliveryStep::Cancel) => Ok(Self::Cancelled),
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
    fn c_12_external_payload_requires_confirmed_deadline() {
        use crate::ids::{Uuid7, WorkpackId};
        use crate::tender::{ConfirmedDeadline, NonEmptyText, TenderStatus};

        let deadline =
            Deadline { at: UtcMillis::new(1_800_864_000_000).unwrap(), tz: crate::time::TzName::parse("UTC").unwrap() };
        let now = UtcMillis::new(1_800_000_000_000).unwrap();
        let mut tender = Tender {
            tender_id: WorkpackId::from_bytes([1; 32]),
            org_id: Uuid7::from_parts(1, &[1; 10]).into(),
            title: NonEmptyText::new("Pipeline EPC").unwrap(),
            buyer: None,
            reference_no: None,
            jurisdiction: None,
            status: TenderStatus::Draft,
            critical: false,
            confirmed: None,
            outcome: None,
            lost_because: None,
            submitted_at: None,
            closed_at: None,
            retention_until: None,
            shredded_at: None,
            key_epoch: 1,
            created_at: now,
        };
        assert_eq!(ExternalPayload::for_tender(&tender, now), None);

        tender.confirmed = Some(ConfirmedDeadline {
            deadline: deadline.clone(),
            submission_method: NonEmptyText::new("Portal").unwrap(),
            confirmed_by: Uuid7::from_parts(2, &[2; 10]).into(),
            confirmed_at: now,
        });
        assert_eq!(
            ExternalPayload::for_tender(&tender, now),
            Some(ExternalPayload { tender_title: "Pipeline EPC".into(), days_remaining: 10, deadline })
        );
    }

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

    fn at(millis: i64) -> UtcMillis {
        UtcMillis::new(1_800_000_000_000 + millis).unwrap()
    }

    #[test]
    fn a_reminder_follows_the_delivery_state_machine() {
        use DeliveryStep::{Cancel, Claim, Delivered, Escalate, Failed, Sent};
        use NotificationStatus as S;
        let sending = S::Sending { claimed_at: at(0) };
        let failed = S::Failed { retry_at: at(900_000) };
        assert_eq!(S::Scheduled.after(Claim { at: at(0) }), Ok(sending));
        assert_eq!(sending.after(Sent), Ok(S::Sent));
        assert_eq!(S::Sent.after(Delivered), Ok(S::Delivered));
        assert_eq!(sending.after(Failed { retry_at: at(900_000) }), Ok(failed));
        assert_eq!(failed.after(Claim { at: at(900_000) }), Ok(S::Sending { claimed_at: at(900_000) }));
        assert_eq!(sending.after(Escalate), Ok(S::Escalated));
        assert_eq!(failed.after(Escalate), Ok(S::Escalated));
        assert_eq!(S::Scheduled.after(Cancel), Ok(S::Cancelled));
        assert_eq!(failed.after(Cancel), Ok(S::Cancelled));
    }

    #[test]
    fn a_reminder_is_never_claimed_twice_or_revived() {
        use NotificationStatus as S;
        let claim = DeliveryStep::Claim { at: at(1) };
        let sending = S::Sending { claimed_at: at(0) };
        assert_eq!(sending.after(claim), Err(DomainError::WrongNotificationState));
        assert_eq!(sending.as_of(at(CLAIM_LEASE_MS - 1)).after(claim), Err(DomainError::WrongNotificationState));
        for done in [S::Sent, S::Delivered, S::Escalated, S::Cancelled] {
            assert_eq!(done.after(claim), Err(DomainError::WrongNotificationState));
            assert_eq!(done.after(DeliveryStep::Cancel), Err(DomainError::WrongNotificationState));
            assert_eq!(done.as_of(at(i64::from(u32::MAX))), done, "only a claim lapses");
        }
    }

    #[test]
    fn e_10_a_claim_lapses_after_the_lease_so_a_crashed_sender_cannot_strand_a_reminder() {
        use NotificationStatus as S;
        let sending = S::Sending { claimed_at: at(0) };
        assert_eq!(CLAIM_LEASE_MS, 300_000);
        assert_eq!(sending.as_of(at(CLAIM_LEASE_MS - 1)), sending, "a live sender keeps its claim");
        let lapsed = S::Failed { retry_at: at(CLAIM_LEASE_MS) };
        assert_eq!(sending.as_of(at(CLAIM_LEASE_MS)), lapsed, "a retry due when the claim lapsed");
        assert_eq!(sending.as_of(at(3 * CLAIM_LEASE_MS)), lapsed, "still due from when it lapsed");
        assert_eq!(
            lapsed.after(DeliveryStep::Claim { at: at(CLAIM_LEASE_MS) }),
            Ok(S::Sending { claimed_at: at(CLAIM_LEASE_MS) })
        );
        assert_eq!(lapsed.after(DeliveryStep::Cancel), Ok(S::Cancelled));
        assert_eq!(lapsed.after(DeliveryStep::Escalate), Ok(S::Escalated));
        assert_eq!(S::Failed { retry_at: at(5) }.as_of(at(i64::from(u32::MAX))), S::Failed { retry_at: at(5) });
    }

    #[test]
    fn e_10_a_retry_time_holds_a_reminder_no_longer_than_the_longest_retry_interval() {
        // A fast clock stored this retry time. Once the clock is right, the retry is due at once.
        use NotificationStatus as S;
        assert_eq!(MAX_RETRY_WAIT_MS, 15 * 60_000);
        let now = at(0);
        let on_time = S::Failed { retry_at: at(MAX_RETRY_WAIT_MS) };
        assert_eq!(on_time.as_of(now), on_time, "an email retry fifteen minutes out keeps its time");
        let too_far = S::Failed { retry_at: at(MAX_RETRY_WAIT_MS + 1) };
        assert_eq!(too_far.as_of(now), S::Failed { retry_at: now });
        assert_eq!(S::Failed { retry_at: at(12 * 3_600_000) }.as_of(now), S::Failed { retry_at: now });
    }

    #[test]
    fn e_10_a_claim_dated_ahead_of_a_clock_that_moved_back_does_not_hold_the_reminder() {
        // Claimed, then the PC clock stepped back a day. Holding the claim until the clock caught
        // up would hold a D-1 reminder for a day.
        use NotificationStatus as S;
        let sending = S::Sending { claimed_at: at(86_400_000) };
        assert_eq!(sending.as_of(at(86_400_000 - CLAIM_LEASE_MS + 1)), sending, "a small step back keeps the claim");
        let stepped_back = at(86_400_000 - CLAIM_LEASE_MS);
        assert_eq!(sending.as_of(stepped_back), S::Failed { retry_at: stepped_back });
        assert_eq!(sending.as_of(at(0)), S::Failed { retry_at: at(0) });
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
