#![allow(clippy::unwrap_used, clippy::expect_used, reason = "a panic in a test is a failed assertion")]
//! Privacy flags and ownership (FR-16, FR-106) and the folder policy (FR-10).

use std::collections::BTreeSet;
use std::path::PathBuf;

use kotev_app::ports::{ParsedDocument, ParsedPage};
use kotev_domain::names::OrganisationNames;
use kotev_domain::tender::PageNo;
use kotev_heritage::{
    DocType, FileNotes, FolderChoices, FolderDecision, Ownership, PrivacyFlag, PrivateFolder, SkipReason,
    chunk_document, decide, ownership, privacy_flags,
};
use kotev_testkit::fixtures::sha;

fn org() -> OrganisationNames {
    OrganisationNames::new(["Delta Pipeline Services", "DPS Ltd"]).unwrap()
}

fn flags(text: &str, doc_type: DocType) -> Vec<PrivacyFlag> {
    privacy_flags(text, doc_type, &org()).into_iter().collect()
}

#[test]
fn fr_16_identity_documents_are_flagged() {
    assert_eq!(flags("Passport No.: A01234567, issued 2022", DocType::Other), [PrivacyFlag::IdentityDocument]);
    assert_eq!(flags("NIN 12345678901", DocType::Other), [PrivacyFlag::IdentityDocument]);
    assert_eq!(flags("P<NGAOKAFOR<<CHIDI<<<<<<<<\nA012345678NGA", DocType::Other), [PrivacyFlag::IdentityDocument]);
    assert_eq!(flags("Annex P<NGA OKAFOR <<CHIDI <<<<<<<<", DocType::Other), [PrivacyFlag::IdentityDocument]);
    let far = format!("P<0.05 in the trial of {} and 3 << 5", "the new valve ".repeat(4));
    assert_eq!(flags(&far, DocType::Other), []);
    assert_eq!(flags("Pipeline inspection passport of the pig launcher", DocType::Other), []);
}

#[test]
fn fr_16_directors_personal_details_need_both_a_director_and_a_personal_detail() {
    assert_eq!(
        flags("Board of Directors: Mr A. Bello, date of birth 1970-02-01, home address 4 Marina", DocType::Other),
        [PrivacyFlag::DirectorPersonalDetails]
    );
    assert_eq!(flags("The Managing Director approved the HSE plan.", DocType::Other), []);
    assert_eq!(flags("Engineer CV. Nationality: Nigerian.", DocType::Cv), []);
    let mut under_a_heading = FileNotes::default();
    under_a_heading.add("Annex C\nOur shareholders\n", "Mr A. Bello, date of birth 1970-02-01", "");
    assert_eq!(under_a_heading.flags(DocType::Other, &org()), [PrivacyFlag::DirectorPersonalDetails].into());
    for before in [
        "Mr A. Bello, director since 2019.",
        "Mr A. Bello is a director of the company.\n",
        "Our directors\nName: A. Bello\n",
    ] {
        let mut in_two_passages = FileNotes::default();
        in_two_passages.add(before, "Date of birth: 1970-02-01", "");
        assert_eq!(
            in_two_passages.flags(DocType::Other, &org()),
            [PrivacyFlag::DirectorPersonalDetails].into(),
            "{before:?}"
        );
    }
}

#[test]
fn fr_16_nda_and_marked_confidential_material_is_flagged_but_a_plain_footer_is_not() {
    assert_eq!(flags("This Non-Disclosure Agreement is made between", DocType::Other), [PrivacyFlag::Confidential]);
    assert_eq!(flags("STRICTLY CONFIDENTIAL - board pack", DocType::Other), [PrivacyFlag::Confidential]);
    assert_eq!(flags("Confidential | Page 3", DocType::Other), []);
}

