//! The rules of one bid on the PCs of a whole team: when it may be released, and which components are mandatory
//! gates (FR-41, FR-95, ADR-0074).
#![allow(clippy::unwrap_used, reason = "a panic in a test is a failed assertion")]

mod common;

use common::{
    NextTime, Pc, Team, answer, copy_dir, deadline, finance_section, hse_section, open_tender, released_text,
    requirements_of, started_with,
};
use kotev_desktop::ErrorCode;
use kotev_domain::event::{EventBody, ImportedForPolish, ManifestEntry, ManifestPublished, RequirementOverridden};
use kotev_domain::ids::{ReqId, SectionId, WorkpackId};
use kotev_domain::readiness::{Band, ReleaseRule, Threshold};
use kotev_domain::tender::{AiOutput, Counting, DoubtKind, Importance, Requirement, RequirementStatus, TenderStatus};
use kotev_testkit::fixtures::{evidence, text};

fn overall(basis_points: u16) -> ReleaseRule {
    ReleaseRule::Overall(Threshold::new(basis_points).unwrap())
}

fn others(basis_points: u16) -> ReleaseRule {
    ReleaseRule::Others(Threshold::new(basis_points).unwrap())
}

fn list(components: &[&str]) -> Vec<String> {
    components.iter().map(|&line| line.to_owned()).collect()
}

/// The requirement of `clause` as the desk of this PC shows it.
fn clause(pc: &Pc, wp: WorkpackId, clause: &str) -> Requirement {
    let desk = pc.app().authority_desk(wp).unwrap();
    desk.requirements.into_iter().find(|r| r.clause_ref.as_deref() == Some(clause)).unwrap()
}

fn decide(team: &Team, wp: WorkpackId, clauses: &[&str], status: RequirementStatus) {
    for name in clauses {
        let req_id = clause(&team.authority, wp, name).req_id;
        let body = RequirementOverridden { req_id, status, reason: text("Seen on file") };
        team.authority.app().execute(wp, EventBody::RequirementOverridden(body)).unwrap();
    }
}

#[test]
fn fr_95_closed_gates_release_a_bid_only_when_its_score_reaches_the_rule_that_the_authority_chose() {
    let team = Team::enrolled();
    let wp = open_tender(&team);
    let authority = team.authority.app();
    let plan = clause(&team.authority, wp, "8.1").req_id;
    authority.rule_on_gate(wp, plan, false, text("The buyer waived it")).unwrap();
    decide(&team, wp, &["6.1", "6.2", "8.1"], RequirementStatus::Met);
    decide(&team, wp, &["6.3", "8.2"], RequirementStatus::PartlyMet);

    // One gate in full, two others in full and two by half are 80% of everything, and 75% of what is no gate.
    let polish = authority.final_polish(wp).unwrap();
    assert_eq!((polish.blocked, polish.ready, polish.rule), (false, false, others(9_000)));
    assert_eq!((polish.overall_basis_points, polish.others_basis_points), (Some(8_000), Some(7_500)));
    for rule in [overall(9_000), others(8_000), overall(8_100)] {
        let desk = authority.set_bid_rules(wp, rule, Vec::new()).unwrap();
        assert_eq!((desk.readiness.rule, desk.readiness.ready), (rule, false));
        assert_eq!(authority.release_bid(wp).unwrap_err().code, ErrorCode::Refused);
    }

    // Over 80% it is a good bid, and a good one still stays.
    let desk = authority.set_bid_rules(wp, overall(9_000), Vec::new()).unwrap();
    assert_eq!((desk.readiness.good, desk.readiness.ready), (true, false));
    assert!(authority.final_polish(wp).unwrap().good);
    assert_eq!(authority.release_bid(wp).unwrap_err().code, ErrorCode::Refused);

    let desk = authority.set_bid_rules(wp, others(7_500), Vec::new()).unwrap();
    assert!(desk.readiness.ready, "the same bid, under the other rule");
    let released = authority.release_bid(wp).unwrap();
    assert_eq!((released.others_basis_points, released.tender_status), (Some(7_500), TenderStatus::Approved));
    // The rules of a released bid stay as they were.
    assert_eq!(authority.set_bid_rules(wp, overall(7_000), Vec::new()).unwrap_err().code, ErrorCode::Refused);
}

