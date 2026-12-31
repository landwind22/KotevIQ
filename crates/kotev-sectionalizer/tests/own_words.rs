#![allow(clippy::unwrap_used, clippy::expect_used, reason = "a panic in a test is a failed assertion")]
//! A second check on questions asked in the asker's own words (FR-97, UC-14).
//!
//! The clauses, the questions and the decoys were written for this file before the matcher they
//! check, and none of them comes from `eval/golden/`. Two tenders from other sectors stand in: a
//! substation and a hospital building. Every clause here is "met" on unexpired evidence, so a
//! question matched to the wrong clause always shows up as a wrong "met".
//!
//! `missed` names the questions the engine answers wrongly today. A new miss fails the test, and
//! so does a fixed one until its entry is removed.

use std::collections::{BTreeMap, BTreeSet};

use kotev_domain::state::TenderState;
use kotev_domain::tender::{Confidence, NonEmptyText, PageNo, Requirement, RequirementKind, RequirementStatus, Weight};
use kotev_sectionalizer::{Answer, AnswerStatus, Question, answer};
use kotev_testkit::fixtures::{date, evidence, id, ts};

struct Tender {
    name: &'static str,
    /// Clause number and quote.
    clauses: &'static [(&'static str, &'static str)],
    /// The clause that answers, and the question.
    questions: &'static [(&'static str, &'static str)],
    /// Questions about something the tender never asks for.
    decoys: &'static [&'static str],
    /// Clauses whose question is answered wrongly today.
    missed: &'static [&'static str],
}