#[test]
fn fr_16_past_client_material_is_flagged_by_type_and_by_a_notice_that_is_not_ours() {
    assert_eq!(flags("Scope of work for the Okpai pipeline", DocType::Contract), [PrivacyFlag::PastClientMaterial]);
    assert_eq!(flags("Technical proposal", DocType::WinningBid), [PrivacyFlag::PastClientMaterial]);
    assert_eq!(
        flags("© 2021 Shell Petroleum. All rights reserved.", DocType::Other),
        [PrivacyFlag::PastClientMaterial]
    );
    assert_eq!(flags("© 2024 Delta Pipeline Services. All rights reserved.", DocType::MethodStatement), []);
    for theirs in [
        "This document remains the property of Shell Petroleum.",
        "Drawings are property of Shell Petroleum",
        "Strictly private. Property of Shell Petroleum",
        "Confidential and property of Shell Petroleum",
        "Access to the intellectual property of Shell Petroleum",
        "This drawing is the property of third-party licensors",
        "Drawings are property of third-party licensors",
        "Property of Third Street Marine",
        "Property of third-party licensors",
        "The insurer pays for damage to property of third parties. This policy is the property of Shell Petroleum.",
    ] {
        assert_eq!(flags(theirs, DocType::Other), [PrivacyFlag::PastClientMaterial], "{theirs}");
    }
    let insurance =
        "The insurer pays for injury or loss of property of third parties and damage to the property of employees.";
    assert_eq!(flags(insurance, DocType::Certificate), []);
}

/// The store keeps the notes with a file, and the Authority can enter or change the names later.
#[test]
fn fr_16_the_notes_on_a_file_gather_every_passage_and_wait_for_the_names() {
    let mut notes = FileNotes::default();
    for text in ["Scope of work", "Passport No.: A01234567", "STRICTLY CONFIDENTIAL", "© 2021 Shell Petroleum"] {
        notes.add("", text, "");
    }
    let json = serde_json::to_string(&notes).unwrap();
    let kept: FileNotes = serde_json::from_str(&json).unwrap();
    let older = json.replacen("\"rules\":2", "\"rules\":1", 1);
    assert_ne!(older, json);
    assert!(serde_json::from_str::<FileNotes>(&older).is_err(), "other rules made them, so the file is read again");
    let found = |names: &OrganisationNames| kept.flags(DocType::Other, names).into_iter().collect::<Vec<_>>();
    let always = [PrivacyFlag::IdentityDocument, PrivacyFlag::Confidential];
    assert_eq!(found(&OrganisationNames::default()), always, "nobody can tell yet whose the notice is");
    assert_eq!(found(&org()), [always[0], always[1], PrivacyFlag::PastClientMaterial]);
    assert_eq!(found(&OrganisationNames::new(["Shell Petroleum"]).unwrap()), always);
}

/// A passage joins the lines of a paragraph, and a long paragraph is cut into two passages.
#[test]
fn fr_16_a_passport_line_or_a_phrase_is_found_wherever_the_text_was_joined_or_cut() {
    let found = |before: &str, text: &str| {
        let mut notes = FileNotes::default();
        notes.add(before, text, "");
        notes.flags(DocType::Other, &org()).into_iter().collect::<Vec<_>>()
    };
    let joined = "Page 3 of the team list P<NGAOKAFOR<<CHIDI<<<<<<<< A012345678NGA";
    assert_eq!(found("", joined), [PrivacyFlag::IdentityDocument]);
    for before in ["this paper is strictly", "this paper is strictly\n"] {
        assert_eq!(found(before, "confidential and stays here"), [PrivacyFlag::Confidential], "{before:?}");
    }
    assert_eq!(found("Delta Pipeline Services", "© 2021 Shell Petroleum"), [PrivacyFlag::PastClientMaterial]);
    assert_eq!(found("The team. P<NGAOKAFOR", "<<CHIDI<<<<<<<< A012345678NGA"), [PrivacyFlag::IdentityDocument]);
    let far = format!("in the trial of {} and 3 << 5", "the new valve ".repeat(3));
    assert_eq!(found("The trial had P<0.05", &far), []);
}

