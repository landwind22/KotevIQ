//! Remaining requirement IDs that this run closed: FR-17, FR-51, FR-87, FR-91, FR-93, FR-94, FR-96.
#![allow(clippy::unwrap_used, reason = "a panic in a test is a failed assertion")]

mod common;

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use common::{Pc, Team, answer, finance_section, hse_section, library_file, library_source, open_tender, tender};
use kotev_app::ports::LocalPolicy as _;
use kotev_crypto::entropy::SeededEntropy;
use kotev_crypto::{SigningKey, VerifyingKey};
use kotev_desktop::layout::{FoundIn, LayoutAsk, LayoutCheckView};
use kotev_desktop::reminders::Addresses;
use kotev_desktop::{App, ErrorCode};
use kotev_domain::event::{EventBody, ImportedForPolish, TenderCreated};
use kotev_domain::org::{Department, Role};
use kotev_domain::policy::OrgPolicy;
use kotev_domain::tender::{PageNo, SectionStatus};
use kotev_testkit::fixtures::{id, ts};

#[test]
fn fr_87_the_authority_can_switch_off_the_with_authority_status_line() {
    let team = Team::enrolled();
    let wp = open_tender(&team);
    answer(&team.hse_lead, wp, hse_section(), "HSE plan", &[]);
    team.sync_all();
    team.authority.app().execute(wp, EventBody::ImportedForPolish(ImportedForPolish { round: 1 })).unwrap();
    team.sync_all();
    assert_eq!(team.hse_lead.app().my_section(wp, None).unwrap().section.status, SectionStatus::WithAuthority);
    team.authority.app().set_with_authority_visible_view(false).unwrap();
    team.sync_all();
    assert_eq!(team.hse_lead.app().my_section(wp, None).unwrap().section.status, SectionStatus::Published);
    assert_eq!(
        team.authority
            .app()
            .authority_desk(wp)
            .unwrap()
            .sections
            .iter()
            .find(|s| s.section_id == hse_section())
            .unwrap()
            .status,
        SectionStatus::WithAuthority
    );
}

#[test]
fn fr_87_a_status_switch_that_the_authority_did_not_sign_changes_nothing() {
    let team = Team::enrolled();
    let visible = || team.hse_lead.app().with_authority_visible_view().unwrap().visible;
    team.authority.app().set_with_authority_visible_view(false).unwrap();
    let path = team.workpack_dir.join("kotev-status.json");
    let signed = fs::read_to_string(&path).unwrap();
    let forged = signed.replace("\"visible\":false", "\"visible\":true");
    let theirs =
        signed.replace(&team.authority.app().device_id().to_string(), &team.finance_lead.app().device_id().to_string());
    assert!(forged != signed && theirs != signed);
    for untrusted in [&forged, &theirs] {
        fs::write(&path, untrusted).unwrap();
        assert!(visible(), "a PC that never saw a switch it can trust shows the status");
    }
    fs::write(&path, &signed).unwrap();
    assert!(!visible());
    for untrusted in [&forged, &theirs] {
        fs::write(&path, untrusted).unwrap();
        assert!(!visible(), "a PC keeps the last switch that the Authority signed");
    }
    fs::remove_file(&path).unwrap();
    assert!(!visible());
}

#[test]
fn fr_87_an_older_status_switch_put_back_changes_nothing_and_the_authority_replaces_it() {
    let team = Team::enrolled();
    let authority = team.authority.app();
    let visible = |pc: &Pc| pc.app().with_authority_visible_view().unwrap().visible;
    let path = team.workpack_dir.join("kotev-status.json");
    authority.set_with_authority_visible_view(true).unwrap();
    let older = fs::read_to_string(&path).unwrap();
    authority.set_with_authority_visible_view(false).unwrap();
    assert!(!visible(&team.hse_lead));

    fs::write(&path, &older).unwrap();
    assert!(!visible(&team.hse_lead));

    // This lead's PC never saw the newer switch, so the Authority's PC has to put it back.
    authority.deliver_due(&[], &Addresses::new(), ts("2027-02-01T10:00:00Z")).unwrap();
    assert!(!visible(&team.finance_lead));
}

#[test]
fn fr_91_the_win_draft_quotes_only_this_organisations_record() {
    let team = Team::enrolled();
    let wp = open_tender(&team);
    answer(&team.hse_lead, wp, hse_section(), "ISO 14001 certificate is on file for this yard.", &[]);
    team.sync_all();
    let draft = team.authority.app().draft_win_themes_view(wp).unwrap();
    assert!(draft.summary.contains("ISO 14001 certificate is on file"), "{draft:?}");
    assert!(!draft.summary.contains("invented-zephyr-claim"));
    assert!(draft.sources.iter().any(|s| s.contains("ISO 14001 certificate is on file")));
    assert!(draft.unread.is_empty(), "{draft:?}");

    team.hse_lead.app().publish_version(wp, hse_section(), b"%PDF-1.4\x00binary").unwrap();
    team.sync_all();
    let unread_draft = team.authority.app().draft_win_themes_view(wp).unwrap();
    assert_eq!(unread_draft.unread, vec![kotev_domain::org::Department::Hse]);
}