/// The score climbs with every gate that closes, and the bid waits for the last gate and not for a score.
#[test]
fn an_15_a_bid_that_only_gates_hold_names_no_day_on_which_it_can_go() {
    let team = Team::enrolled();
    let wp = open_tender(&team);
    let authority = team.authority.app();
    for name in ["6.2", "6.3", "8.2"] {
        let req_id = clause(&team.authority, wp, name).req_id;
        authority.rule_on_gate(wp, req_id, true, text("The buyer said so")).unwrap();
    }
    for (day, name) in [(2, "6.1"), (3, "6.2"), (4, "6.3")] {
        team.set_clocks(&format!("2027-02-0{day}T09:00:00Z"));
        decide(&team, wp, &[name], RequirementStatus::Met);
    }
    let desk = authority.authority_desk(wp).unwrap();
    assert_eq!((desk.readiness.basis_points, desk.readiness.others_basis_points), (Some(6_000), None));
    let forecast = || authority.readiness_detail(wp).unwrap().forecast;
    assert!(desk.readiness.blocked && forecast().velocity_bp_per_day.unwrap() > 0);
    assert_eq!(forecast().estimated_days_to_go, None);

    decide(&team, wp, &["8.1", "8.2"], RequirementStatus::Met);
    assert_eq!(forecast().estimated_days_to_go, Some(0));
    let plan = clause(&team.authority, wp, "6.2").req_id;
    authority.raise_doubt(wp, plan, AiOutput::Reading, DoubtKind::WrongMeaning, text("Clause 6.2")).unwrap();
    assert_eq!(forecast().estimated_days_to_go, None, "an open flag holds the bid, whatever it scores");
}

#[test]
fn fr_41_a_listed_component_makes_its_clause_a_gate_on_every_pc_and_what_no_clause_names_is_said() {
    let team = Team::enrolled();
    let wp = open_tender(&team);
    let components = list(&["HSE plan; plan HSE", "Tax clearance certificate"]);
    for pc in [&team.bid_manager, &team.hse_lead] {
        let refused = pc.app().set_bid_rules(wp, overall(9_000), components.clone()).unwrap_err();
        assert_eq!(refused.code, ErrorCode::NotAllowed);
    }
    let unusable = team.authority.app().set_bid_rules(wp, overall(9_000), list(&["Bid bond", " ; "])).unwrap_err();
    assert_eq!(unusable.code, ErrorCode::Invalid);

    let authority = team.authority.app();
    let desk = authority.set_bid_rules(wp, overall(9_000), components.clone()).unwrap();
    assert_eq!(desk.rules.not_in_tender, [text("Tax clearance certificate")]);
    assert_eq!(authority.final_polish(wp).unwrap().not_in_tender, desk.rules.not_in_tender);
    // The same rules again are no change.
    let again = authority.set_bid_rules(wp, overall(9_000), components).unwrap();
    assert_eq!(again.rules.changes.len(), 1);
    assert_eq!(again.rules.changes[0].changed_by, team.authority.key_id);
    team.sync_all();

    for pc in [&team.authority, &team.bid_manager] {
        assert_eq!(clause(pc, wp, "6.2").listed_as, Some(text("HSE plan")));
        assert_eq!(clause(pc, wp, "6.3").listed_as, None);
    }
    let mine = requirements_of(&team.hse_lead, hse_section());
    assert_eq!(mine.iter().filter(|r| r.is_gate()).count(), 2, "the certificate and the plan");
    assert_eq!(team.hse_lead.app().my_section(wp, None).unwrap().readiness.gate_open, 2);
}

#[test]
fn fr_41_a_gate_by_hand_keeps_who_and_why_and_only_the_authority_takes_one_away() {
    let team = Team::enrolled();
    let wp = open_tender(&team);
    let (certificate, statistics): (ReqId, ReqId) =
        (clause(&team.authority, wp, "6.1").req_id, clause(&team.authority, wp, "6.3").req_id);
    let lead = team.hse_lead.app().rule_on_gate(wp, statistics, true, text("Asked for at the site visit"));
    assert_eq!(lead.unwrap_err().code, ErrorCode::NotAllowed);
    let bid_manager = team.bid_manager.app();
    bid_manager.rule_on_gate(wp, statistics, true, text("Asked for at the site visit")).unwrap();
    let refused = bid_manager.rule_on_gate(wp, certificate, false, text("The buyer waived it")).unwrap_err();
    assert_eq!(refused.code, ErrorCode::NotAllowed);
    team.sync_all();

    let made = clause(&team.authority, wp, "6.3");
    assert!(made.is_gate());
    let ruling = made.gate_ruling.unwrap();
    assert_eq!((ruling.ruled_by, ruling.reason), (team.bid_manager.key_id, text("Asked for at the site visit")));

    let authority = team.authority.app();
    let open_gates = |desk: &kotev_desktop::views::AuthorityDeskView| -> u32 {
        desk.readiness.sections.iter().map(|s| s.gate_open).sum()
    };
    assert_eq!(open_gates(&authority.authority_desk(wp).unwrap()), 3);
    let desk = authority.rule_on_gate(wp, certificate, false, text("The buyer waived it")).unwrap();
    assert_eq!(open_gates(&desk), 2);
    team.sync_all();
    let taken = clause(&team.bid_manager, wp, "6.1");
    assert!(!taken.is_gate(), "the ruling stands above the words of the tender");
    assert_eq!(taken.gate_ruling.unwrap().ruled_by, team.authority.key_id);
}