const SUBSTATION: Tender = Tender {
    name: "substation",
    clauses: &[
        (
            "2.1",
            "Bids shall be submitted in one original and three copies in sealed envelopes marked with the tender number.",
        ),
        ("2.3", "The Bidder shall furnish a bid security of USD 250,000 in the form of an irrevocable bank guarantee."),
        ("2.4", "Bids shall remain valid for 150 days after the bid submission deadline."),
        (
            "2.6",
            "Requests for clarification shall be received by the Employer no later than 21 days before the deadline for submission of bids.",
        ),
        ("3.1", "The Bidder shall provide a certificate of incorporation and its current trading licence."),
        ("3.2", "The Bidder shall submit a valid tax clearance certificate issued by the revenue authority."),
        (
            "3.3",
            "The Bidder shall have a minimum average annual construction turnover of USD 40 million over the last five years.",
        ),
        (
            "3.4",
            "The Bidder shall demonstrate access to liquid assets or lines of credit of not less than USD 6 million.",
        ),
        (
            "3.5",
            "The Bidder shall have completed at least three substations of 132 kV or above within the last eight years.",
        ),
        ("3.6", "The Bidder shall disclose all litigation and arbitration proceedings of the last five years."),
        (
            "3.7",
            "Joint venture partners shall be jointly and severally liable and shall submit a joint venture agreement.",
        ),
        (
            "4.1",
            "Power transformers shall be type tested in accordance with IEC 60076 and the type test reports shall be submitted with the bid.",
        ),
        ("4.2", "The Contractor shall guarantee the no-load and load losses stated in the Technical Data Sheets."),
        ("4.3", "Protection relays shall communicate using IEC 61850."),
        (
            "4.4",
            "The Contractor shall carry out a soil investigation and submit the geotechnical report before foundation design.",
        ),
        ("4.5", "The Contractor shall train twelve of the Employer's operators before commissioning."),
        ("4.6", "The Contractor shall supply spare parts for two years of operation."),
        (
            "5.1",
            "The successful bidder shall provide a performance bond equal to 10% of the contract price within 28 days of award.",
        ),
        (
            "5.2",
            "Liquidated damages of 0.1% of the contract price per day of delay shall apply, up to a maximum of 10%.",
        ),
        ("5.3", "The defects liability period shall be 24 months from the date of taking over."),
        (
            "5.4",
            "Subcontracting shall not exceed 30% of the contract price and each subcontractor shall be named in Schedule 7.",
        ),
        ("5.5", "The whole of the Works shall be completed within 540 days of the commencement date."),
        ("6.1", "The Contractor shall appoint a full-time safety officer for the site."),
        ("6.2", "The Contractor shall provide personal protective equipment to all persons on site."),
        ("6.3", "The Contractor shall dispose of waste transformer oil through a licensed handler."),
        ("6.4", "Live working is prohibited; all outages shall be requested 14 days in advance."),
    ],
    questions: &[
        ("2.1", "How many hard copies do we print, and do they go in sealed packs?"),
        ("2.3", "What amount do we have to lodge as bid security, and can it be a bank guarantee?"),
        ("2.4", "For how many days must our offer stay open?"),
        ("2.6", "What is the cut-off for sending questions to the client?"),
        ("3.1", "Do they want our company registration papers?"),
        ("3.2", "Do we need proof that our taxes are paid up?"),
        ("3.3", "Is there a minimum yearly revenue to qualify?"),
        ("3.4", "How much cash or credit facility do we have to show?"),
        ("3.5", "How many similar substation jobs must we have finished?"),
        ("3.6", "Do we have to tell them about past court cases or disputes?"),
        ("3.7", "If we bid as a consortium, is each partner responsible for the whole contract?"),
        ("4.1", "Are test reports for the transformers needed with the offer?"),
        ("4.2", "Do we have to commit to transformer loss figures?"),
        ("4.3", "Which protocol must the relays use?"),
        ("4.4", "Who does the ground investigation, us or the client?"),
        ("4.5", "Do we have to teach the client's staff to run the substation?"),
        ("4.6", "How many years of spares do we include?"),
        ("5.1", "What size performance guarantee do we give if we win?"),
        ("5.2", "What are the penalties if we finish late?"),
        ("5.3", "How long is the warranty period after handover?"),
        ("5.4", "How much of the job can we sublet?"),
        ("5.5", "How long do we have to finish the whole job?"),
        ("6.1", "Must we have a dedicated HSE person on site?"),
        ("6.2", "Who supplies hard hats, gloves and other safety gear?"),
        ("6.3", "What do we do with the old transformer oil?"),
        ("6.4", "How much notice do we give before switching anything off?"),
    ],
    decoys: &[
        "Do we have to provide a parent company guarantee?",
        "Is ISO 9001 certification needed?",
        "Do we need a mobile crane with a certified operator?",
        "Is there an advance payment, and do we have to secure it?",
        "Do we have to employ a local agent?",
        "Does the offer have to be notarised?",
        "Is a retention of 5% held until the end?",
        "Do we have to provide a cyber security plan?",
        "Is an environmental impact assessment ours to prepare?",
        "Do we need professional indemnity insurance?",
        "Must the project manager be a chartered engineer?",
        "Do we have to provide accommodation for the client's engineers?",
        "Are switchgear factory acceptance tests witnessed by the client?",
    ],
    missed: &["4.2", "4.3", "4.5", "6.1"],
};