#[test]
fn fr_84_the_bid_manager_drafts_win_themes_checks_the_layout_and_reads_the_alerts_like_the_authority() {
    let team = Team::enrolled();
    let wp = open_tender(&team);
    answer(&team.hse_lead, wp, hse_section(), "ISO 14001 certificate is on file for this yard.", &[]);
    team.sync_all();
    let (authority, manager, lead) = (team.authority.app(), team.bid_manager.app(), team.hse_lead.app());
    let (theirs, own) = (authority.draft_win_themes_view(wp).unwrap(), manager.draft_win_themes_view(wp).unwrap());
    assert_eq!((own.summary, own.sources), (theirs.summary, theirs.sources));
    // Each PC numbers its own rows.
    let planned = |app: &App| {
        let rows = app.alerts_delivery(wp).unwrap().schedule;
        rows.into_iter().map(|row| (row.code, row.scheduled_at, row.recipient_role)).collect::<Vec<_>>()
    };
    assert_ne!(planned(manager), []);
    assert_eq!(planned(manager), planned(authority));

    // Every PC plans the reminders, and only the PC of the Authority sends them.
    team.set_clocks("2027-03-04T09:00:00Z");
    for app in [authority, manager] {
        app.deliver_due(&[], &Addresses::new(), ts("2027-03-04T09:00:00Z")).unwrap();
    }
    assert_eq!(planned(manager), planned(authority));

    // The client moves the deadline. Both PCs cancel the old plan, and only the log can say so.
    authority.confirm_or_change_deadline(wp, ts("2027-03-17T15:00:00Z").get(), "Africa/Lagos", "Portal").unwrap();
    team.sync_all();
    for app in [authority, manager] {
        app.deliver_due(&[], &Addresses::new(), ts("2027-03-04T10:00:00Z")).unwrap();
    }
    let still_planned = |app: &App| {
        let rows = app.alerts_delivery(wp).unwrap().schedule;
        let (cancelled, standing): (Vec<_>, Vec<_>) = rows.into_iter().partition(|row| row.status == "cancelled");
        let standing = standing.into_iter().map(|row| (row.code, row.scheduled_at, row.recipient_role));
        (cancelled.len(), standing.collect::<Vec<_>>())
    };
    let ((cancelled, on_the_log), (unexplained, planned_here)) = (still_planned(authority), still_planned(manager));
    assert!(cancelled > 0 && !on_the_log.is_empty());
    assert_eq!((unexplained, planned_here), (0, on_the_log), "no log here says that a row is cancelled");
    assert!(authority.alerts_delivery(wp).unwrap().keeps_log);
    assert!(!manager.alerts_delivery(wp).unwrap().keeps_log, "this PC does not know what the other one sent");

    assert_eq!(lead.draft_win_themes_view(wp).unwrap_err().code, ErrorCode::NotAllowed);
    assert_eq!(lead.layout_check_view(wp).unwrap_err().code, ErrorCode::NotAllowed);
    assert_eq!(lead.alerts_delivery(wp).unwrap_err().code, ErrorCode::NotAllowed);
}

/// The words of each rule, whether the drafts break it, and what it asks for.
fn rules(check: &LayoutCheckView) -> Vec<(&str, bool, &LayoutAsk)> {
    check.rules.iter().map(|rule| (rule.quote.as_str(), rule.is_broken, &rule.asks)).collect()
}

#[test]
fn fr_93_the_layout_check_calls_broken_what_the_drafts_settle_and_lists_the_rest() {
    let team = Team::enrolled();
    let app = team.bid_manager.app();
    let wp = open_tender(&team);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("format.md");
    let format = "9.1 The bid shall not exceed 1 pages.\n9.2 Each CV shall not exceed 1 page.\n9.3 The file name shall be \
                  LOT2-BID.docx.\nrequired form: Form of Tender\n9.4 The bidder shall sign the Form of Tender.\n9.5 The bidder shall \
                  submit the Form of Bid Security.\n9.6 The bid shall be arranged in the following order:\n";
    fs::write(&path, format).unwrap();
    app.ingest_tender_file_view(wp, &path, None).unwrap();
    team.sync_all();
    let check = || app.layout_check_view(wp).unwrap();
    let before = check();
    assert_eq!(before.pages, 0);
    assert!(before.rules.iter().all(|rule| !rule.is_broken), "nobody has written a draft yet: {before:?}");

    answer(&team.hse_lead, wp, hse_section(), &"word ".repeat(800), &[]);
    answer(&team.finance_lead, wp, finance_section(), "We enclose the Form of\nbid security.", &[]);
    team.sync_all();
    let long = check();
    let form = |name: &str| LayoutAsk::RequiredForm { name: Some(name.to_owned()) };
    let found = [
        ("9.1 The bid shall not exceed 1 pages.", true, &LayoutAsk::PageLimit { at_most: Some(1) }),
        ("required form: Form of Tender", true, &form("Form of Tender")),
        ("9.2 Each CV shall not exceed 1 page.", false, &LayoutAsk::PageLimit { at_most: None }),
        ("9.3 The file name shall be LOT2-BID.docx.", false, &LayoutAsk::FileNaming),
        ("9.5 The bidder shall submit the Form of Bid Security.", false, &form("Form of Bid Security")),
        ("9.6 The bid shall be arranged in the following order:", false, &LayoutAsk::Order),
    ];
    assert_eq!(rules(&long), found, "a form is asked for once, and only the text in the drafts settles a rule");
    assert_eq!((long.pages, long.broken, long.left_out), (2, 2, 0));
    let page = PageNo::new(1).unwrap();
    assert_eq!(long.rules[0].found_in, FoundIn::Tender { document: "format.md".to_owned(), page });

    // The form may stand in a file that the app cannot read. The text that it did read is still too long.
    answer(&team.finance_lead, wp, finance_section(), "%PDF-1.7 not a text", &[]);
    team.sync_all();
    let unread = check();
    assert_eq!(unread.unread, [Department::Finance]);
    assert_eq!(
        unread.rules.iter().filter(|rule| rule.is_broken).map(|rule| &rule.asks).collect::<Vec<_>>(),
        [found[0].2]
    );

    // The Authority's PC did not read the file. It knows the rules that became requirements.
    let other = team.authority.app().layout_check_view(wp).unwrap();
    assert!(!other.has_every_file);
    assert!(other.rules.iter().any(|rule| rule.quote.contains("Form of Bid Security")), "{other:?}");
    // A line beside the limit can say what does not count, and this PC does not have that line.
    let limit = other.rules.iter().find(|rule| rule.quote.contains("The bid shall not exceed 1 pages")).unwrap();
    assert_eq!((&limit.asks, limit.is_broken), (&LayoutAsk::PageLimit { at_most: None }, false));
}