/// Every gate is closed and the score is high enough, and still the bid stays: one critical answer is missing.
#[test]
fn fr_95_a_critical_requirement_that_nobody_met_holds_the_release_on_every_pc() {
    let team = Team::enrolled();
    let wp = open_tender(&team);
    let authority = team.authority.app();
    let ruled = |pc: &Pc, req_id, importance, applies| {
        let counting = Counting { importance, needs_document: true, applies };
        pc.app().rule_on_counting(wp, req_id, counting, text("The buyer scores safety first"))
    };
    let met = ["6.1", "6.2", "8.1", "8.2"];
    decide(&team, wp, &met, RequirementStatus::Met);
    for name in met {
        ruled(&team.authority, clause(&team.authority, wp, name).req_id, Importance::Critical, true).unwrap();
    }
    authority.set_bid_rules(wp, overall(7_000), Vec::new()).unwrap();
    let statistics = clause(&team.authority, wp, "6.3").req_id;
    team.sync_all();
    let lead = ruled(&team.hse_lead, statistics, Importance::Critical, true);
    assert_eq!(lead.unwrap_err().code, ErrorCode::NotAllowed);
    let desk = ruled(&team.bid_manager, statistics, Importance::Critical, true).unwrap();
    assert_eq!((desk.readiness.basis_points, desk.readiness.band), (Some(8_000), Some(Band::Go)));
    assert_eq!((desk.readiness.open_critical, desk.readiness.ready, desk.readiness.good), (1, false, false));
    // The Authority set the status of this one, so a Bid Manager does not take it out.
    let certificate = clause(&team.authority, wp, "6.1").req_id;
    let refused = ruled(&team.bid_manager, certificate, Importance::Normal, false).unwrap_err();
    assert_eq!(refused.code, ErrorCode::NotAllowed);
    team.sync_all();

    assert_eq!(authority.release_bid(wp).unwrap_err().code, ErrorCode::Refused);
    let desk = ruled(&team.authority, statistics, Importance::Critical, false).unwrap();
    assert_eq!((desk.readiness.open_critical, desk.readiness.ready), (0, true));
    assert_eq!(desk.readiness.counts.not_applicable, 1);
    authority.release_bid(wp).unwrap();
}

#[test]
fn fr_95_the_next_bid_starts_with_the_last_rules_whoever_opens_it() {
    let team = Team::enrolled();
    let first = open_tender(&team);
    let authority = team.authority.app();
    authority.set_bid_rules(first, others(8_500), list(&["Bid bond"])).unwrap();

    let own = authority.create_workpack_view("Harbour lights", None, None, None, &[]).unwrap().tender_id;
    assert_eq!(authority.authority_desk(own).unwrap().readiness.rule, others(8_500));

    // A Bid Manager cannot set rules, so their tender gets them when the Authority confirms its deadline.
    let bid_manager = team.bid_manager.app();
    let theirs = bid_manager.create_workpack_view("Road signs", None, None, None, &[]).unwrap().tender_id;
    assert_eq!(bid_manager.authority_desk(theirs).unwrap().readiness.rule, others(9_000));
    team.sync_all();
    authority.join_workpack_view(theirs).unwrap();
    // The form starts with the saved list. An empty one would replace it by whatever is typed first.
    let offered = authority.authority_desk(theirs).unwrap().rules.from_last_bid.unwrap();
    assert_eq!((offered.release, Vec::from(offered.components)), (others(8_500), list(&["Bid bond"])));
    assert_eq!(bid_manager.authority_desk(theirs).unwrap().rules.from_last_bid, None);
    let due = deadline();
    authority.confirm_or_change_deadline(theirs, due.at.get(), due.tz.as_str(), "by hand").unwrap();
    let desk = authority.authority_desk(theirs).unwrap();
    assert_eq!((desk.readiness.rule, desk.rules.changes.len()), (others(8_500), 1));
    assert_eq!(desk.rules.from_last_bid, None);
    assert_eq!(desk.rules.not_in_tender, [text("Bid bond")]);
    // The first tender keeps its own.
    assert_eq!(authority.authority_desk(first).unwrap().rules.changes.len(), 1);
}

