//! Planning: which notifications a tender should have, and how to move the stored rows there.
//!
//! [`plan`] is a pure function of the tender state, so planning twice yields the same slots.
//! [`replan`] compares those slots with the stored rows and returns the difference. Run it
//! again on its own output and it returns nothing, which makes handler E-02 safe to repeat
//! after a crash.

use std::collections::{BTreeMap, BTreeSet};

use kotev_domain::ids::{KeyId, MilestoneId, NotificationId, TenderId};
use kotev_domain::notification::{AlertCode, NotificationStatus};
use kotev_domain::state::TenderState;
use kotev_domain::tender::{Channel, TenderStatus};
use kotev_domain::time::{Deadline, TzName, UtcMillis};
use serde::{Deserialize, Serialize};

use crate::quiet::sms_time;
use crate::{days_before, local_hour};

/// N-01 fires this many calendar days before the deadline (FR-31).
pub const DEADLINE_OFFSET_DAYS: [i64; 4] = [14, 7, 3, 1];
/// N-01 also fires at this hour on submission day, in the Authority's zone (FR-31).
pub const SUBMISSION_MORNING_HOUR: i8 = 7;
/// SMS joins N-01 for the last three calendar days (FR-32), from the D-3 reminder on.
pub const SMS_WINDOW_DAYS: i64 = 3;
/// N-03 fires this many calendar days before a milestone, and again at its due time.
pub const MILESTONE_OFFSET_DAYS: i64 = 1;

/// A key holder who receives reminders, and the zone their quiet hours follow.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Recipient {
    pub key_id: KeyId,
    pub tz: TzName,
}

/// Who receives deadline reminders: the Authority, and the Bid Manager when opted in (N-01).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Audience {
    pub authority: Recipient,
    pub bid_manager: Option<Recipient>,
}

impl Audience {
    fn deadline_recipients(&self) -> impl Iterator<Item = &Recipient> {
        std::iter::once(&self.authority).chain(self.bid_manager.as_ref())
    }

    /// The recipient with this key, if the audience still includes them.
    pub fn get(&self, key_id: KeyId) -> Option<&Recipient> {
        self.deadline_recipients().find(|r| r.key_id == key_id)
    }
}

/// What a reminder is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Reminder {
    /// N-01, the submission deadline.
    Deadline,
    /// N-03, an internal milestone the Authority set.
    Milestone(MilestoneId),
}

impl Reminder {
    pub const fn code(self) -> AlertCode {
        match self {
            Self::Deadline => AlertCode::DeadlineReminder,
            Self::Milestone(_) => AlertCode::InternalMilestone,
        }
    }
}

/// One planned notification: the time slot it fills. Two slots are the same alert exactly when
/// every field is equal. Fields are ordered so slots sort by time first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct Slot {
    pub scheduled_at: UtcMillis,
    pub tender_id: TenderId,
    pub reminder: Reminder,
    pub channel: Channel,
    pub recipient: KeyId,
}

/// A stored notification row, as the store hands it back.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct NotificationRow {
    pub notification_id: NotificationId,
    pub slot: Slot,
    /// Tells apart rows for the same slot. See [`NewRow::generation`].
    pub generation: u32,
    pub status: NotificationStatus,
}

impl NotificationRow {
    pub fn dedupe_key(&self) -> String {
        dedupe_key(&self.slot, self.generation)
    }

    /// Not yet in flight and not finished: the rows a replan may still cancel.
    pub const fn is_pending(&self) -> bool {
        matches!(self.status, NotificationStatus::Scheduled | NotificationStatus::Failed { .. })
    }
}

/// A row to insert. The store gives it a `notification_id` and the status `scheduled`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct NewRow {
    pub slot: Slot,
    /// Zero for a slot planned for the first time. A slot planned again after its row was
    /// cancelled, because a deadline moved away and back, gets one more than the highest
    /// generation among those cancelled rows. Cancelled rows keep their `dedupe_key`, so the
    /// new row needs a fresh one.
    pub generation: u32,
}

impl NewRow {
    pub fn dedupe_key(&self) -> String {
        dedupe_key(&self.slot, self.generation)
    }
}