/// A long paragraph is cut wherever a passage is full, also between a notice and the name of its owner.
#[test]
fn fr_16_a_notice_whose_owner_stands_in_the_next_passage_is_read_to_its_end() {
    let found_under = |heading: &str, text: &str| {
        let page = ParsedPage {
            number: PageNo::MIN,
            text: text.to_owned(),
            heading_path: Vec::new(),
            ocr_used: false,
            ocr_confidence: None,
            page_kind: kotev_app::ports::PageKind::Native,
            blocks: Vec::new(),
        };
        let doc = ParsedDocument { sha256: sha(1), pages: vec![page], margins: String::new(), ocr_provenance: None };
        let passages = chunk_document(&doc);
        let mut notes = FileNotes::default();
        for (at, passage) in passages.iter().enumerate() {
            let cut_off = at.checked_sub(1).map(|at| &passages[at]).filter(|before| before.goes_on);
            let after = passages.get(at + 1).filter(|_| passage.goes_on);
            let before = format!("{heading}\n{}", cut_off.map_or("", |before| &before.text));
            notes.add(&before, &passage.text, after.map_or("", |after| &after.text));
        }
        (passages.len(), notes.flags(DocType::Other, &org()).into_iter().collect::<Vec<_>>())
    };
    let found = |text: &str| found_under("", text);
    let theirs = vec![PrivacyFlag::PastClientMaterial];
    // Wherever the cut falls: in the notice, or before the name.
    for length in 1_176..1_199 {
        let filler = "a".repeat(length);
        assert_eq!(
            found(&format!("{filler}\nAll rights reserved by Delta Pipeline Services")),
            (2, vec![]),
            "{length}"
        );
        assert_eq!(
            found(&format!("{filler}\nAll rights reserved by Shell Petroleum")),
            (2, theirs.clone()),
            "{length}"
        );
        assert_eq!(found(&format!("{filler}\nAll rights reserved")).1, theirs, "{length}: nobody says whose");
    }
    let filled = |notice: &str| format!("{} {notice}", "a".repeat(1_198 - notice.chars().count()));
    for (begun, rest) in [
        ("© 2024", "Delta Pipeline Services"),
        ("Copyright © 2024", "by Delta Pipeline Services"),
        ("This paper is the property of", "the Delta Pipeline Services group"),
        ("It may not be reproduced", "without the consent of Delta Pipeline Services"),
        ("It may not be reproduced without", "the consent of Delta Pipeline Services"),
        (
            "It may not be reproduced in whole or in part without the prior written consent",
            "of Delta Pipeline Services",
        ),
    ] {
        assert_eq!(found(&format!("{} {rest}", filled(begun))), (2, vec![]), "{begun}");
    }
    // Somebody else is the owner, whatever comes next.
    for (begun, rest) in [
        ("© 2024 Shell Petroleum. All rights reserved.", "Delta Pipeline Services has done this work since 1998"),
        ("© 2024 Shell Petroleum. All rights reserved", "by law. Delta Pipeline Services keeps the records"),
        ("© 2024 Shell Petroleum", "Delta Pipeline Services keeps the records"),
        (
            "“It may not be reproduced without",
            "the consent of Shell Petroleum.” Delta Pipeline Services keeps the records",
        ),
        (
            "(It may not be reproduced without",
            "the consent of Shell Petroleum.) Delta Pipeline Services keeps the records",
        ),
        ("Shell Petroleum. All rights reserved", "Delta Pipeline Services keeps the records"),
        ("All rights reserved by", "Shell Petroleum. Delta Pipeline Services keeps the records"),
        ("© 2024 Shell Petroleum, for the work that was done at the yard in Warri with the", "Delta Pipeline Services"),
        (
            "It may not be reproduced without",
            "the consent of Shell Petroleum. Delta Pipeline Services keeps the records",
        ),
        ("© 2024 Shell Petroleum. It may not be reproduced without", "the consent of Delta Pipeline Services"),
        // The sentence is over, and it names nobody.
        ("It may not be reproduced without prior written permission.", "Delta Pipeline Services keeps the records"),
        ("“It may not be reproduced in any form.”", "Delta Pipeline Services keeps the records"),
        ("It may not be reproduced", "in any form. Delta Pipeline Services keeps the records"),
        ("It may not be reproduced", "without written consent; Delta Pipeline Services keeps the records"),
        ("All rights", "reserved by Shell Petroleum. Delta Pipeline Services keeps the records"),
    ] {
        assert_eq!(found(&format!("{} {rest}", filled(begun))), (2, theirs.clone()), "{begun}");
    }
    // The next passage is a paragraph of its own, and a heading is no part of the notice below it.
    let next_paragraph = format!("{}\n\nDelta Pipeline Services prepared this method.", filled("© 2024"));
    assert_eq!(found(&next_paragraph), (2, theirs.clone()));
    for (begun, rest) in [("All rights", "reserved by Shell Petroleum"), ("All rights reserved by", "Shell Petroleum")]
    {
        let text = format!("{} {rest}", filled(begun));
        assert_eq!(found_under("Delta Pipeline Services", &text), (2, theirs.clone()), "{begun}");
    }
}