/// A tender can come from anybody, and a list of a million rules would stop the window.
#[test]
fn fr_93_the_list_of_rules_has_an_end_and_says_what_it_left_out() {
    let team = Team::enrolled();
    let app = team.bid_manager.app();
    let wp = open_tender(&team);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("format.md");
    let mut lines: Vec<String> =
        (1..=250).map(|n| format!("9.{n} Each CV of post {n} shall not exceed 3 pages.")).collect();
    lines.push(format!("The bid, {}, shall not exceed 40 pages.", "as a whole and in one volume ".repeat(60)));
    fs::write(&path, lines.join("\n")).unwrap();
    app.ingest_tender_file_view(wp, &path, None).unwrap();
    let check = app.layout_check_view(wp).unwrap();
    assert_eq!((check.rules.len(), check.broken, check.left_out), (200, 0, 51));

    let forms: Vec<String> = (1..=300).map(|n| format!("Required form: Form of Bond {n}")).collect();
    let path = dir.path().join("forms.md");
    fs::write(&path, forms.join("\n")).unwrap();
    app.ingest_tender_file_view(wp, &path, None).unwrap();
    answer(&team.hse_lead, wp, hse_section(), "HSE plan with the Form of Bond 7", &[]);
    team.sync_all();
    let check = app.layout_check_view(wp).unwrap();
    assert_eq!((check.rules.len(), check.broken, check.left_out), (200, 299, 351), "the core counts, and not the list");
}

/// The page of the tender still has the old words. A colleague's PC, which has only the requirements, does not know them.
#[test]
fn fr_93_a_rule_that_an_addendum_replaced_is_not_checked_any_more() {
    let team = Team::enrolled();
    let app = team.bid_manager.app();
    let wp = open_tender(&team);
    let dir = tempfile::tempdir().unwrap();
    let read = |name: &str, text: &str, amends| {
        let path = dir.path().join(name);
        fs::write(&path, text).unwrap();
        app.ingest_tender_file_view(wp, &path, amends).unwrap()
    };
    let forms = "7.1 The bidder shall submit the Form of Bid Bond.\n7.2 The bidder shall submit the Form of Oath.\n";
    let main = read("ITT.md", forms, None).doc_id;
    answer(&team.hse_lead, wp, hse_section(), "HSE plan", &[]);
    team.sync_all();
    let asked = |pc: &Pc| -> BTreeSet<String> {
        pc.app().layout_check_view(wp).unwrap().rules.into_iter().map(|rule| rule.quote).collect()
    };
    let rules = |numbered: [&str; 2]| BTreeSet::from(numbered.map(|form| format!("{form}.")));
    let [bond, oath] =
        ["7.1 The bidder shall submit the Form of Bid Bond", "7.2 The bidder shall submit the Form of Oath"];
    assert_eq!(asked(&team.bid_manager), rules([bond, oath]));

    let new = "7.1 The bidder shall submit the Form of Bank Guarantee";
    let changed = read("Addendum 1.md", &format!("Clause 7.1 is amended to read as follows:\n{new}.\n"), Some(main));
    assert_eq!(changed.superseded_count, 1);
    team.sync_all();
    assert_eq!(asked(&team.bid_manager), rules([new, oath]));
    // A requirement keeps its clause number apart from its words.
    let words = |form: &str| form.split_once(' ').unwrap().1.to_owned();
    let [new, oath] = [words(new), words(oath)];
    assert_eq!(asked(&team.authority), rules([&new, &oath]));
}

