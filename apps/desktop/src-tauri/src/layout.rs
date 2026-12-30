//! The layout check (FR-93): the format instructions of the tender and of the Reference Library beside the drafts.
//!
//! The app reads only the drafts that are plain text, and it knows no pages, file names or order of the bid that goes
//! out. So it calls a rule broken only where the text that it has settles that. A person checks the others (ADR-0093).

use std::collections::BTreeSet;

use kotev_domain::ids::DocId;
use kotev_domain::ids::WorkpackId;
use kotev_domain::org::Department;
use kotev_domain::state::TenderState;
use kotev_domain::tender::PageNo;
use kotev_sectionalizer::layout::{Asks, DraftWords, LayoutRule, layout_rules, layout_rules_on_pages};
use kotev_sectionalizer::text::canonical;
use serde::Serialize;

use crate::app::App;
use crate::error::{CommandError, ErrorCode};

const NOT_ALLOWED: CommandError = CommandError::new(ErrorCode::NotAllowed);

/// About what one A4 page of a bid holds.
const CHARACTERS_ON_A_PAGE: usize = 3_000;
/// A tender has a few dozen of them. Whoever writes a longer list writes it for a machine.
const MOST_RULES: usize = 200;
const MOST_QUOTE_CHARACTERS: usize = 600;

/// What a rule asks for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "rule", rename_all = "snake_case")]
pub enum LayoutAsk {
    PageLimit {
        /// None when the rule gives no number that the app can read.
        at_most: Option<u32>,
    },
    FileNaming,
    RequiredForm {
        /// None when the rule asks for several forms by number.
        name: Option<String>,
    },
    Order,
}

/// Where a rule stands.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "place", rename_all = "snake_case")]
pub enum FoundIn {
    Tender { document: String, page: PageNo },
    Library { source: String },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LayoutRuleView {
    pub asks: LayoutAsk,
    pub found_in: FoundIn,
    /// The rule in its own words. A long one ends with "…".
    pub quote: String,
    /// The drafts break it. Otherwise a person checks it, because the app cannot tell.
    pub is_broken: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LayoutCheckView {
    /// The broken ones first.
    pub rules: Vec<LayoutRuleView>,
    /// How many rules the drafts break. The list can hold fewer.
    pub broken: usize,
    /// How many more rules there are than the list holds.
    pub left_out: usize,
    /// About how many pages the drafts make that the app can read.
    pub pages: usize,
    /// Sections whose draft is a Word, PDF or other file, or has not reached this PC. The check cannot read them.
    pub unread: Vec<Department>,
    /// This PC holds the text of every page of the tender. A file that another PC read, or a page that nobody could
    /// read, may hold rules that are not in the list.
    pub has_every_file: bool,
    pub jurisdiction: Option<String>,
    /// The library also has rules of these countries. They are not in the list, because the tender does not name them.
    pub other_jurisdictions: BTreeSet<String>,
}

/// What the app can say of the drafts.
struct Drafts {
    words: DraftWords,
    pages: usize,
    /// There is a draft, and the app can read each one.
    are_all_read: bool,
}

impl Drafts {
    fn break_rule(&self, asks: &Asks) -> bool {
        match asks {
            Asks::Pages { at_most: Some(limit) } => usize::try_from(*limit).is_ok_and(|limit| self.pages > limit),
            // A draft that the app cannot read may hold the form.
            Asks::Form(Some(name)) => self.are_all_read && !self.words.name_form(name),
            _ => false,
        }
    }
}

struct Rules<'a> {
    drafts: &'a Drafts,
    /// A form is asked for once, however often the tender names it. Any other rule counts once by its words.
    seen: BTreeSet<(Asks, String)>,
    found: Vec<LayoutRuleView>,
}

impl Rules<'_> {
    /// `replaced` holds the requirements of this document that an addendum changed or took out.
    fn add(&mut self, found: impl IntoIterator<Item = LayoutRule>, found_in: &FoundIn, replaced: &Replaced) {
        for LayoutRule { asks, quote } in found {
            if replaced.hold(&quote) {
                continue;
            }
            let key = match &asks {
                Asks::Form(Some(name)) => (Asks::Form(Some(name.to_lowercase())), String::new()),
                _ => (asks.clone(), quote.to_lowercase()),
            };
            if self.seen.insert(key) {
                let is_broken = self.drafts.break_rule(&asks);
                let asks = match asks {
                    Asks::Pages { at_most } => LayoutAsk::PageLimit { at_most },
                    Asks::FileName => LayoutAsk::FileNaming,
                    Asks::Form(name) => LayoutAsk::RequiredForm { name },
                    Asks::Order => LayoutAsk::Order,
                };
                self.found.push(LayoutRuleView {
                    asks,
                    found_in: found_in.clone(),
                    quote: shortened(&quote),
                    is_broken,
                });
            }
        }
    }
}