/// The page number makes each notice another one, and a number can be part of the name.
#[test]
fn fr_16_a_notice_of_our_own_on_each_page_is_ours_whatever_numbers_it_holds() {
    let found = |own: &str, notice: &dyn Fn(u32) -> String| {
        let mut notes = FileNotes::default();
        (1..=200).for_each(|page| notes.add("", &notice(page), ""));
        notes.flags(DocType::Other, &OrganisationNames::new([own]).unwrap()).into_iter().collect::<Vec<_>>()
    };
    assert_eq!(found("DPS Ltd", &|page| format!("© 2024 DPS Ltd, page {page}")), []);
    assert_eq!(found("Sector 7 Energy", &|page| format!("© 2026 Sector 7 Energy Ltd, page {page}")), []);
    let one_of_others = |page| format!("© Sector {} Energy", if page == 150 { 9 } else { 7 });
    assert_eq!(found("Sector 7 Energy", &one_of_others), [PrivacyFlag::PastClientMaterial]);
}

/// Nobody looks through more notices than a person ever writes, so such a file may hide one of somebody else.
#[test]
fn fr_16_a_file_with_more_notices_than_anybody_looked_at_counts_as_one_of_others() {
    let mut notes = FileNotes::default();
    (0..5_000).for_each(|n| notes.add("", &format!("© DPS Ltd, notice number {n}"), ""));
    let flags = notes.flags(DocType::Other, &OrganisationNames::new(["DPS Ltd"]).unwrap());
    assert!(flags.contains(&PrivacyFlag::PastClientMaterial));
}

/// "All rights" ends one passage and "reserved by" begins the next.
#[test]
fn fr_16_a_notice_that_was_cut_in_two_is_found_once() {
    let found = |before: &str, text: &str| {
        let mut notes = FileNotes::default();
        notes.add("", before, "");
        notes.add(before, text, "");
        notes.flags(DocType::Other, &org()).into_iter().collect::<Vec<_>>()
    };
    let theirs = [PrivacyFlag::PastClientMaterial];
    assert_eq!(found("The method statement. All rights", "reserved by Shell Petroleum"), theirs);
    assert_eq!(found("Shell Petroleum. All rights", "reserved. Hot work"), theirs);
    assert_eq!(found("The method statement. All rights", "reserved by Delta Pipeline Services"), []);
    assert_eq!(found("© 2024 Delta Pipeline Services. All rights reserved.", "Hot work permits"), []);
}

