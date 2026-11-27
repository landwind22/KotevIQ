#![allow(clippy::unwrap_used, clippy::expect_used, reason = "a panic in a test is a failed assertion")]
//! The Tender Record draft (FR-05) and addendum handling (FR-06, UC-11).

use std::collections::BTreeMap;

use kotev_app::ports::{ParsedDocument, ParsedPage};
use kotev_domain::event::{EventBody, RequirementReassigned};
use kotev_domain::ids::{DocId, SectionId};
use kotev_domain::org::Department;
use kotev_domain::tender::{DocKind, PageNo, Requirement, Supersession};
use kotev_sectionalizer::{
    AddendumScope, ClockTime, DeadlineCandidate, SubmissionMethod, TenderRecordDraft, diff_addendum,
    draft_tender_record, extract, scan,
};
use kotev_testkit::World;
use kotev_testkit::fakes::SeqIds;
use kotev_testkit::fixtures::{date, sha, tz};

fn document(text: &str) -> ParsedDocument {
    ParsedDocument {
        sha256: sha(1),
        pages: vec![ParsedPage {
            number: PageNo::MIN,
            text: text.to_owned(),
            heading_path: Vec::new(),
            ocr_used: false,
        }],
    }
}

fn deadlines(text: &str) -> Vec<DeadlineCandidate> {
    draft_tender_record(&document(text)).deadlines
}

#[test]
fn fr_05_a_deadline_is_drafted_with_its_quote_page_and_stated_zone() {
    let draft = draft_tender_record(&document(
        "5.1 The closing date for submission of bids is Tuesday, 10 March 2027 at 12:00 noon WAT.\n\n\
         5.2 Bids shall be submitted electronically through the NipeX portal.",
    ));
    assert_eq!(
        draft.deadlines,
        [DeadlineCandidate {
            page: PageNo::MIN,
            quote: "5.1 The closing date for submission of bids is Tuesday, 10 March 2027 at 12:00 noon WAT."
                .to_owned(),
            date: Some(date("2027-03-10")),
            time: ClockTime::new(12, 0),
            tz: Some(tz("Etc/GMT-1")),
        }]
    );
    let methods: Vec<SubmissionMethod> = draft.methods.iter().map(|m| m.method).collect();
    assert_eq!(methods, [SubmissionMethod::Portal]);
}

#[test]
fn fr_05_no_zone_is_proposed_when_the_text_states_none() {
    let found = deadlines("Bids must be received no later than 25/03/2027 at 4 pm.");
    assert_eq!(found[0].date, Some(date("2027-03-25")));
    assert_eq!(found[0].time, ClockTime::new(16, 0));
    assert_eq!(found[0].tz, None);
}

#[test]
fn fr_05_a_date_that_reads_both_ways_is_left_for_the_authority() {
    let found = deadlines("Deadline: 03/04/2027 16:00hrs (UTC+1)");
    assert_eq!(found[0].date, None);
    assert_eq!(found[0].time, ClockTime::new(16, 0));
    assert_eq!(found[0].tz, Some(tz("Etc/GMT-1")));
}

#[test]
fn fr_05_named_zones_and_iso_dates_are_read() {
    let found = deadlines("The submission deadline is 2027-03-10 15:00 Africa/Lagos.");
    assert_eq!((found[0].date, found[0].time), (Some(date("2027-03-10")), ClockTime::new(15, 0)));
    assert_eq!(found[0].tz, Some(tz("Africa/Lagos")));
    assert_eq!(deadlines("Bids close on March 3, 2027 at 9:30 a.m. Lagos time")[0].tz, Some(tz("Africa/Lagos")));
}

#[test]
fn fr_05_a_date_without_a_deadline_phrase_is_not_a_deadline() {
    let draft = draft_tender_record(&document(
        "A pre-bid meeting holds on 2 March 2027 at 10:00. Prices are 1.5 times the rate.",
    ));
    assert_eq!(draft, TenderRecordDraft::default());
}

#[test]
fn fr_05_hand_delivery_and_email_are_recognised() {
    let draft = draft_tender_record(&document(
        "Bids shall be delivered by hand in sealed envelopes to the tender box. Clarifications shall be submitted by email.",
    ));
    let methods: Vec<SubmissionMethod> = draft.methods.iter().map(|m| m.method).collect();
    assert_eq!(methods, [SubmissionMethod::Physical, SubmissionMethod::Email]);
}

const MAIN: &str = "\
4.2.1 The Contractor shall submit a valid ISO 14001 certificate.

4.2.2 The Contractor shall submit an HSE plan.

4.2.3 The Contractor shall provide evidence of a safety audit in the last year.

4.2.4 The bid price shall be quoted in Naira.";

const ADDENDUM: &str = "\
ADDENDUM NO. 1

Clause 4.2.1 is amended to read: The Contractor shall submit a valid ISO 14001:2015 certificate.

Clause 4.2.3 is deleted in its entirety.

4.5 The Contractor shall provide a dedicated HSE manager on site.

