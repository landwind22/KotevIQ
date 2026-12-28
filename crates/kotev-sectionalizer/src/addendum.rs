//! What an addendum changed (FR-06, UC-11): requirements added, changed and removed, and any
//! deadline it moves.
//!
//! Requirements are matched by quote first, then by clause. An unchanged quote keeps its row
//! wherever the addendum now numbers it, so a reissue that renumbers its clauses changes nothing
//! that did not change. A clause the addendum restates is replaced as a whole: its old sentences
//! pair with the new ones that say most nearly the same, those that share no word pair in order,
//! extra new sentences are added, and old sentences left over are withdrawn. What people decided
//! about a sentence, such as its section or that it is a mandatory gate, goes on with its pair, so
//! a pair must not be a matter of position alone. A clause the addendum deletes is withdrawn.
//!
//! A reissue restates every clause it contains and withdraws whatever it no longer contains. It may
//! also move a clause to another number and reword it, so there a sentence pairs across clauses
//! when at least half of the words that carry meaning are the same. A
//! partial addendum restates only the clauses its instructions name ("Clause 4.2 is amended to
//! read", "Clause 4.3 is deleted"). Any other numbered paragraph is added, because an addendum
//! numbers its own paragraphs and those numbers collide with the tender's. When a live
//! requirement holds the same number, the new row is listed in `to_check` for the Bid Manager.
//! Withdrawing a live mandatory requirement by mistake removes it from the score and the gate, so
//! in doubt the diff adds.
//!
//! Clause numbers are only unique within one document, so the caller passes the live
//! requirements of the document the addendum amends.

use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet};

use jiff::Timestamp;
use jiff::tz::TimeZone;
use kotev_domain::event::{NewRequirement, RequirementsExtracted, Superseded};
use kotev_domain::ids::ReqId;
use kotev_domain::tender::{Requirement, Supersession};
use kotev_domain::time::{Deadline, PlainDate};

use crate::extract::Extraction;
use crate::matching::content_words;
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
    /// Added rows that carry the clause number of a live requirement they did not replace. The
    /// addendum may mean to replace it without saying so; the Bid Manager decides (UC-11).
    pub to_check: Vec<ReqId>,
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
    let mut by_quote: BTreeMap<String, Vec<ReqId>> = BTreeMap::new();
    for old in live.iter().rev() {
        by_quote.entry(canonical(old.quote.as_str())).or_default().push(old.req_id);
    }
    let mut kept: BTreeSet<ReqId> = BTreeSet::new();
    let mut fresh: Vec<&NewRequirement> = Vec::new();
    for new in &rerun.event.requirements {
        match by_quote.get_mut(&canonical(new.quote.as_str())).and_then(Vec::pop) {
            Some(old) => {
                kept.insert(old);
            }
            None => fresh.push(new),
        }
    }

    let named: Vec<&str> =
        rerun.deletions.iter().chain(&rerun.amendments).map(|instruction| instruction.clause_ref.as_str()).collect();
    let restated = |clause: &str| scope == AddendumScope::Reissue || named.iter().any(|n| within(clause, n));
    let live_clauses: BTreeSet<&str> = live.iter().filter_map(|old| old.clause_ref.as_deref()).collect();
    let olds: Vec<&Requirement> = live.iter().copied().filter(|old| !kept.contains(&old.req_id)).collect();
    let mut replaced = pairs(&olds, &fresh, scope, restated);

    let mut event_rows: Vec<NewRequirement> = Vec::new();
    let (mut added, mut changed, mut to_check) = (Vec::new(), Vec::new(), Vec::new());
    let mut restated_clauses: BTreeSet<&str> = BTreeSet::new();
    for new in fresh {
        let clause = new.clause_ref.as_deref().filter(|clause| restated(clause));
        restated_clauses.extend(clause);
        if let Some(old) = replaced.remove(&new.req_id) {
            // A person may have rerouted the old row: the replacement keeps that choice.
            let mut replacement = new.clone();
            replacement.section_id = old.section_id;
            replacement.shared_with.clone_from(&old.shared_with);
            replacement.shared_with.remove(&old.section_id);
            replacement.weight = old.weight;
            changed.push(Change { old: old.req_id, new: new.req_id });
            event_rows.push(replacement);
        } else {
            if clause.is_none() && new.clause_ref.as_deref().is_some_and(|number| live_clauses.contains(number)) {
                to_check.push(new.req_id);
            }
            added.push(new.req_id);
            event_rows.push(new.clone());
        }
    }

    let has_pair: BTreeSet<ReqId> = changed.iter().map(|change| change.old).collect();
    let is_gone = |old: &&&Requirement| {
        let clause = old.clause_ref.as_deref();
        let deleted = || rerun.deletions.iter().any(|d| clause.is_some_and(|c| within(c, &d.clause_ref)));
        scope == AddendumScope::Reissue || clause.is_some_and(|c| restated_clauses.contains(c)) || deleted()
    };
    let left_over = olds.iter().filter(|old| !has_pair.contains(&old.req_id));
    let removed: Vec<ReqId> = left_over.filter(is_gone).map(|old| old.req_id).collect();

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
        to_check,
        deadlines: record.deadlines.iter().filter(|c| differs(c, confirmed)).cloned().collect(),
    }
}

/// Two sentences under different numbers of a reissue say the same when they share this many thousandths of their words.
const SAME_MATTER: usize = 500;

/// The old row that each new one replaces, by the ID of the new one. Those that share most of their words come first.
fn pairs<'a>(
    olds: &[&'a Requirement],
    fresh: &[&NewRequirement],
    scope: AddendumScope,
    restated: impl Fn(&str) -> bool,
) -> BTreeMap<ReqId, &'a Requirement> {
    let words = |quote: &str| content_words(quote).into_iter().collect::<BTreeSet<_>>();
    let old_words: Vec<_> = olds.iter().map(|old| words(old.quote.as_str())).collect();
    let mut candidates = Vec::new();
    for (at_new, new) in fresh.iter().enumerate() {
        let Some(clause) = new.clause_ref.as_deref().filter(|clause| restated(clause)) else { continue };
        let new_words = words(new.quote.as_str());
        for (at_old, old) in olds.iter().enumerate() {
            let moved = old.clause_ref.as_deref() != Some(clause);
            let likeness = old_words.get(at_old).map_or(0, |old_words| likeness(old_words, &new_words));
            if !moved || (scope == AddendumScope::Reissue && likeness >= SAME_MATTER) {
                candidates.push((Reverse(likeness), moved, at_new, at_old));
            }
        }
    }
    candidates.sort_unstable();
    let (mut found, mut taken) = (BTreeMap::new(), BTreeSet::new());
    for (_, _, at_new, at_old) in candidates {
        if let (Some(new), Some(old)) = (fresh.get(at_new), olds.get(at_old))
            && !found.contains_key(&new.req_id)
            && taken.insert(at_old)
        {
            found.insert(new.req_id, *old);
        }
    }
    found
}

/// The words that both hold, in thousandths of the words that either holds.
fn likeness(one: &BTreeSet<String>, other: &BTreeSet<String>) -> usize {
    let shared = one.intersection(other).count();
    let all = one.len() + other.len() - shared;
    (shared * 1_000).checked_div(all).unwrap_or(0)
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