/// The words of a clause that counts can stand in a longer one that was withdrawn.
#[test]
fn fr_93_a_withdrawn_clause_is_gone_though_a_shorter_one_begins_like_it() {
    let team = Team::enrolled();
    let app = team.bid_manager.app();
    let wp = open_tender(&team);
    let dir = tempfile::tempdir().unwrap();
    let read = |name: &str, text: &str, amends| {
        let path = dir.path().join(name);
        fs::write(&path, text).unwrap();
        app.ingest_tender_file_view(wp, &path, amends).unwrap()
    };
    let clauses = "7.1 The bidder shall submit Form A and Form B\n7.2 The bidder shall submit Form A\n";
    let main = read("ITT.md", clauses, None).doc_id;
    let forms =
        || -> Vec<LayoutAsk> { app.layout_check_view(wp).unwrap().rules.into_iter().map(|rule| rule.asks).collect() };
    let form = |name: &str| LayoutAsk::RequiredForm { name: Some(name.to_owned()) };
    assert_eq!(forms(), [form("Form A"), form("Form B")]);
    assert_eq!(read("Addendum 1.md", "Clause 7.1 is deleted.\n", Some(main)).superseded_count, 1);
    assert_eq!(forms(), [form("Form A")]);
}

#[test]
fn fr_93_a_limit_at_the_foot_of_a_page_is_read_with_the_next_page() {
    let team = Team::enrolled();
    let app = team.bid_manager.app();
    let wp = open_tender(&team);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("format.md");
    fs::write(&path, "The bid shall be limited to 1 page.\n\u{c}The annexes are not counted.\n").unwrap();
    app.ingest_tender_file_view(wp, &path, None).unwrap();
    answer(&team.hse_lead, wp, hse_section(), &"word ".repeat(800), &[]);
    team.sync_all();
    let check = app.layout_check_view(wp).unwrap();
    assert_eq!(
        rules(&check),
        [("The bid shall be limited to 1 page.", false, &LayoutAsk::PageLimit { at_most: None })]
    );
    let page = PageNo::new(1).unwrap();
    assert_eq!(check.rules[0].found_in, FoundIn::Tender { document: "format.md".to_owned(), page });
}

/// The text of a tender file stays on the PC that read it, so no other PC may call the draft clean.
#[test]
fn fr_93_only_the_pc_that_read_every_file_of_the_tender_checks_the_layout_against_all_of_them() {
    let team = Team::enrolled();
    let wp = team.bid_manager.app().open_work_pack(tender(team.authority.app().device_id())).unwrap();
    team.sync_all();
    let dir = tempfile::tempdir().unwrap();
    let read = |pc: &Pc, name: &str, words: &str| {
        let path = dir.path().join(name);
        fs::write(&path, words).unwrap();
        pc.app().ingest_tender_file_view(wp, &path, None).unwrap();
        team.sync_all();
    };
    let has_every_file =
        || [&team.bid_manager, &team.authority].map(|pc| pc.app().layout_check_view(wp).unwrap().has_every_file);
    read(&team.bid_manager, "format.md", "9.1 The bid shall not exceed 40 pages.\n");
    assert_eq!(has_every_file(), [true, false]);
    read(&team.authority, "annex.md", "3.1 The bidder shall attach a bank reference.\n");
    assert_eq!(has_every_file(), [false, false], "each of the two holds one file");
}

#[test]
fn fr_93_a_page_that_could_not_be_read_may_hold_a_layout_rule() {
    let team = Team::enrolled();
    let app = team.bid_manager.app();
    let wp = app.open_work_pack(tender(team.authority.app().device_id())).unwrap();
    team.sync_all();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("format.txt");
    fs::write(&path, b"9.1 The bid shall not exceed 40 pages.\x0c\xff\xfe\xff").unwrap();
    app.ingest_tender_file_view(wp, &path, None).unwrap();
    assert!(!app.layout_check_view(wp).unwrap().has_every_file);
}

#[test]
fn fr_94_everybody_installs_a_library_on_their_own_pc_and_only_from_the_vendor() {
    let team = Team::enrolled();
    let lead = team.hse_lead.app();
    let dir = tempfile::tempdir().unwrap();
    let act = library_source("Local Content Act", Some("Exampleland"), "Local content rules apply.");
    let (path, vendor) = library_file(dir.path(), 3, vec![act.clone()]);
    assert_eq!(lead.installed_library_view().unwrap().version, 0);

    let installed = lead.install_library_file_view(&path, &vendor).unwrap();
    assert_eq!(installed, lead.installed_library_view().unwrap());
    let [source] = installed.sources.as_slice() else { panic!("{installed:?}") };
    assert_eq!((source.licence.as_str(), source.redistribution.as_str()), ("CC-BY-4.0", "allowed with attribution"));
    assert_eq!((source.jurisdiction.as_deref(), source.effective_date), (Some("Exampleland"), act.effective_date));
    assert_eq!(team.authority.app().installed_library_view().unwrap().version, 0, "nothing of it is synced");

    let refused = |path: &Path, vendor: &VerifyingKey| lead.install_library_file_view(path, vendor).unwrap_err().code;
    let other_vendor = SigningKey::generate(&SeededEntropy::new(95)).unwrap().verifying_key();
    assert_eq!(refused(&path, &other_vendor), ErrorCode::Invalid);
    assert_eq!(refused(&dir.path().join("missing.json"), &vendor), ErrorCode::Invalid);
    let (older, _) = library_file(dir.path(), 2, vec![act]);
    assert_eq!(refused(&older, &vendor), ErrorCode::Conflict);
    assert_eq!(lead.installed_library_view().unwrap(), installed);
    if std::env::var("KOTEV_LICENCE_VENDOR_PUBKEY").unwrap_or_default().trim().is_empty() {
        assert_eq!(lead.install_library_picked_view(&path).unwrap_err().code, ErrorCode::NoVendorKey);
    }
}