/// Puts the PC of the Authority back to what it held before `since`, as a backup does. It has read nothing since.
fn restored(team: &mut Team, since: impl FnOnce(&Team)) {
    let backup = team.root.path().join("backup");
    team.authority.app = None;
    copy_dir(&team.authority.data_dir, &backup);
    team.authority.restart();
    since(team);
    team.authority.app = None;
    std::fs::remove_dir_all(&team.authority.data_dir).unwrap();
    copy_dir(&backup, &team.authority.data_dir);
    team.authority.restart();
}

#[test]
fn fr_95_rules_that_a_restored_pc_already_shows_are_saved_when_the_team_has_others() {
    let mut team = Team::enrolled();
    let wp = open_tender(&team);
    team.authority.app().set_bid_rules(wp, others(8_500), Vec::new()).unwrap();
    restored(&mut team, |team| {
        team.authority.app().set_bid_rules(wp, overall(9_500), Vec::new()).unwrap();
        team.sync_all();
    });
    team.authority.app().set_bid_rules(wp, others(8_500), Vec::new()).unwrap();
    team.sync_all();
    for pc in [&team.authority, &team.bid_manager] {
        assert_eq!(pc.app().authority_desk(wp).unwrap().readiness.rule, others(8_500), "{:?}", pc.role);
    }
}

#[test]
fn fr_95_a_restored_pc_does_not_put_the_last_rules_in_place_of_those_of_the_bid() {
    let mut team = Team::enrolled();
    let first = open_tender(&team);
    team.authority.app().set_bid_rules(first, others(8_500), Vec::new()).unwrap();
    let theirs = team.bid_manager.app().create_workpack_view("Road signs", None, None, None, &[]).unwrap().tender_id;
    team.sync_all();
    team.authority.app().join_workpack_view(theirs).unwrap();
    restored(&mut team, |team| {
        team.authority.app().set_bid_rules(theirs, overall(9_500), list(&["Bid bond"])).unwrap();
        team.sync_all();
    });
    let (authority, due) = (team.authority.app(), deadline());
    authority.confirm_or_change_deadline(theirs, due.at.get(), due.tz.as_str(), "by hand").unwrap();
    let desk = authority.authority_desk(theirs).unwrap();
    assert_eq!((desk.readiness.rule, desk.rules.changes.len()), (overall(9_500), 1));
}

/// A bid whose every answer is met.
fn ready_bid() -> (Team, WorkpackId) {
    let team = Team::enrolled();
    let wp = open_tender(&team);
    all_met(&team.hse_lead, wp, hse_section(), "Every answer");
    all_met(&team.finance_lead, wp, finance_section(), "Every answer");
    team.sync_all();
    assert!(team.authority.app().final_polish(wp).unwrap().ready);
    (team, wp)
}

fn all_met(lead: &Pc, wp: WorkpackId, section: SectionId, draft: &str) {
    let all: Vec<ReqId> = requirements_of(lead, section).iter().map(|r| r.req_id).collect();
    answer(lead, wp, section, draft, &all);
    lead.app().sync().unwrap();
}

/// The gates stay closed, and the score falls below the rule.
fn take_two_answers_back(lead: &Pc, wp: WorkpackId) {
    let gates: Vec<ReqId> =
        requirements_of(lead, hse_section()).iter().filter(|r| r.is_gate()).map(|r| r.req_id).collect();
    answer(lead, wp, hse_section(), "Two answers are open again", &gates);
    lead.app().sync().unwrap();
}

/// The Authority opens the app and releases the bid at once.
#[test]
fn fr_95_the_release_counts_the_answers_that_came_while_the_app_was_closed() {
    let (mut team, wp) = ready_bid();
    team.authority.app = None;
    take_two_answers_back(&team.hse_lead, wp);
    team.authority.restart();
    assert_eq!(team.authority.app().release_bid(wp).unwrap_err().code, ErrorCode::Refused);
    let polish = team.authority.app().final_polish(wp).unwrap();
    assert_eq!((polish.blocked, polish.ready, polish.tender_status), (false, false, TenderStatus::Open));
}