/// A passage about a certificate or a contract does not make its file one, so only the name of the file counts.
#[test]
fn fr_13_the_name_of_a_file_states_whether_it_is_a_certificate_or_a_contract() {
    for (name, doc_type) in [
        ("ISO-45001-2024-Certificate.pdf", DocType::Certificate),
        ("Attestation_fiscale 2024.pdf", DocType::Certificate),
        ("NNPC Contract 2021.docx", DocType::Contract),
        ("contrat-cadre.pdf", DocType::Contract),
        ("Subcontractor list.xlsx", DocType::Other),
        ("Certification procedure.docx", DocType::Other),
        ("method statement.md", DocType::Other),
    ] {
        assert_eq!(DocType::named_by(name), doc_type, "{name}");
    }
}

#[test]
fn fr_106_a_document_naming_the_organisation_is_ours() {
    assert_eq!(ownership("Prepared by DPS Ltd for NNPC", &org()), Ownership::Ours);
    assert_eq!(ownership("delta pipeline services - method statement", &org()), Ownership::Ours);
    assert_eq!(ownership("Saipem method statement", &org()), Ownership::NotOurs);
    assert_eq!(
        ownership("Prepared by DPS Ltd", &OrganisationNames::default()),
        Ownership::Unknown,
        "nobody entered a name, so nobody can tell"
    );
}

/// These tests spell paths the Unix way. On Windows a path is absolute only with a drive.
fn host(path: &str) -> PathBuf {
    if cfg!(windows) && path.starts_with('/') { PathBuf::from(format!("C:{path}")) } else { PathBuf::from(path) }
}

fn choices(selected: &[&str], excluded: &[&str]) -> FolderChoices {
    let mut choices = FolderChoices::default();
    for folder in selected {
        choices.select(host(folder));
    }
    for folder in excluded {
        choices.exclude(host(folder));
    }
    choices
}

fn decision(path: &str, choices: &FolderChoices) -> FolderDecision {
    decide(&host(path), choices)
}

#[cfg(windows)]
#[test]
fn fr_10_on_windows_a_drive_or_share_is_the_same_however_the_path_spells_it() {
    use std::path::Path;

    let excluded = FolderDecision::Skip(SkipReason::UserExcluded);
    let picked = choices(&[r"C:\Users\Ada\Documents"], &[r"C:\Users\Ada\Documents\HR"]);
    for path in [
        r"C:\Users\Ada\Documents\HR\salaries.xlsx",
        r"c:\users\ada\documents\hr\salaries.xlsx",
        r"C:/Users/Ada/Documents/HR/salaries.xlsx",
        r"\\?\C:\Users\Ada\Documents\HR\salaries.xlsx",
        r"\\?\C:\Users\Ada\Documents\HR.\salaries.xlsx",
    ] {
        assert_eq!(decide(Path::new(path), &picked), excluded, "{path}");
    }
    assert_eq!(decide(Path::new(r"\\?\C:\Users\Ada\Documents\Tenders\bid.pdf"), &picked), FolderDecision::Scan);
    assert_eq!(
        decide(Path::new(r"D:\Users\Ada\Documents\HR\salaries.xlsx"), &picked),
        FolderDecision::Skip(SkipReason::NotSelected)
    );
    assert_eq!(
        decide(Path::new(r"C:Users\Ada\Documents\bid.pdf"), &picked),
        FolderDecision::Skip(SkipReason::NotCanonical),
        "a drive with no root is relative to that drive's current folder"
    );

    let share = choices(&[r"\\fileserver\bids"], &[r"\\fileserver\bids\HR"]);
    assert_eq!(decide(Path::new(r"\\?\UNC\FileServer\Bids\hr\salaries.xlsx"), &share), excluded);
    assert_eq!(decide(Path::new(r"\\fileserver\bids\2027\bid.pdf"), &share), FolderDecision::Scan);
    assert_eq!(
        decide(Path::new(r"\\otherserver\bids\2027\bid.pdf"), &share),
        FolderDecision::Skip(SkipReason::NotSelected)
    );
}

