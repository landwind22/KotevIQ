//! Winning History Intelligence (FR-109): what the bids that we won and lost have in common. It never looks at how a
//! draft was written. That is Submission Quality Learning, in `quality.rs` (ADR-0077).
//!
//! It counts, and it says how sure a count is. A bidder closes few tenders a year, so most of what it finds is a
//! question to ask and not a rule.

use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet};

use kotev_domain::learning::LossReason;
use serde::{Deserialize, Serialize};

use crate::wilson_ci_95_bp;

/// Below this many decided bids a share says nothing.
const SHARE_FROM: u32 = 5;
/// The least on each side of a comparison.
const SIDE_FROM: u32 = 3;
/// FR-51: words are compared once this many decided bids have a debrief.
const WORDS_FROM: usize = 10;
const READY_BP: u16 = 9_000;
const MOST_SHOWN: usize = 8;

/// What the app itself saw of a bid. A tender from before the app was in use has none of it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Seen {
    pub score_bp: Option<u16>,
    pub open_gates: u32,
    pub overrides: u32,
    pub addenda: u32,
    pub deadline_changes: u32,
}

/// What is known of any bid, decided or still open.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct BidProfile {
    pub buyer: Option<String>,
    pub country: Option<String>,
    pub value: Option<String>,
    pub seen: Option<Seen>,
}

/// A bid that a buyer decided on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DecidedBid {
    pub won: bool,
    pub profile: BidProfile,
    pub lost_because: Option<LossReason>,
    pub debrief: String,
}

/// Something that some bids have and others do not.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Factor {
    Buyer { name: String },
    Country { name: String },
    Value { name: String },
    ReadyAtRelease,
    OpenGate,
    MetByReason,
    Addenda,
    DeadlineMoved,
}

impl BidProfile {
    /// Whether the bid has it. `None` when nobody knows, and then the bid stands on neither side.
    fn has(&self, factor: &Factor) -> Option<bool> {
        let known = |own: &Option<String>| own.as_deref().map(same_name).filter(|own| !own.is_empty());
        let named = |own: &Option<String>, name: &str| known(own).map(|own| own == same_name(name));
        let seen = |test: fn(Seen) -> bool| self.seen.map(test);
        match factor {
            Factor::Buyer { name } => named(&self.buyer, name),
            Factor::Country { name } => named(&self.country, name),
            Factor::Value { name } => named(&self.value, name),
            Factor::ReadyAtRelease => self.seen.and_then(|seen| seen.score_bp).map(|score| score >= READY_BP),
            Factor::OpenGate => seen(|seen| seen.open_gates > 0),
            Factor::MetByReason => seen(|seen| seen.overrides > 0),
            Factor::Addenda => seen(|seen| seen.addenda > 0),
            Factor::DeadlineMoved => seen(|seen| seen.deadline_changes > 0),
        }
    }
}

/// "Delta Gas  Ltd" and "delta gas ltd" are one buyer.
fn same_name(name: &str) -> String {
    name.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase()
}

/// How many of some bids were won, with the 95% interval that so few bids leave open.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct WinShare {
    pub won: u32,
    pub bids: u32,
    pub rate_bp: u16,
    pub low_bp: u16,
    pub high_bp: u16,
}

impl WinShare {
    fn of<'a>(bids: impl Iterator<Item = &'a DecidedBid>) -> Self {
        let (won, bids) = bids.fold((0_u32, 0_u32), |(won, bids), bid| (won + u32::from(bid.won), bids + 1));
        let rate = u64::from(won) * 10_000 / u64::from(bids.max(1));
        let (low_bp, high_bp) = wilson_ci_95_bp(won, bids);
        Self { won, bids, rate_bp: u16::try_from(rate).unwrap_or(10_000), low_bp, high_bp }
    }
}

/// How the bids with something did against those without it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pattern {
    #[serde(flatten)]
    pub factor: Factor,
    pub with: WinShare,
    pub without: WinShare,
    /// The two intervals do not meet. Without this it is a hint, which more bids may well undo.
    pub clear: bool,
    pub in_this_bid: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct LostBecause {
    pub reason: LossReason,
    pub bids: u32,
}

/// Words that come back in the debriefs of won bids only, and of lost bids only (FR-51).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DebriefWords {
    pub won: Vec<String>,
    pub lost: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WinningHistory {
    pub decided: u32,
    pub won: u32,
    /// `None` while too few bids are decided.
    pub share: Option<WinShare>,
    /// What the open bid has comes first, then what is clear, then the largest difference.
    pub patterns: Vec<Pattern>,
    /// The most frequent first.
    pub lost_because: Vec<LostBecause>,
    /// `None` while too few debriefs are written.
    pub words: Option<DebriefWords>,
}