#[test]
fn fr_94_a_search_shows_public_rules_beside_our_own_documents_and_never_among_them() {
    let team = Team::enrolled();
    let wp = open_tender(&team);
    let lead = team.hse_lead.app();
    let search = |query: &str| lead.heritage_search(wp, query).unwrap();
    assert_eq!(search("sealed tenders").library, []);

    let dir = tempfile::tempdir().unwrap();
    let act = "Sealed tenders stay closed until the day of the opening.\n\nA bond backs each tender.";
    let (path, vendor) = library_file(dir.path(), 1, vec![library_source("Procurement Act", Some("Exampleland"), act)]);
    lead.install_library_file_view(&path, &vendor).unwrap();
    let found = search("sealed tenders");
    let [passage] = found.library.as_slice() else { panic!("{found:?}") };
    assert!(passage.excerpt.starts_with("Sealed tenders stay closed"), "{passage:?}");
    assert_eq!(
        (passage.source.name.as_str(), passage.source.jurisdiction.as_deref()),
        ("Procurement Act", Some("Exampleland"))
    );
    assert_eq!(found.hits, [], "it is no document of ours, so nobody can attach or offer it");
    assert_eq!(search("").library, []);
}

#[test]
fn fr_93_fr_94_the_layout_check_reads_the_public_rules_of_the_place_that_the_tender_names() {
    let team = Team::enrolled();
    let app = team.bid_manager.app();
    let wp = open_tender(&team);
    let unnamed = TenderCreated { jurisdiction: None, ..tender(team.authority.app().device_id()) };
    let elsewhere = app.open_work_pack(unnamed).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let sources = vec![
        // On its line the name of the form has an end.
        library_source("Procurement Act", Some("ng"), "Required form: Form of Declaration\nBids stay sealed."),
        library_source("Other Act", Some("Otherland"), "The bidder shall submit the Form of Oath."),
        library_source("Open standard", None, "Each CV shall not exceed 2 pages."),
    ];
    let (path, vendor) = library_file(dir.path(), 1, sources);
    app.install_library_file_view(&path, &vendor).unwrap();
    answer(&team.hse_lead, wp, hse_section(), "HSE plan", &[]);
    team.sync_all();

    let check = app.layout_check_view(wp).unwrap();
    let place = |source: &str| FoundIn::Library { source: source.to_owned() };
    let found: Vec<_> = check.rules.iter().map(|rule| (&rule.found_in, rule.is_broken)).collect();
    assert_eq!(found, [(&place("Procurement Act"), true), (&place("Open standard"), false)]);
    assert_eq!(check.rules[0].quote, "Required form: Form of Declaration");
    assert_eq!(check.other_jurisdictions, ["Otherland".to_owned()].into());

    let check = app.layout_check_view(elsewhere).unwrap();
    assert_eq!(check.rules.len(), 1);
    assert_eq!((check.jurisdiction, check.other_jurisdictions.len()), (None, 2));
}

#[test]
fn fr_96_a_proven_set_handover_lands_in_the_organisation_archive() {
    let team = Team::enrolled();
    team.hse_lead.app().save_proven_set_item_view("yard-hse-plan.pdf", "Use the 2025 yard plan").unwrap();
    let handed = team.hse_lead.app().hand_over_proven_set_view().unwrap();
    assert_eq!(handed.items[0].file_name, "yard-hse-plan.pdf");
    for reader in [&team.authority, &team.finance_lead] {
        let archive = reader.app().proven_set_archive_view().unwrap();
        assert_eq!(archive.len(), 1);
        assert_eq!(archive[0].items, handed.items);
    }
}

#[test]
fn fr_87_a_choice_made_before_the_switch_was_signed_still_hides_the_status() {
    let team = Team::enrolled();
    let store = team.authority.store();
    let policy = OrgPolicy { with_authority_status_visible: false, ..store.org_policy().unwrap() };
    store.set_org_policy(&policy).unwrap();
    let visible = || team.hse_lead.app().with_authority_visible_view().unwrap().visible;
    assert!(visible());
    team.authority.app().deliver_due(&[], &Addresses::new(), ts("2027-02-01T10:00:00Z")).unwrap();
    assert!(!visible());
}

#[test]
fn fr_96_a_handover_is_sealed_in_the_shared_folder_and_a_changed_one_is_refused() {
    let team = Team::enrolled();
    let hse = team.hse_lead.app();
    hse.save_proven_set_item_view("yard-hse-plan.pdf", "Use the 2025 yard plan").unwrap();
    hse.hand_over_proven_set_view().unwrap();
    let path = team.workpack_dir.join(format!("proven-set-{}.json", team.hse_lead.key_id));
    let shared = fs::read_to_string(&path).unwrap();
    assert!(!shared.contains("yard"), "{shared}");

    let from_finance = shared.replace(&hse.device_id().to_string(), &team.finance_lead.app().device_id().to_string());
    let from_nobody = shared.replace(&team.hse_lead.key_id.to_string(), &team.finance_lead.key_id.to_string());
    for changed in [from_finance, from_nobody] {
        assert_ne!(changed, shared);
        fs::write(&path, changed).unwrap();
        assert_eq!(team.bid_manager.app().proven_set_archive_view().unwrap(), []);
    }
    fs::write(&path, shared).unwrap();
    assert_eq!(team.bid_manager.app().proven_set_archive_view().unwrap().len(), 1);
}