/// What a replan changes. Applying both lists in one transaction moves the store to the plan.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Replan {
    /// Rows to switch to `cancelled`, together with their staged copies outside the app.
    pub cancel: Vec<NotificationId>,
    pub create: Vec<NewRow>,
}

impl Replan {
    pub fn is_empty(&self) -> bool {
        self.cancel.is_empty() && self.create.is_empty()
    }
}

/// The stable key of one row, made of the tender, alert, subject, channel, recipient, time slot
/// and generation. The store holds it under a unique index. Its format must not change, because
/// a store that already holds rows would then plan every one of them a second time.
pub fn dedupe_key(slot: &Slot, generation: u32) -> String {
    let (code, subject) = match slot.reminder {
        Reminder::Deadline => ("N-01", "deadline".to_owned()),
        Reminder::Milestone(milestone_id) => ("N-03", milestone_id.to_string()),
    };
    let channel = match slot.channel {
        Channel::InApp => "in_app",
        Channel::Os => "os",
        Channel::Ics => "ics",
        Channel::Email => "email",
        Channel::Push => "push",
        Channel::Sms => "sms",
    };
    format!("{}/{code}/{subject}/{channel}/{}/{}/{generation}", slot.tender_id, slot.recipient, slot.scheduled_at.get())
}

/// The N-01 instants for a deadline: 14, 7, 3 and 1 calendar days before it in the tender's
/// zone, and 07:00 on submission day in the Authority's zone, earliest first.
///
/// The morning reminder is left out when 07:00 is not before the deadline. The `.ics` alarms use
/// the same instants, so the calendar and the scheduler never disagree.
pub fn deadline_reminder_times(deadline: &Deadline, authority_tz: &TzName) -> Vec<UtcMillis> {
    let mut times: Vec<UtcMillis> =
        DEADLINE_OFFSET_DAYS.iter().filter_map(|days| days_before(deadline.at, &deadline.tz, *days)).collect();
    if let Some(morning) = local_hour(deadline.at, authority_tz, SUBMISSION_MORNING_HOUR, false)
        && morning < deadline.at
    {
        times.push(morning);
    }
    times.sort_unstable();
    times.dedup();
    times
}

/// The N-03 instants for a milestone: one calendar day before it in the tender's zone, and at
/// its due time. Instants at or after the deadline are left out, which matters once a deadline
/// moves earlier than a milestone. The `.ics` alarms use the same instants.
pub fn milestone_reminder_times(due_at: UtcMillis, deadline: &Deadline) -> Vec<UtcMillis> {
    days_before(due_at, &deadline.tz, MILESTONE_OFFSET_DAYS)
        .into_iter()
        .chain([due_at])
        .filter(|at| *at < deadline.at)
        .collect()
}

/// The deadline reminders go to, or `None` when the tender gets no reminders now.
///
/// Reminders start only once the Authority has confirmed the deadline (UC-02), and stop once
/// the tender is submitted.
pub fn active_deadline(state: &TenderState) -> Option<&Deadline> {
    let tender = state.tender.as_ref()?;
    let live = matches!(tender.status, TenderStatus::Open | TenderStatus::WithAuthority | TenderStatus::Approved);
    if live { tender.confirmed.as_ref().map(|c| &c.deadline) } else { None }
}

