//! What an addendum changed (FR-06, UC-11): requirements added, changed and removed, and any
//! deadline it moves.
//!
//! Requirements are matched by clause reference, then by quote. A clause the addendum restates is
//! replaced as a whole: its old sentences pair with the new ones in order, extra new sentences are
//! added, and old sentences left over are withdrawn. A clause the addendum deletes is withdrawn.
//! A partial addendum leaves every clause it does not mention alone; a reissue withdraws them.
//! Clause numbers are only unique within one document, so the caller passes the live
//! requirements of the document the addendum amends.

use std::collections::{BTreeMap, BTreeSet};

use jiff::Timestamp;
use jiff::tz::TimeZone;
use kotev_domain::event::{NewRequirement, RequirementsExtracted, Superseded};
use kotev_domain::ids::ReqId;
use kotev_domain::tender::{Requirement, Supersession};
use kotev_domain::time::{Deadline, PlainDate};

use crate::extract::Extraction;
use crate::record::{ClockTime, DeadlineCandidate, TenderRecordDraft};
use crate::text::canonical;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AddendumScope {
    /// The addendum lists only what changes.
    Partial,
    /// The addendum reissues the whole document. Anything it no longer contains is withdrawn.
    Reissue,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Change {
    pub old: ReqId,
    pub new: ReqId,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AddendumDiff {
    /// New rows and replacements, with the rows they retire. Unchanged rows are left out.
    pub event: RequirementsExtracted,
    pub added: Vec<ReqId>,
    pub changed: Vec<Change>,
    pub removed: Vec<ReqId>,
    /// Deadline candidates in the addendum that differ from the confirmed deadline, or that
    /// cannot be compared with it. The Authority confirms any change (C-18).
    pub deadlines: Vec<DeadlineCandidate>,
}

/// Compares a re-run over an addendum with the requirements it amends.
pub fn diff_addendum<'a>(
    live: impl IntoIterator<Item = &'a Requirement>,
    rerun: &Extraction,
    record: &TenderRecordDraft,
    scope: AddendumScope,
    confirmed: Option<&Deadline>,
) -> AddendumDiff {
    let live: Vec<&Requirement> = live.into_iter().filter(|r| r.is_live()).collect();
    let mut old_by_clause: BTreeMap<&str, Vec<&Requirement>> = BTreeMap::new();
    for old in &live {
        if let Some(clause) = old.clause_ref.as_deref() {
            old_by_clause.entry(clause).or_default().push(old);
        }
    }
    let mut kept: BTreeSet<ReqId> = BTreeSet::new();
    let mut event_rows: Vec<NewRequirement> = Vec::new();
    let (mut added, mut changed, mut removed) = (Vec::new(), Vec::new(), Vec::new());

    let mut new_by_clause: BTreeMap<&str, Vec<&NewRequirement>> = BTreeMap::new();
    for new in &rerun.event.requirements {
        match new.clause_ref.as_deref() {
            Some(clause) => new_by_clause.entry(clause).or_default().push(new),
            None if live.iter().any(|old| same_quote(old, new)) => {}
            None => {
                added.push(new.req_id);
                event_rows.push(new.clone());
            }
        }
    }

    for (clause, news) in new_by_clause {
        let olds = old_by_clause.get(clause).map(Vec::as_slice).unwrap_or_default();
        let mut olds_left: Vec<&Requirement> = Vec::new();
        for old in olds {
            if news.iter().any(|new| same_quote(old, new)) {
                kept.insert(old.req_id);
            } else {
                olds_left.push(old);
            }
        }
        let mut news_left = news.into_iter().filter(|new| !olds.iter().any(|old| same_quote(old, new)));
        for old in olds_left {
            match news_left.next() {
                Some(new) => {
                    // A person may have rerouted the old row: the replacement keeps that choice.
                    let mut replacement = new.clone();
                    replacement.section_id = old.section_id;
                    replacement.shared_with.clone_from(&old.shared_with);
                    replacement.shared_with.remove(&old.section_id);
                    replacement.weight = old.weight;
                    changed.push(Change { old: old.req_id, new: new.req_id });
                    event_rows.push(replacement);
                }
                None => removed.push(old.req_id),
            }
        }
        for new in news_left {
            added.push(new.req_id);
            event_rows.push(new.clone());
        }
    }

    let touched: BTreeSet<ReqId> = changed.iter().map(|c| c.old).chain(removed.iter().copied()).collect();
    for old in &live {
        if touched.contains(&old.req_id) || kept.contains(&old.req_id) {
            continue;
        }
        let deleted =
            rerun.deletions.iter().any(|d| old.clause_ref.as_deref().is_some_and(|c| within(c, &d.clause_ref)));
        let dropped_by_reissue = scope == AddendumScope::Reissue && !live_in_rerun(old, &rerun.event.requirements);
        if deleted || dropped_by_reissue {
            removed.push(old.req_id);
        }
    }

    let superseded = changed
        .iter()
        .map(|c| Superseded { req_id: c.old, by: Supersession::ReplacedBy(c.new) })
        .chain(removed.iter().map(|req_id| Superseded { req_id: *req_id, by: Supersession::Withdrawn }))
        .collect();
    AddendumDiff {
        event: RequirementsExtracted { doc_id: rerun.event.doc_id, requirements: event_rows, superseded },
        added,
        changed,
        removed,
        deadlines: record.deadlines.iter().filter(|c| differs(c, confirmed)).cloned().collect(),
    }
}

fn same_quote(old: &Requirement, new: &NewRequirement) -> bool {
    canonical(old.quote.as_str()) == canonical(new.quote.as_str())
}

fn live_in_rerun(old: &Requirement, rerun: &[NewRequirement]) -> bool {
    rerun.iter().any(|new| same_quote(old, new))
}

/// Whether `clause` is `parent` or one of its sub-clauses, such as 4.2.1(a) or 4.2.1.3 under 4.2.1.
fn within(clause: &str, parent: &str) -> bool {
    clause.strip_prefix(parent).is_some_and(|rest| rest.is_empty() || rest.starts_with(['(', '.']))
}

fn local_date_time(deadline: &Deadline) -> Option<(PlainDate, ClockTime)> {
    let zone = TimeZone::get(deadline.tz.as_str()).ok()?;
    let zoned = Timestamp::from_millisecond(deadline.at.get()).ok()?.to_zoned_datetime(zone);
    let time = ClockTime::new(u8::try_from(zoned.hour()).ok()?, u8::try_from(zoned.minute()).ok()?)?;
    Some((zoned.date(), time))
}

fn differs(candidate: &DeadlineCandidate, confirmed: Option<&Deadline>) -> bool {
    let (Some(confirmed), Some(date)) = (confirmed, candidate.date) else {
        return true;
    };
    if candidate.tz.as_ref().is_some_and(|tz| *tz != confirmed.tz) {
        return true;
    }
    let Some((confirmed_date, confirmed_time)) = local_date_time(confirmed) else {
        return true;
    };
    date != confirmed_date || candidate.time.is_some_and(|time| time != confirmed_time)
}