#[test]
fn fr_10_nothing_is_scanned_until_the_user_selects_a_folder() {
    let none = FolderChoices::default();
    assert_eq!(decision("/home/ada/Documents/bid.pdf", &none), FolderDecision::Skip(SkipReason::NotSelected));
    assert_eq!(decision("/", &none), FolderDecision::Skip(SkipReason::NotSelected));
}

#[test]
fn fr_10_selected_folders_are_scanned_and_nothing_outside_them() {
    let picked = choices(&["/home/ada/Documents/Tenders"], &[]);
    assert_eq!(decision("/home/ada/Documents/Tenders/2024/bid.pdf", &picked), FolderDecision::Scan);
    assert_eq!(decision("/home/ada/Documents/Other/bid.pdf", &picked), FolderDecision::Skip(SkipReason::NotSelected));
    assert_eq!(
        decision("/home/ada/Documents/TendersOld/bid.pdf", &picked),
        FolderDecision::Skip(SkipReason::NotSelected)
    );
}

#[test]
fn fr_10_personal_family_and_banking_folders_are_skipped_by_default() {
    let picked = choices(&["/home/ada"], &[]);
    for (path, kind) in [
        ("/home/ada/Personal/cv.pdf", PrivateFolder::Personal),
        ("/home/ada/Documents/my_banking_2024/statement.pdf", PrivateFolder::Banking),
        ("/home/ada/Bank Statements", PrivateFolder::Banking),
        ("/home/ada/Pictures/Family-Photos/x.jpg", PrivateFolder::Family),
    ] {
        assert_eq!(decision(path, &picked), FolderDecision::Skip(SkipReason::DefaultExcluded(kind)), "{path}");
    }
    for kept in ["/home/ada/HSE/Personal Protective Equipment/ppe.pdf", "/home/ada/Finance/Bank Guarantees/bond.pdf"] {
        assert_eq!(decision(kept, &picked), FolderDecision::Scan, "{kept}");
    }
}

#[test]
fn fr_10_the_deepest_choice_decides_and_an_exclusion_wins_a_tie() {
    let picked =
        choices(&["/home/ada", "/home/ada/Personal/Old Tenders"], &["/home/ada/Downloads", "/home/ada/Shared"]);
    assert_eq!(decision("/home/ada/Personal/Old Tenders/bid.pdf", &picked), FolderDecision::Scan);
    assert_eq!(decision("/home/ada/Downloads/bid.pdf", &picked), FolderDecision::Skip(SkipReason::UserExcluded));
    let tie = choices(&["/home/ada/Shared"], &["/home/ada/Shared"]);
    assert_eq!(decision("/home/ada/Shared/x.pdf", &tie), FolderDecision::Skip(SkipReason::UserExcluded));
}

#[test]
fn fr_10_a_path_that_is_relative_or_climbs_out_is_refused() {
    let picked = choices(&["/home/ada/Tenders"], &[]);
    assert_eq!(decision("/home/ada/Tenders/../Banking/x.pdf", &picked), FolderDecision::Skip(SkipReason::NotCanonical));
    assert_eq!(decision("Tenders/x.pdf", &picked), FolderDecision::Skip(SkipReason::NotCanonical));
}

#[test]
fn c_19_folder_choices_never_print_a_path() {
    let picked = choices(&["/home/ada/Tenders"], &["/home/ada/Banking"]);
    let shown = format!("{picked:?} {:?}", decision("/home/ada/Banking/x", &picked));
    assert!(!shown.contains("ada") && !shown.contains('/'), "{shown}");
    assert_eq!(shown, "FolderChoices { selected: 1, excluded: 1 } Skip(UserExcluded)");
}

#[test]
fn fr_16_flags_combine() {
    let all = privacy_flags("NDA. Directors: date of birth 1970. Passport number 1", DocType::Contract, &org());
    assert_eq!(
        all,
        BTreeSet::from([
            PrivacyFlag::IdentityDocument,
            PrivacyFlag::DirectorPersonalDetails,
            PrivacyFlag::Confidential,
            PrivacyFlag::PastClientMaterial
        ])
    );
}