/// Every notification the tender should have: N-01 for the deadline and N-03 for each
/// milestone. Slots in the past are included, so a reminder the PC slept through is still
/// planned and goes out late. [`replan`] decides which of them to create.
///
/// SMS joins only when the organisation has switched it on, and then from the D-3 reminder,
/// or for every reminder of a critical tender (FR-32, FR-90). An SMS slot in quiet hours moves
/// to 07:00 in the recipient's zone ([`sms_time`]).
pub fn plan(state: &TenderState, audience: &Audience, sms_enabled: bool) -> BTreeSet<Slot> {
    let mut slots = BTreeSet::new();
    let (Some(tender), Some(deadline)) = (state.tender.as_ref(), active_deadline(state)) else {
        return slots;
    };
    let tender_id = tender.tender_id;
    // Counted on the calendar, so a daylight-saving change cannot move D-3 out of the window.
    let sms_from = days_before(deadline.at, &deadline.tz, SMS_WINDOW_DAYS);

    for at in deadline_reminder_times(deadline, &audience.authority.tz) {
        let sms = sms_enabled && (tender.critical || sms_from.is_some_and(|from| at >= from));
        for recipient in audience.deadline_recipients() {
            let slot = |channel, scheduled_at| Slot {
                scheduled_at,
                tender_id,
                reminder: Reminder::Deadline,
                channel,
                recipient: recipient.key_id,
            };
            slots.insert(slot(Channel::Email, at));
            slots.insert(slot(Channel::Push, at));
            if sms {
                slots.insert(slot(Channel::Sms, sms_time(at, &recipient.tz, deadline)));
            }
        }
    }

    // shortcut: N-03 goes to the Authority only, because a milestone does not name the sections
    // it affects; add their owners once `Milestone` carries them.
    let authority = &audience.authority;
    for milestone in state.milestones.values() {
        for at in milestone_reminder_times(milestone.due_at, deadline) {
            for channel in &milestone.channels {
                let scheduled_at = match channel {
                    // The calendar entry carries its own alarms; it is not a row to send.
                    Channel::Ics => continue,
                    Channel::Sms if !sms_enabled => continue,
                    Channel::Sms => sms_time(at, &authority.tz, deadline),
                    Channel::InApp | Channel::Os | Channel::Email | Channel::Push => at,
                };
                slots.insert(Slot {
                    scheduled_at,
                    tender_id,
                    reminder: Reminder::Milestone(milestone.milestone_id),
                    channel: *channel,
                    recipient: authority.key_id,
                });
            }
        }
    }
    slots
}

/// The change that moves the stored rows of one tender to `planned` (handler E-02).
///
/// - A pending row (scheduled, or failed and awaiting a retry) whose slot is no longer
///   planned is cancelled. A moved deadline changes the slot times, so it cancels the pending
///   rows of the old deadline, including one the PC slept through. A slot the new deadline
///   shares with the old one (a move of exactly one week puts the new D-14 on the old D-7) is
///   the same alert at the same time, so its row stays.
/// - A row that is sending, sent, delivered, escalated or cancelled is never touched.
/// - A planned slot gets a new row if no live row fills it and its time is after `now`. A
///   reminder whose time passed before it was planned is not created, so switching SMS on
///   after D-7 does not send the D-14 and D-7 texts as stale noise.
/// - Except when that would leave a reminder, channel and recipient with nothing at all: when
///   every planned slot for them has passed and none has a live row, the newest slot gets a
///   row, which [`due`](crate::due::due) sends at once and marked late. A deadline confirmed,
///   or moved to today, inside its last reminder window is when the Authority most needs it.
///
/// `existing` must hold every row of the tender, cancelled ones included, so a slot that was
/// cancelled and planned again gets a fresh [`NewRow::generation`].
pub fn replan(existing: &[NotificationRow], planned: &BTreeSet<Slot>, now: UtcMillis) -> Replan {
    let cancel = existing
        .iter()
        .filter(|row| row.is_pending() && !planned.contains(&row.slot))
        .map(|row| row.notification_id)
        .collect();
    let group = |slot: &Slot| (slot.reminder, slot.channel, slot.recipient);
    // Slots sort by time first, so the last one inserted for a group is its newest.
    let newest: BTreeMap<_, Slot> = planned.iter().map(|slot| (group(slot), *slot)).collect();
    let reminded: BTreeSet<_> = existing
        .iter()
        .filter(|row| row.status != NotificationStatus::Cancelled && planned.contains(&row.slot))
        .map(|row| group(&row.slot))
        .collect();
    let catch_up: BTreeSet<Slot> = newest
        .into_iter()
        .filter(|(key, slot)| slot.scheduled_at <= now && !reminded.contains(key))
        .map(|(_, slot)| slot)
        .collect();
    let create = planned
        .iter()
        .filter(|slot| slot.scheduled_at > now || catch_up.contains(slot))
        .filter_map(|slot| {
            let same_slot: Vec<&NotificationRow> = existing.iter().filter(|row| row.slot == *slot).collect();
            if same_slot.iter().any(|row| row.status != NotificationStatus::Cancelled) {
                return None;
            }
            let generation = same_slot.iter().map(|row| row.generation.saturating_add(1)).max().unwrap_or(0);
            Some(NewRow { slot: *slot, generation })
        })
        .collect();
    Replan { cancel, create }
}