fn factors(bids: &[DecidedBid]) -> BTreeSet<Factor> {
    let mut names: BTreeMap<(u8, String), Factor> = BTreeMap::new();
    for BidProfile { buyer, country, value, .. } in bids.iter().map(|bid| &bid.profile) {
        let kinds = [
            (0, buyer, (|name| Factor::Buyer { name }) as fn(String) -> Factor),
            (1, country, |name| Factor::Country { name }),
            (2, value, |name| Factor::Value { name }),
        ];
        for (kind, name, factor) in kinds {
            if let Some(name) = name.as_ref().filter(|name| !name.trim().is_empty()) {
                names.entry((kind, same_name(name))).or_insert_with(|| factor(name.trim().to_owned()));
            }
        }
    }
    let of_the_app =
        [Factor::ReadyAtRelease, Factor::OpenGate, Factor::MetByReason, Factor::Addenda, Factor::DeadlineMoved];
    names.into_values().chain(of_the_app).collect()
}

fn pattern(factor: Factor, bids: &[DecidedBid], open: &BidProfile) -> Option<Pattern> {
    let side = |has: bool| WinShare::of(bids.iter().filter(|bid| bid.profile.has(&factor) == Some(has)));
    let (with, without) = (side(true), side(false));
    if with.bids < SIDE_FROM || without.bids < SIDE_FROM || with.rate_bp == without.rate_bp {
        return None;
    }
    let clear = with.low_bp > without.high_bp || without.low_bp > with.high_bp;
    let in_this_bid = open.has(&factor) == Some(true);
    Some(Pattern { factor, with, without, clear, in_this_bid })
}

fn debrief_words(bids: &[DecidedBid]) -> Option<DebriefWords> {
    let written: Vec<_> = bids.iter().filter(|bid| !bid.debrief.trim().is_empty()).collect();
    if written.len() < WORDS_FROM {
        return None;
    }
    let count = |won: bool| {
        let mut counts: BTreeMap<String, usize> = BTreeMap::new();
        for bid in written.iter().filter(|bid| bid.won == won) {
            let words = bid.debrief.split(|c: char| !c.is_alphanumeric()).map(str::to_lowercase);
            for word in words.filter(|word| word.chars().count() >= 5).collect::<BTreeSet<_>>() {
                *counts.entry(word).or_default() += 1;
            }
        }
        counts
    };
    let (won, lost) = (count(true), count(false));
    // A word that stands on both sides, if only once, tells the two apart in nothing.
    let only_in = |own: &BTreeMap<String, usize>, other: &BTreeMap<String, usize>| {
        let mut ranked: Vec<_> = own.iter().filter(|(word, bids)| **bids >= 2 && !other.contains_key(*word)).collect();
        ranked.sort_by_key(|(word, bids)| (Reverse(**bids), (*word).clone()));
        ranked.into_iter().take(MOST_SHOWN).map(|(word, _)| word.clone()).collect()
    };
    Some(DebriefWords { won: only_in(&won, &lost), lost: only_in(&lost, &won) })
}

/// What the decided bids have in common, held against the open one.
pub fn winning_history(bids: &[DecidedBid], open: &BidProfile) -> WinningHistory {
    let all = WinShare::of(bids.iter());
    let enough = all.bids >= SHARE_FROM;
    let mut patterns: Vec<_> = factors(bids).into_iter().filter_map(|factor| pattern(factor, bids, open)).collect();
    patterns.retain(|_| enough);
    patterns.sort_by_key(|p| (!p.in_this_bid, !p.clear, Reverse(p.with.rate_bp.abs_diff(p.without.rate_bp))));
    patterns.truncate(MOST_SHOWN);
    let mut reasons: BTreeMap<LossReason, u32> = BTreeMap::new();
    for reason in bids.iter().filter(|bid| !bid.won).filter_map(|bid| bid.lost_because) {
        *reasons.entry(reason).or_default() += 1;
    }
    let mut lost_because: Vec<_> = reasons.into_iter().map(|(reason, bids)| LostBecause { reason, bids }).collect();
    lost_because.sort_by_key(|lost| (Reverse(lost.bids), lost.reason));
    WinningHistory {
        decided: all.bids,
        won: all.won,
        share: enough.then_some(all),
        patterns,
        lost_because,
        words: debrief_words(bids),
    }
}