#[test]
fn fr_10_an_exclusion_holds_whatever_the_case_or_unicode_form_of_the_path() {
    let picked = choices(&["/home/ada/Documents"], &["/home/ada/Documents/HR", "/home/ada/Documents/Réunions"]);
    for path in [
        "/home/ada/Documents/hr/salaries.xlsx",
        "/home/ada/Documents/Hr/salaries.xlsx",
        "/home/ada/documents/HR/salaries.xlsx",
        "/home/ada/Documents/re\u{301}unions/minutes.docx",
        "/home/ada/Documents/RÉUNIONS/minutes.docx",
    ] {
        assert_eq!(decision(path, &picked), FolderDecision::Skip(SkipReason::UserExcluded), "{path}");
    }
    assert_eq!(decision("/HOME/ADA/documents/Tenders/bid.pdf", &picked), FolderDecision::Scan);
    assert_eq!(decision("/home/ada/Documents/HRM Tenders/bid.pdf", &picked), FolderDecision::Scan);
}

#[test]
fn fr_10_a_folder_whose_name_looks_personal_is_skipped_until_the_user_selects_it() {
    let picked = choices(&["/home/ada/Documents"], &[]);
    for (folder, kind) in [
        ("Personal Stuff", PrivateFolder::Personal),
        ("Private_Ngozi", PrivateFolder::Personal),
        ("Scans - Personal", PrivateFolder::Personal),
        ("PersonalFiles", PrivateFolder::Personal),
        ("Bank Statements Zenith", PrivateFolder::Banking),
        ("Old bank statements", PrivateFolder::Banking),
        ("MyBankingDocs", PrivateFolder::Banking),
        ("PAYSLIPS", PrivateFolder::Banking),
        ("Family Holiday 2023", PrivateFolder::Family),
        ("Ada family pics", PrivateFolder::Family),
    ] {
        let path = format!("/home/ada/Documents/{folder}/a.pdf");
        assert_eq!(decision(&path, &picked), FolderDecision::Skip(SkipReason::DefaultExcluded(kind)), "{folder}");
    }
    for work in [
        "Personal Protective Equipment",
        "PPE - Personal Protective Equipment",
        "Bank Guarantees",
        "Bid Bonds and Bank Guarantee Forms",
        "Bank Reference Letters",
        "Personnel CVs",
    ] {
        assert_eq!(decision(&format!("/home/ada/Documents/{work}/a.pdf"), &picked), FolderDecision::Scan, "{work}");
    }
    let included = choices(&["/home/ada/Documents", "/home/ada/Documents/Bank Statements Zenith"], &[]);
    assert_eq!(decision("/home/ada/Documents/Bank Statements Zenith/2026.pdf", &included), FolderDecision::Scan);
}

#[test]
fn fr_16_common_spellings_of_nda_and_confidential_markings_are_flagged() {
    for text in [
        "MUTUAL NONDISCLOSURE AGREEMENT between the parties",
        "Private and Confidential: minutes of the board",
        "PRIVATE & CONFIDENTIAL",
    ] {
        assert_eq!(flags(text, DocType::Other), [PrivacyFlag::Confidential], "{text}");
    }
}

#[test]
fn fr_16_common_spellings_of_identity_documents_are_flagged() {
    for text in ["Drivers License: KJA-123", "Driving License No. 44", "Driver License", "DRIVER'S LICENSE"] {
        assert_eq!(flags(text, DocType::Other), [PrivacyFlag::IdentityDocument], "{text}");
    }
}

#[test]
fn fr_16_a_directors_date_of_birth_written_short_is_flagged() {
    for text in ["Director: N. Eze. D.O.B. 12/05/1968", "Shareholder register. DOB: 1971", "Directors - d.o.b 1975"] {
        assert_eq!(flags(text, DocType::Other), [PrivacyFlag::DirectorPersonalDetails], "{text}");
    }
}
