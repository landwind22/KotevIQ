#![allow(clippy::unwrap_used, clippy::expect_used, reason = "a panic in a test is a failed assertion")]
//! Privacy flags and ownership (FR-16, FR-106) and the folder policy (FR-10).

use std::collections::BTreeSet;
use std::path::PathBuf;

use kotev_domain::names::OrganisationNames;
use kotev_heritage::{
    DocType, FolderChoices, FolderDecision, Ownership, PrivacyFlag, PrivateFolder, SkipReason, decide, ownership,
    privacy_flags,
};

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