#[test]
fn fr_96_an_older_handover_put_back_is_replaced_by_the_newest_one() {
    let team = Team::enrolled();
    let hse = team.hse_lead.app();
    let path = team.workpack_dir.join(format!("proven-set-{}.json", team.hse_lead.key_id));
    hse.save_proven_set_item_view("yard-hse-plan.pdf", "Use the 2025 yard plan").unwrap();
    hse.hand_over_proven_set_view().unwrap();
    let older = fs::read_to_string(&path).unwrap();
    team.set_clocks("2027-02-01T09:00:00Z");
    hse.save_proven_set_item_view("yard-hse-plan.pdf", "Use the 2026 yard plan").unwrap();
    hse.hand_over_proven_set_view().unwrap();
    team.authority.app().proven_set_archive_view().unwrap();

    fs::write(&path, &older).unwrap();
    team.authority.app().deliver_due(&[], &Addresses::new(), ts("2027-02-01T10:00:00Z")).unwrap();
    let archive = team.bid_manager.app().proven_set_archive_view().unwrap();
    assert_eq!(archive[0].items[0].note, "Use the 2026 yard plan");
}

/// Another holder signs a file of their own and puts it in the place of the first one's.
#[test]
fn fr_96_a_handover_of_another_holder_does_not_stand_in_for_the_one_that_belongs_there() {
    let team = Team::enrolled();
    let place = |pc: &Pc| team.workpack_dir.join(format!("proven-set-{}.json", pc.key_id));
    for (pc, note) in [(&team.finance_lead, "Finance"), (&team.hse_lead, "Use the 2025 yard plan")] {
        pc.app().save_proven_set_item_view("plan.pdf", note).unwrap();
        pc.app().hand_over_proven_set_view().unwrap();
    }
    let finance = fs::read_to_string(place(&team.finance_lead)).unwrap();
    team.authority.app().proven_set_archive_view().unwrap();
    fs::remove_file(place(&team.finance_lead)).unwrap();
    fs::write(place(&team.hse_lead), &finance).unwrap();

    assert_eq!(team.bid_manager.app().proven_set_archive_view().unwrap(), []);
    team.authority.app().deliver_due(&[], &Addresses::new(), ts("2027-02-01T10:00:00Z")).unwrap();
    assert_eq!(team.bid_manager.app().proven_set_archive_view().unwrap().len(), 2);
}

#[test]
fn fr_96_a_successor_who_joins_later_reads_what_the_holder_before_them_handed_over() {
    let team = Team::enrolled();
    let authority = team.authority.app();
    team.hse_lead.app().save_proven_set_item_view("yard-hse-plan.pdf", "Use the 2025 yard plan").unwrap();
    team.hse_lead.app().hand_over_proven_set_view().unwrap();
    authority.proven_set_archive_view().unwrap();

    // The holder's PC leaves the directory, and their successor's joins.
    authority.mark_directory_inactive_view(team.hse_lead.app().device_id()).unwrap();
    let successor = Pc::new(team.root.path(), "successor", id(9), Role::DepartmentLead, &team.workpack_dir, 9);
    let shown = successor.app().this_pc().unwrap();
    let key = id::<kotev_domain::ids::KeyId>(9).to_string();
    authority
        .add_directory_device_view(&shown.public_keys, Some(&key), None, "department_lead", &shown.fingerprint_code)
        .unwrap();
    let directory = authority.sign_directory_view().unwrap().signed;
    successor.app().pin_authority(&directory, &authority.fingerprint_code().unwrap()).unwrap();
    // The Authority's PC sealed it again when it signed a list that has the successor.
    let archive = successor.app().proven_set_archive_view().unwrap();
    assert_eq!(archive[0].items[0].note, "Use the 2025 yard plan");
}

/// The Authority can take a PC off the list right after its holder handed over, before any pass has read the file. Once
/// it is off the list, nobody opens what it signed.
#[test]
fn fr_96_what_a_holder_handed_over_a_minute_before_they_left_is_kept() {
    let left = |leave: &dyn Fn(&Team, &str)| {
        let team = Team::enrolled();
        team.hse_lead.app().save_proven_set_item_view("yard-hse-plan.pdf", "Use the 2025 yard plan").unwrap();
        team.hse_lead.app().hand_over_proven_set_view().unwrap();
        leave(&team, &team.hse_lead.key_id.to_string());
        let archive = team.authority.app().proven_set_archive_view().unwrap();
        archive.iter().flat_map(|handover| &handover.items).map(|item| item.note.clone()).collect::<Vec<_>>()
    };
    let kept = ["Use the 2025 yard plan"];
    let authority = |team: &Team| team.authority.app_arc();
    assert_eq!(
        left(&|team, _| {
            authority(team).mark_directory_inactive_view(team.hse_lead.app().device_id()).unwrap();
        }),
        kept,
        "marked inactive"
    );
    assert_eq!(
        left(&|team, key| {
            authority(team).revoke_key_view(key).unwrap();
        }),
        kept,
        "revoked"
    );
    assert_eq!(
        left(&|team, key| {
            let new_pc = Pc::new(team.root.path(), "new-pc", id(9), Role::DepartmentLead, &team.workpack_dir, 9);
            let shown = new_pc.app().this_pc().unwrap();
            authority(team)
                .add_directory_device_view(
                    &shown.public_keys,
                    Some(key),
                    None,
                    "department_lead",
                    &shown.fingerprint_code,
                )
                .unwrap();
        }),
        kept,
        "another PC for the same key"
    );
}