The closing date for submission of bids is extended to 24 March 2027 at 12:00 noon WAT.";

struct Fixture {
    world: World,
    sections: BTreeMap<Department, SectionId>,
    ids: SeqIds,
}

impl Fixture {
    /// An open tender whose main document holds `MAIN`, with clause 4.2.1 moved to Finance by hand.
    fn new() -> Self {
        let mut world = World::new();
        world.create_tender();
        let sections =
            BTreeMap::from([(Department::Hse, world.hse_section), (Department::Finance, world.finance_section)]);
        let mut fixture = Self { world, sections, ids: SeqIds::from(700_000) };
        let doc_id = fixture.world.add_document(DocKind::Main, 10);
        fixture.load(doc_id, MAIN);
        fixture.world.confirm_deadline();
        let first = fixture.clause("4.2.1").req_id;
        let to = fixture.world.finance_section;
        fixture.world.write(
            fixture.world.bid_manager,
            EventBody::RequirementReassigned(RequirementReassigned { req_id: first, to_section_id: to }),
        );
        fixture
    }

    fn load(&mut self, doc_id: DocId, text: &str) {
        let doc = document(text);
        let extraction = extract(doc_id, &doc, &scan(&doc), &self.sections, None, &self.ids).unwrap();
        self.world.write(self.world.bid_manager, EventBody::RequirementsExtracted(extraction.event));
    }

    fn live(&self) -> Vec<Requirement> {
        self.world.state().requirements.into_values().filter(Requirement::is_live).collect()
    }

    fn clause(&self, clause: &str) -> Requirement {
        self.live().into_iter().find(|r| r.clause_ref.as_deref() == Some(clause)).unwrap()
    }

    fn diff(&mut self, text: &str, scope: AddendumScope) -> kotev_sectionalizer::AddendumDiff {
        let doc_id = self.world.add_document(DocKind::Addendum { addendum_no: 1 }, 2);
        let doc = document(text);
        let rerun = extract(doc_id, &doc, &scan(&doc), &self.sections, None, &self.ids).unwrap();
        let confirmed = World::deadline();
        diff_addendum(&self.live(), &rerun, &draft_tender_record(&doc), scope, Some(&confirmed))
    }
}

#[test]
fn fr_06_an_addendum_shows_what_was_added_changed_and_removed() {
    let mut fixture = Fixture::new();
    let (old_first, old_third) = (fixture.clause("4.2.1"), fixture.clause("4.2.3"));
    let diff = fixture.diff(ADDENDUM, AddendumScope::Partial);

    assert_eq!(diff.changed.len(), 1);
    assert_eq!(diff.changed[0].old, old_first.req_id);
    assert_eq!(diff.removed, [old_third.req_id]);
    assert_eq!(diff.added.len(), 1);
    let quotes: Vec<&str> = diff.event.requirements.iter().map(|r| r.quote.as_str()).collect();
    assert_eq!(
        quotes,
        [
            "The Contractor shall submit a valid ISO 14001:2015 certificate.",
            "The Contractor shall provide a dedicated HSE manager on site."
        ]
    );

    fixture.world.write(fixture.world.bid_manager, EventBody::RequirementsExtracted(diff.event.clone()));
    let state = fixture.world.state();
    let new_first = diff.changed[0].new;
    assert_eq!(state.requirements[&old_first.req_id].superseded, Some(Supersession::ReplacedBy(new_first)));
    assert_eq!(state.requirements[&old_third.req_id].superseded, Some(Supersession::Withdrawn));
    assert_eq!(
        state.requirements[&new_first].section_id, fixture.world.finance_section,
        "the Bid Manager's routing stands"
    );
    assert!(fixture.clause("4.2.2").is_live() && fixture.clause("4.2.4").is_live());
}

#[test]
fn uc_11_a_moved_deadline_is_reported_and_an_unchanged_one_is_not() {
    let mut fixture = Fixture::new();
    let diff = fixture.diff(ADDENDUM, AddendumScope::Partial);
    assert_eq!(diff.deadlines.len(), 1);
    assert_eq!(diff.deadlines[0].date, Some(date("2027-03-24")));

    let same = fixture.diff("The closing date remains 10 March 2027 at 4:00 pm.", AddendumScope::Partial);
    assert_eq!(same.deadlines, Vec::new());
}

#[test]
fn fr_06_a_reissue_withdraws_what_it_no_longer_contains_and_a_partial_addendum_does_not() {
    let reissue = MAIN.replace("4.2.4 The bid price shall be quoted in Naira.", "");
    let mut fixture = Fixture::new();
    let gone = fixture.clause("4.2.4").req_id;

    let partial = fixture.diff(&reissue, AddendumScope::Partial);
    assert!(partial.removed.is_empty() && partial.added.is_empty() && partial.changed.is_empty());
    assert!(partial.event.requirements.is_empty(), "unchanged rows are not extracted twice");

    let full = fixture.diff(&reissue, AddendumScope::Reissue);
    assert_eq!(full.removed, [gone]);
    assert_eq!(full.event.requirements, Vec::new());
}