const HOSPITAL: Tender = Tender {
    name: "hospital",
    clauses: &[
        (
            "1.2",
            "Tenders shall be uploaded to the procurement portal as searchable PDF files of no more than 50 MB each.",
        ),
        ("1.3", "The Tender shall be signed by a person holding a written power of attorney from the Tenderer."),
        ("1.4", "Late tenders shall not be considered."),
        ("1.5", "Tenderers shall attend the mandatory pre-tender meeting at the site on 4 May 2027."),
        ("1.6", "Tenderers shall submit a declaration of conflicts of interest."),
        (
            "2.1",
            "The Tenderer shall hold a Class A building contractor's licence issued by the construction authority.",
        ),
        ("2.2", "The Tenderer shall hold ISO 9001 certification for building construction."),
        (
            "2.3",
            "The site engineer shall hold a degree in civil engineering and have seven years of experience on buildings above four storeys.",
        ),
        ("2.4", "Tenderers shall submit CVs of key staff signed by the individuals."),
        ("2.5", "The Tenderer shall provide three reference letters from previous clients."),
        (
            "3.1",
            "Concrete for structural elements shall have a characteristic strength of not less than 35 MPa at 28 days.",
        ),
        ("3.2", "Medical gas pipework shall be installed by a contractor certified to ISO 7396-1."),
        (
            "3.3",
            "The Contractor shall provide a standby generator sized to carry the full essential load within 15 seconds of mains failure.",
        ),
        ("3.4", "The Contractor shall submit shop drawings for approval at least 30 days before fabrication."),
        ("3.5", "As-built drawings and operation and maintenance manuals shall be delivered before final payment."),
        ("3.6", "The building shall be accessible to wheelchair users on every floor."),
        (
            "4.1",
            "Tenderers shall complete the Bill of Quantities in full; rates shall be fixed and not subject to price adjustment.",
        ),
        ("4.2", "Prices shall be quoted in Kenya Shillings inclusive of all duties and VAT."),
        (
            "4.3",
            "The Employer shall retain 5% of each interim payment and shall release half of it on practical completion.",
        ),
        (
            "4.4",
            "An advance payment of up to 15% of the contract sum shall be made against an unconditional bank guarantee of the same amount.",
        ),
        (
            "4.5",
            "The Contractor shall take out professional indemnity insurance of USD 2 million and workmen's compensation cover for all employees.",
        ),
        ("5.1", "The Contractor shall submit a method statement and risk assessment for each high-risk activity."),
        ("5.2", "The Contractor shall keep noise below 55 dB(A) at the ward boundary between 20:00 and 07:00."),
        ("5.3", "At least 25% of unskilled labour shall be recruited from the host county."),
        ("5.4", "The Contractor shall keep the existing hospital entrance open to ambulances at all times."),
        ("5.5", "Workers under 18 years of age shall not be employed on the Site."),
        ("5.6", "The Contractor shall submit a weekly progress report with photographs."),
    ],
    questions: &[
        ("1.2", "What file format and size limit apply when we submit online?"),
        ("1.3", "Does whoever signs the bid need formal authority?"),
        ("1.4", "What happens if our bid arrives after the deadline?"),
        ("1.5", "Do we have to go to the site meeting before bidding?"),
        ("1.6", "Do we have to say if any of our people have links to the client?"),
        ("2.1", "What contractor registration grade do we need?"),
        ("2.2", "Is a certified quality management system compulsory?"),
        ("2.3", "What qualifications does our site engineer need?"),
        ("2.4", "Should the résumés of our main people be signed?"),
        ("2.5", "How many client references do they want?"),
        ("3.1", "How strong does the concrete have to be?"),
        ("3.2", "Can any plumber fit the oxygen lines?"),
        ("3.3", "What back-up power do we have to provide if the grid goes down?"),
        ("3.4", "How early must we send fabrication drawings for sign-off?"),
        ("3.5", "What paperwork do we hand over at the end of the job?"),
        ("3.6", "Does the design have to cater for disabled people?"),
        ("4.1", "Can we raise our unit rates if material costs go up?"),
        ("4.2", "Which currency do we price in, and is tax included?"),
        ("4.3", "How much of each payment is held back?"),
        ("4.4", "Can we get money up front, and what security do they want for it?"),
        ("4.5", "How much design liability cover do we need?"),
        ("5.1", "Do we need risk assessments for dangerous work?"),
        ("5.2", "How quiet do we have to be at night?"),
        ("5.3", "How many local labourers must we hire?"),
        ("5.4", "Can we close the ambulance entrance during the works?"),
        ("5.5", "What is the minimum age for people working on site?"),
        ("5.6", "How often do we report progress?"),
    ],
    decoys: &[
        "Do we need ISO 14001 certification?",
        "Must we provide a performance bond?",
        "Is a bid bond required?",
        "Do we need a BIM execution plan?",
        "Do we have to provide a tower crane?",
        "Is helicopter access needed on the roof?",
        "Do we need public liability insurance?",
        "Must our welders be coded?",
        "Do we need to supply hospital beds and furniture?",
        "What is the daily penalty for delay?",
        "Do we have to submit audited accounts?",
        "Is a security guard service required at night?",
        "Does the lift have to be a particular brand?",
    ],
    missed: &["1.3", "1.6", "2.4", "3.2", "3.5", "3.6", "4.1", "5.3"],
};

const TENDERS: &[Tender] = &[SUBSTATION, HOSPITAL];