#[test]
fn fr_17_a_local_mbox_archive_returns_the_matching_subject() {
    let team = Team::enrolled();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("bids.mbox");
    fs::write(
        &path,
        "From bidder@example.test\nSubject: Pipeline IT clarifications\n\nPlease confirm the ISO 14001 annex.\n",
    )
    .unwrap();
    let hits = team.authority.app().search_mail_archive_view(&path, "ISO 14001").unwrap();
    assert_eq!(hits.len(), 1);
    assert!(hits[0].subject.as_deref().is_some_and(|s| s.contains("Pipeline IT")));
}

#[test]
fn fr_17_a_local_pst_archive_returns_the_matching_subject() {
    let team = Team::enrolled();
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/pstsdk-test_unicode.pst");
    let hits = team.authority.app().search_mail_archive_view(&path, "Terry Mahaffey").unwrap();
    assert_ne!(hits.len(), 0, "{hits:?}");
    assert!(hits.iter().any(|hit| matches!(hit.subject.as_deref(), Some("Test" | "Post"))), "{hits:?}");
    let missed = team.authority.app().search_mail_archive_view(&path, "invented-zephyr-claim").unwrap();
    assert_eq!(missed.len(), 0, "{missed:?}");
}

#[test]
fn fr_17_a_pst_with_only_a_compressed_rtf_body_returns_the_matching_subject() {
    let team = Team::enrolled();
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/rtf-only.pst");
    let hits = team.authority.app().search_mail_archive_view(&path, "zephyr-rtf-only-token").unwrap();
    assert_eq!(hits.len(), 1, "{hits:?}");
    assert_eq!(hits[0].subject.as_deref(), Some("RTF only note"));
    let missed = team.authority.app().search_mail_archive_view(&path, "invented-zephyr-claim").unwrap();
    assert_eq!(missed.len(), 0, "{missed:?}");
}

#[test]
fn fr_17_a_damaged_pst_archive_is_unavailable() {
    let team = Team::enrolled();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("damaged.pst");
    let fixture = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/pstsdk-test_unicode.pst");
    let bytes = fs::read(&fixture).unwrap();
    fs::write(&path, &bytes[..64]).unwrap();
    let err = team.authority.app().search_mail_archive_view(&path, "Terry Mahaffey").unwrap_err();
    assert_eq!(err.code, kotev_desktop::ErrorCode::Unavailable);
}

#[test]
fn uc_03_indexing_pauses_while_the_user_was_recently_active() {
    let team = Team::enrolled();
    team.authority.app().ensure_unlocked().unwrap();
    assert!(team.authority.app().user_recently_active());
    team.authority.set_clock(kotev_testkit::fixtures::ts("2027-02-01T08:00:31Z"));
    assert!(!team.authority.app().user_recently_active());
}

#[test]
fn g_40_reference_library_v1_signs_verifies_installs_and_answers_en_and_fr_searches() {
    use kotev_licensing::{Library, LibraryNotice, LibrarySource, sign_library, sign_library_notice};

    #[derive(serde::Deserialize)]
    struct ManifestEntry {
        file: String,
        name: String,
        licence: String,
        redistribution: String,
        jurisdiction: Option<String>,
        effective_date: Option<String>,
    }

    let corpus = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../reference-library/v1");
    let entries: Vec<ManifestEntry> =
        serde_json::from_str(&fs::read_to_string(corpus.join("sources.json")).unwrap()).unwrap();
    assert_eq!(entries.len(), 6);
    let sources: Vec<_> = entries
        .into_iter()
        .map(|entry| LibrarySource {
            name: entry.name,
            licence: entry.licence,
            redistribution: entry.redistribution,
            jurisdiction: entry.jurisdiction,
            effective_date: entry.effective_date.map(|day| day.parse().unwrap()),
            text: fs::read_to_string(corpus.join(entry.file)).unwrap(),
        })
        .collect();
    let signing = SigningKey::generate(&SeededEntropy::new(140)).unwrap();
    let vendor = signing.verifying_key();
    let lib = Library { version: 1, sources };
    let lib_bytes = sign_library(&lib, &signing).unwrap();
    let notice = LibraryNotice::for_signed_library(&lib, &lib_bytes, "2026-12-31".parse().unwrap()).unwrap();
    let notice_bytes = sign_library_notice(&notice, &signing).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let lib_path = dir.path().join("reference-library-v1.library");
    fs::write(&lib_path, &lib_bytes).unwrap();

    let team = Team::enrolled();
    let wp = open_tender(&team);
    let lead = team.hse_lead.app();
    lead.record_library_notice_view(&notice_bytes, &vendor).unwrap();
    let before = lead.installed_library_for_vendor_view(Some(&vendor)).unwrap();
    assert_eq!(before.newer_available.as_ref().map(|n| n.version), Some(1));

    let installed = lead.install_library_file_view(&lib_path, &vendor).unwrap();
    assert_eq!((installed.version, installed.sources.len(), installed.newer_available), (1, 6, None));
    let en_hits = lead.heritage_search(wp, "hazardous").unwrap();
    assert!(!en_hits.library.is_empty(), "English OSHA search should return library passages");
    assert!(en_hits.hits.is_empty(), "library passages must never enter own-record hits");
    let fr_hits = lead.heritage_search(wp, "attribution du marché").unwrap();
    assert!(
        fr_hits.library.iter().any(|hit| hit.source.name.contains("2014/24/UE")),
        "French search should return the EU Directive 2014/24/UE passage"
    );
    assert_eq!(fr_hits.hits, [] as [kotev_desktop::views::HeritageHitView; 0]);
    assert_eq!(team.authority.app().installed_library_view().unwrap().version, 0, "library stays local to each PC");
}