/// The folder is out of reach when the release begins, and is back while it checks the score.
#[test]
fn fr_95_no_answer_slips_in_when_the_folder_comes_back_during_a_release() {
    let (mut team, wp) = ready_bid();
    team.authority.app = None;
    take_two_answers_back(&team.hse_lead, wp);
    let (folder, away) = (team.workpack_dir.clone(), team.root.path().join("away"));
    std::fs::rename(&folder, &away).unwrap();
    let clock = NextTime::at("2027-02-01T09:00:00Z");
    let authority = started_with(&team.authority, &clock);
    clock.then(move || {
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::rename(&away, &folder).unwrap();
    });
    assert_eq!(authority.release_bid(wp).unwrap_err().code, ErrorCode::Unavailable);
    assert!(clock.is_done(), "the folder is back");
    // Now the PC reads the two answers that were taken back.
    assert_eq!(authority.release_bid(wp).unwrap_err().code, ErrorCode::Refused);
    let polish = authority.final_polish(wp).unwrap();
    assert_eq!((polish.ready, polish.tender_status), (false, TenderStatus::Open));
}

/// The window syncs on its own while the Authority releases the bid. Both syncs here run after the first look at the
/// score. The tender stays open after the refusal, so the lead can go on.
#[test]
fn fr_95_a_release_counts_and_sends_what_a_sync_takes_in_meanwhile() {
    let (mut team, wp) = ready_bid();
    team.authority.app = None;
    let clock = NextTime::at("2027-02-01T09:00:00Z");
    let authority = started_with(&team.authority, &clock);
    authority.sync().unwrap();
    let sync_meanwhile = || {
        let window = authority.clone();
        clock.then(move || drop(window.sync().unwrap()));
    };

    take_two_answers_back(&team.hse_lead, wp);
    sync_meanwhile();
    assert_eq!(authority.release_bid(wp).unwrap_err().code, ErrorCode::Refused);
    assert!(clock.is_done());
    let polish = authority.final_polish(wp).unwrap();
    assert_eq!((polish.ready, polish.tender_status), (false, TenderStatus::Open));

    all_met(&team.hse_lead, wp, hse_section(), "Every answer again");
    authority.sync().unwrap();
    all_met(&team.hse_lead, wp, hse_section(), "THE-LATEST-WORDS");
    sync_meanwhile();
    assert_eq!(authority.release_bid(wp).unwrap().tender_status, TenderStatus::Approved);
    assert!(clock.is_done());
    assert!(released_text(&authority, wp).contains("THE-LATEST-WORDS"), "the bid holds the draft that the score is of");
}

/// Evidence runs out after the import, so the approval is refused while the tender is with the Authority. No lead can
/// answer then. The Authority sets the status with a reason, and releases.
#[test]
fn fr_95_a_release_that_is_refused_after_its_import_goes_on_once_the_authority_sets_the_status() {
    let (team, wp) = ready_bid();
    let lead = team.hse_lead.app();
    let version_id = answer(&team.hse_lead, wp, hse_section(), "Certificates until today", &[]);
    let requirements = requirements_of(&team.hse_lead, hse_section());
    let entries = requirements.iter().zip(1u8..).map(|(req, n)| ManifestEntry {
        req_id: req.req_id,
        status: RequirementStatus::Met,
        evidence: vec![evidence(n, (!req.is_gate()).then_some("2027-02-01"))],
    });
    let manifest = ManifestPublished { version_id, entries: entries.collect() };
    lead.execute(wp, EventBody::ManifestPublished(manifest)).unwrap();
    team.sync_all();
    let authority = team.authority.app();
    authority.execute(wp, EventBody::ImportedForPolish(ImportedForPolish { round: 1 })).unwrap();

    team.set_clocks("2027-02-02T08:00:00Z");
    assert_eq!(authority.release_bid(wp).unwrap_err().code, ErrorCode::Refused);
    assert_eq!(authority.final_polish(wp).unwrap().tender_status, TenderStatus::WithAuthority);
    for req in requirements.iter().filter(|req| !req.is_gate()) {
        let reason = text("The renewed certificate is on file");
        authority.override_requirement_view(wp, req.req_id, RequirementStatus::Met, reason).unwrap();
    }
    assert_eq!(authority.release_bid(wp).unwrap().tender_status, TenderStatus::Approved);
}