fn met(n: u64, clause: &str, quote: &str) -> Requirement {
    Requirement {
        req_id: id(n),
        doc_id: id(70),
        section_id: id(60),
        shared_with: BTreeSet::new(),
        clause_ref: Some(clause.to_owned()),
        page: PageNo::new(u32::try_from(n).unwrap()).unwrap(),
        quote: NonEmptyText::new(quote).unwrap(),
        kind: RequirementKind::Requirement,
        mandatory: true,
        pass_fail: false,
        listed_as: None,
        read_before: Vec::new(),
        gate_ruling: None,
        counting_ruling: None,
        condition: None,
        weight: Weight::ONE,
        confidence: Some(Confidence::High),
        status: RequirementStatus::Met,
        override_reason: None,
        evidence: vec![evidence(n.try_into().unwrap(), Some("2027-12-31"))],
        superseded: None,
        extracted_at: ts("2027-01-10T09:00:00Z"),
    }
}

fn state(tender: &Tender) -> TenderState {
    let requirements: BTreeMap<_, _> =
        (1_u64..).zip(tender.clauses).map(|(n, (clause, quote))| (id(n), met(n, clause, quote))).collect();
    TenderState { requirements, ..TenderState::default() }
}

fn ask(state: &TenderState, question: &str) -> Answer {
    answer(state, Question::Text(question), date("2027-02-01"))
}

fn cited(reply: &Answer) -> Option<&str> {
    reply.source.as_ref().and_then(|source| source.clause_ref.as_deref())
}

#[test]
fn fr_97_a_question_in_the_askers_own_words_finds_its_clause() {
    let mut wrong = Vec::new();
    for tender in TENDERS {
        let state = state(tender);
        let missed: Vec<&str> = tender
            .questions
            .iter()
            .filter(|(clause, question)| cited(&ask(&state, question)) != Some(clause))
            .map(|(clause, _)| *clause)
            .collect();
        println!("{}: {}/{} right", tender.name, tender.questions.len() - missed.len(), tender.questions.len());
        if missed != tender.missed {
            wrong.push((tender.name, missed));
        }
    }
    assert!(wrong.is_empty(), "the misses changed: {wrong:?}");
}

#[test]
fn uc_14_a_decoy_in_the_askers_own_words_is_not_found() {
    for tender in TENDERS {
        let state = state(tender);
        for decoy in tender.decoys {
            let reply = ask(&state, decoy);
            assert_eq!((reply.status, cited(&reply)), (AnswerStatus::NotFound, None), "{}: {decoy}", tender.name);
        }
    }
}

#[test]
fn t_wrong_met_a_question_matched_to_the_wrong_clause_is_marked_for_review() {
    for tender in TENDERS {
        let state = state(tender);
        for (clause, question) in tender.questions {
            let reply = ask(&state, question);
            let right = cited(&reply) == Some(clause);
            let review = reply.status == AnswerStatus::NotFound || reply.needs_review();
            assert!(right || review, "{}: {question} got a confident {:?}", tender.name, cited(&reply));
        }
    }
}

#[test]
fn guarantee_and_bid_bond_do_not_cross_match_and_obtain_is_not_purchase() {
    let bond_tender = Tender {
        name: "bond-disambiguation",
        clauses: &[
            ("3.1", "The Contractor shall provide a guarantee."),
            ("3.2", "The Contractor shall provide a bid bond."),
        ],
        questions: &[],
        decoys: &[],
        missed: &[],
    };
    let bond_state = state(&bond_tender);
    for question in ["Do we need a bond?", "Which bond do we need?", "Must we provide a bond?"] {
        let reply = ask(&bond_state, question);
        assert_eq!((reply.status, cited(&reply)), (AnswerStatus::NotFound, None), "{question}");
    }

    let approval_tender = Tender {
        name: "obtain-approval",
        clauses: &[("1.1", "The Contractor shall obtain approval free of charge.")],
        questions: &[],
        decoys: &[],
        missed: &[],
    };
    let reply = ask(&state(&approval_tender), "Must we purchase approval?");
    assert_eq!((reply.status, cited(&reply)), (AnswerStatus::NotFound, None));
}