#[test]
fn g_40_a_pc_says_when_a_newer_signed_library_exists_and_clears_once_installed() {
    use std::io::{Read as _, Write as _};
    use std::net::TcpListener;
    use std::sync::{Arc, Mutex};

    use kotev_licensing::{Library, LibraryNotice, sign_library, sign_library_notice};

    let signing = SigningKey::generate(&SeededEntropy::new(141)).unwrap();
    let vendor = signing.verifying_key();
    let other_vendor = SigningKey::generate(&SeededEntropy::new(142)).unwrap().verifying_key();
    let dir = tempfile::tempdir().unwrap();

    let mk = |version: u32, text: &str| {
        let lib = Library { version, sources: vec![library_source("Procurement Act", Some("Nigeria"), text)] };
        let lib_bytes = sign_library(&lib, &signing).unwrap();
        let notice = LibraryNotice::for_signed_library(&lib, &lib_bytes, "2026-12-31".parse().unwrap()).unwrap();
        let notice_bytes = sign_library_notice(&notice, &signing).unwrap();
        let path = dir.path().join(format!("lib-v{version}.library"));
        fs::write(&path, &lib_bytes).unwrap();
        (path, notice, notice_bytes)
    };
    let (_, _, n1_bytes) = mk(1, "Version 1 text.");
    let (v2_path, n2, n2_bytes) = mk(2, "Version 2 text.");
    let (_, _, n3_bytes) = mk(3, "Version 3 text.");

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/reference-library-latest.json", listener.local_addr().unwrap());
    let seen_headers = Arc::new(Mutex::new(Vec::<String>::new()));
    let headers_out = seen_headers.clone();
    let body = n2_bytes.clone();
    let server_handle = std::thread::spawn(move || {
        for stream in listener.incoming().flatten().take(1) {
            let mut stream = stream;
            let mut buf = [0u8; 4096];
            let n = stream.read(&mut buf).unwrap_or(0);
            headers_out.lock().unwrap().push(String::from_utf8_lossy(&buf[..n]).into_owned());
            let head = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            let _ = stream.write_all(head.as_bytes());
            let _ = stream.write_all(&body);
        }
    });

    let mut team = Team::enrolled();
    let fetched = team.hse_lead.app().check_library_update_from_url(&url, &vendor).unwrap();
    server_handle.join().unwrap();
    assert_eq!(fetched.version, 0);
    assert_eq!(fetched.newer_available.as_ref().map(|n| n.version), Some(2));
    assert_eq!(fetched.newer_available.as_ref().map(|n| n.library_sha256.as_str()), Some(n2.library_sha256.as_str()));
    let reqs = seen_headers.lock().unwrap();
    assert_eq!(reqs.len(), 1);
    assert!(!reqs[0].to_ascii_lowercase().contains("x-kotev-"), "notice check must send zero device headers");
    drop(reqs);

    team.hse_lead.restart();
    let after_restart = team.hse_lead.app().installed_library_for_vendor_view(Some(&vendor)).unwrap();
    assert_eq!(after_restart.newer_available.as_ref().map(|n| n.version), Some(2));

    assert_eq!(
        team.hse_lead.app().record_library_notice_view(&n2_bytes, &other_vendor).unwrap_err().code,
        ErrorCode::Invalid
    );
    let downgraded = team.hse_lead.app().record_library_notice_view(&n1_bytes, &vendor).unwrap();
    assert_eq!(downgraded.newer_available.as_ref().map(|n| n.version), Some(2));

    let installed = team.hse_lead.app().install_library_file_view(&v2_path, &vendor).unwrap();
    assert_eq!((installed.version, installed.newer_available), (2, None));
    assert_eq!(team.authority.app().installed_library_view().unwrap().version, 0);

    fs::write(team.workpack_dir.join("reference-library-notice.json"), &n3_bytes).unwrap();
    let shared_notice = team.hse_lead.app().installed_library_for_vendor_view(Some(&vendor)).unwrap();
    assert_eq!(shared_notice.newer_available.as_ref().map(|n| n.version), Some(3));
}