/// The rules of a requirement that came without the lines beside it. One of those can say what a page limit leaves out, so
/// a person reads the limit.
fn without_limits(mut rules: Vec<LayoutRule>) -> Vec<LayoutRule> {
    for rule in &mut rules {
        if let Asks::Pages { at_most } = &mut rule.asks {
            *at_most = None;
        }
    }
    rules
}

/// The quotes of one document that count, and those that an addendum replaced or withdrew. The page still has all of them.
#[derive(Default)]
struct Replaced {
    live: Vec<String>,
    gone: Vec<String>,
}

impl Replaced {
    fn of(state: &TenderState, doc_id: DocId) -> Self {
        let mut quotes = Self::default();
        for requirement in state.requirements.values().filter(|requirement| requirement.doc_id == doc_id) {
            let list = if requirement.is_live() { &mut quotes.live } else { &mut quotes.gone };
            list.push(canonical(requirement.quote.as_str()));
        }
        quotes
    }

    /// Whether the rule went with a requirement. The requirement can hold more than this sentence, or a part of it. The one
    /// that shares most with the rule is its own, because the words of one clause can stand in a longer one.
    fn hold(&self, rule: &str) -> bool {
        let shared = |quotes: &[String]| {
            let of_the_rule = quotes.iter().filter(|quote| quote.contains(rule) || rule.contains(quote.as_str()));
            of_the_rule.map(|quote| quote.len().min(rule.len())).max()
        };
        shared(&self.gone) > shared(&self.live)
    }
}

fn shortened(quote: &str) -> String {
    match quote.char_indices().nth(MOST_QUOTE_CHARACTERS) {
        Some((end, _)) => format!("{}…", quote[..end].trim_end()),
        None => quote.to_owned(),
    }
}

impl App {
    /// The format instructions that this PC can find for a tender, and which of them the drafts break.
    pub fn layout_check_view(&self, tender_id: WorkpackId) -> Result<LayoutCheckView, CommandError> {
        if !self.actor()?.runs_the_bid() {
            return Err(NOT_ALLOWED);
        }
        let (_, state) = self.tender(tender_id)?;
        let read = self.draft_texts(tender_id, &state)?;
        let characters: usize = read.texts.iter().map(|text| text.chars().count()).sum();
        let drafts = Drafts {
            words: DraftWords::of(read.texts.iter().map(String::as_str)),
            pages: characters.div_ceil(CHARACTERS_ON_A_PAGE),
            are_all_read: !read.texts.is_empty() && read.unread.is_empty(),
        };
        let mut rules = Rules { drafts: &drafts, seen: BTreeSet::new(), found: Vec::new() };

        let held = self.store.tender_pages(tender_id)?;
        for document in state.documents.values() {
            let place = |page| FoundIn::Tender { document: document.file_name.to_string(), page };
            if let Some(pages) = held.get(&document.doc_id) {
                let replaced = Replaced::of(&state, document.doc_id);
                for (at, rule) in layout_rules_on_pages(pages.iter().map(|(_, text)| text.as_str())) {
                    rules.add([rule], &place(pages[at].0), &replaced);
                }
            } else {
                // Another PC read this file. Its requirements came with the Work Pack, word for word.
                let live = state.requirements.values().filter(|r| r.is_live() && r.doc_id == document.doc_id);
                for requirement in live {
                    let found = without_limits(layout_rules(requirement.quote.as_str()));
                    rules.add(found, &place(requirement.page), &Replaced::default());
                }
            }
        }
        let has_every_file = state
            .documents
            .values()
            .all(|document| held.contains_key(&document.doc_id) && document.readability.pages_unreadable == 0);

        let jurisdiction = state.tender.as_ref().and_then(|tender| tender.jurisdiction.clone());
        let here = jurisdiction.as_deref().map(|place| place.trim().to_lowercase());
        let mut other_jurisdictions = BTreeSet::new();
        for source in self.store.library()?.sources {
            match source.jurisdiction {
                Some(place) if here.as_ref() != Some(&place.to_lowercase()) => {
                    other_jurisdictions.insert(place);
                }
                _ => {
                    let text = self.store.library_text(&source.name)?;
                    rules.add(layout_rules(&text), &FoundIn::Library { source: source.name }, &Replaced::default());
                }
            }
        }

        let mut rules = rules.found;
        rules.sort_by_key(|rule| !rule.is_broken);
        let broken = rules.iter().filter(|rule| rule.is_broken).count();
        let left_out = rules.len().saturating_sub(MOST_RULES);
        rules.truncate(MOST_RULES);
        Ok(LayoutCheckView {
            rules,
            broken,
            left_out,
            pages: drafts.pages,
            unread: read.unread,
            has_every_file,
            jurisdiction,
            other_jurisdictions,
        })
    }
}
