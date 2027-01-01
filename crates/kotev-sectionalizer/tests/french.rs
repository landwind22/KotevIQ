use std::num::NonZeroU32;

use kotev_app::ports::{ParsedDocument, ParsedPage};
use kotev_domain::org::Department;
use kotev_domain::tender::{RequirementKind, Sha256Hex};
use kotev_sectionalizer::candidates::{Strength, StripReason, scan, scan_addendum};
use kotev_sectionalizer::routing::{Top, route};

#[expect(clippy::unwrap_used, reason = "test helper")]
fn page(number: u32, text: &str) -> ParsedPage {
    ParsedPage {
        number: NonZeroU32::new(number).unwrap(),
        text: text.to_owned(),
        heading_path: Vec::new(),
        ocr_used: false,
        ocr_confidence: None,
        page_kind: kotev_app::ports::PageKind::Native,
        blocks: Vec::new(),
    }
}

#[expect(clippy::unwrap_used, reason = "test helper")]
fn doc(pages: Vec<ParsedPage>) -> ParsedDocument {
    ParsedDocument {
        sha256: Sha256Hex::parse(&"0".repeat(64)).unwrap(),
        pages,
        margins: String::new(),
        ocr_provenance: None,
    }
}

#[test]
fn fr_02_and_fr_41_french_obligations_gates_and_boilerplate_are_extracted_accurately() {
    let text = "\
Page 1 sur 5

4.1 Le soumissionnaire doit détenir un certificat ISO 9001 en cours de validité.

4.2 Le soumissionnaire devra fournir un plan hygiène, sécurité et environnement (HSE) avant le démarrage.

4.3 Une offre non accompagnée d’une garantie de soumission sera rejetée comme non conforme.

4.4 Le soumissionnaire devrait proposer un calendrier optimisé de mobilisation.

4.5 Le maître d’ouvrage se réserve le droit d’annuler la procédure sans avoir à motiver sa décision.

4.6 Les offres devront être remises sous pli fermé en trois exemplaires en langue française.
";
    let scanned = scan(&doc(vec![page(1, text)]));
    assert_eq!(scanned.candidates.len(), 5, "unexpected candidates: {:#?}", scanned.candidates);

    let by_clause = |c: &str| scanned.candidates.iter().find(|item| item.clause_ref.as_deref() == Some(c)).unwrap();
    assert_eq!(by_clause("4.1").strength, Strength::Mandatory);
    assert_eq!(by_clause("4.2").strength, Strength::Mandatory);
    assert_eq!(by_clause("4.3").strength, Strength::Disqualifying);
    assert_eq!(by_clause("4.4").strength, Strength::Optional);
    assert_eq!(by_clause("4.6").kind, RequirementKind::FormatRule);

    assert!(scanned.stripped.iter().any(|s| s.reason == StripReason::PageFurniture));
    assert!(scanned.stripped.iter().any(|s| s.reason == StripReason::BuyerDiscretion));
}

#[test]
fn fr_02_french_checklist_marks_obligatoire_and_facultatif_without_confusing_o() {
    let text = "\
Pièces à fournir
Veuillez fournir les pièces suivantes avec votre offre :
N°  Désignation                                  Statut        Observations
1   Attestation fiscale en cours de validité     Obligatoire   -
2   Mémoire technique et méthodologie            O             -
3   Références de projets similaires             Facultatif    Le cas échéant
4   Certificat ISO 14001                         F             Si disponible
";
    let scanned = scan(&doc(vec![page(1, text)]));
    assert_eq!(scanned.candidates.len(), 4, "unexpected candidates: {:#?}", scanned.candidates);
    assert_eq!(scanned.candidates[0].strength, Strength::Mandatory);
    assert_eq!(scanned.candidates[1].strength, Strength::Mandatory, "bare O in French checklist is not optional");
    assert_eq!(scanned.candidates[2].strength, Strength::Optional);
    assert_eq!(scanned.candidates[2].condition.as_deref(), Some("Le cas échéant"));
    assert_eq!(scanned.candidates[3].strength, Strength::Optional);
}

#[test]
fn fr_06_french_addendum_detects_deletion_and_replacement_instructions() {
    let text = "\
1. L’article 3.2 est supprimé.

2. L’article 4.1 est remplacé par : Le soumissionnaire doit soumettre une garantie bancaire de 10 %.
";
    let scanned = scan_addendum(&doc(vec![page(1, text)]));
    assert_eq!(scanned.deletions.len(), 1);
    assert_eq!(scanned.deletions[0].clause_ref, "3.2");
    assert_eq!(scanned.amendments.len(), 1);
    assert_eq!(scanned.amendments[0].clause_ref, "4.1");
    assert_eq!(scanned.candidates.len(), 1);
    assert_eq!(scanned.candidates[0].clause_ref.as_deref(), Some("4.1"));
}

#[test]
fn fr_03_french_clauses_route_to_all_five_departments() {
    for (clause, expected) in [
        ("Le plan qualité et les essais de contrôle doivent respecter la norme ISO 9001.", Department::QaQc),
        ("Le plan hygiène, sécurité et environnement couvrira la gestion des déchets et des EPI.", Department::Hse),
        ("Le bordereau des prix et le chiffre d’affaires des bilans audités seront en euros.", Department::Finance),
        (
            "La méthodologie d’exécution, les plans de conception et le matériel de travaux seront joints.",
            Department::CoreTechnical,
        ),
        (
            "Le registre de commerce, la procuration du mandataire et le contenu local sont requis.",
            Department::LegalHrNationalContent,
        ),
    ] {
        assert_eq!(route(clause).top(), Top::Unique(expected), "failed routing for: {clause}");
    }
}

#[test]
fn fr_02_bilingual_parity_matches_equivalent_english_and_french_tenders() {
    let en = "\
1.1 The bidder shall submit a valid ISO 9001 certificate.
1.2 The bidder shall provide an HSE safety plan.
1.3 Any bid without a bid security shall be rejected as non-responsive.
1.4 The bidder should include a value engineering proposal.
1.5 The employer reserves the right to cancel the tender without assigning any reason.
";
    let fr = "\
1.1 Le soumissionnaire doit soumettre un certificat ISO 9001 en cours de validité.
1.2 Le soumissionnaire devra fournir un plan de sécurité HSE.
1.3 Toute offre sans garantie de soumission sera rejetée comme non conforme.
1.4 Le soumissionnaire devrait inclure une proposition d’optimisation technique.
1.5 Le maître d’ouvrage se réserve le droit d’annuler l’appel d’offres sans avoir à motiver sa décision.
";
    let en_scan = scan(&doc(vec![page(1, en)]));
    let fr_scan = scan(&doc(vec![page(1, fr)]));
    assert_eq!(fr_scan.candidates.len(), en_scan.candidates.len());
    let strengths =
        |s: &kotev_sectionalizer::candidates::Scan| s.candidates.iter().map(|c| c.strength).collect::<Vec<_>>();
    assert_eq!(strengths(&fr_scan), strengths(&en_scan));
    assert_eq!(fr_scan.stripped.len(), en_scan.stripped.len());
}

#[test]
fn fr_02_french_garantie_checklist_row_is_not_dropped_as_spec_header() {
    let text = "\
Pièces à fournir
N°  Désignation               Statut
1   Garantie de soumission    Obligatoire
2   Garantie bancaire 50 EUR  O
";
    let scanned = scan(&doc(vec![page(1, text)]));
    assert_eq!(scanned.candidates.len(), 2, "unexpected candidates: {:#?}", scanned.candidates);
    assert_eq!(scanned.candidates[0].strength, Strength::Mandatory);
    assert_eq!(scanned.candidates[1].strength, Strength::Mandatory);
}

#[test]
fn fr_02_english_hyphenated_non_and_optional_cell_stay_optional() {
    let text = "\
3.1 The Bidder shall submit the following documents:

Item  Document                    Mandatory (M) / Optional (O)
1     Non-disclosure agreement    O
2     Example work pack           Optional
3     Tax clearance certificate   M
";
    let scanned = scan(&doc(vec![page(1, text)]));
    assert_eq!(scanned.candidates.len(), 3, "unexpected candidates: {:#?}", scanned.candidates);
    assert_eq!(scanned.candidates[0].strength, Strength::Optional);
    assert_eq!(scanned.candidates[1].strength, Strength::Optional);
    assert_eq!(scanned.candidates[2].strength, Strength::Mandatory);

    let obs_and_f = "\
Returnable Documents
Item  Document         Status  Observations
1     Company profile  O       -
2     Form Annex F    F       -
";
    let scanned2 = scan(&doc(vec![page(1, obs_and_f)]));
    assert_eq!(scanned2.candidates.len(), 2, "unexpected candidates: {:#?}", scanned2.candidates);
    assert_eq!(scanned2.candidates[0].strength, Strength::Optional, "Observations must not trigger French O");
    assert_eq!(scanned2.candidates[1].strength, Strength::Mandatory, "English F must not mean Facultatif");
}

#[test]
fn fr_02_bilingual_page_isolates_tables_and_multipage_french_checklist_keeps_o_mandatory() {
    let bilingual = "\
Le soumissionnaire doit fournir les pièces suivantes :

N°  Désignation                       Statut
1   Attestation fiscale               O

4.1 The Bidder shall submit the following documents:

Item  Document                        Status
1     Company brochure                O
";
    let scanned = scan(&doc(vec![page(1, bilingual)]));
    assert_eq!(scanned.candidates.len(), 2, "unexpected candidates: {:#?}", scanned.candidates);
    assert_eq!(scanned.candidates[0].strength, Strength::Mandatory, "French O must be Mandatory");
    assert_eq!(scanned.candidates[1].strength, Strength::Optional, "English O must remain Optional");

    let mut page1 = page(
        1,
        "\
Pièces à fournir
N°  Désignation                       Statut
1   Attestation fiscale               Obligatoire
",
    );
    page1.heading_path = vec!["Pièces à fournir".to_owned()];
    let mut page2 = page(2, "2   Plan qualité ISO 9001             O\n");
    page2.heading_path = vec!["Pièces à fournir".to_owned()];
    let multi = scan(&doc(vec![page1, page2]));
    assert_eq!(multi.candidates.len(), 2, "unexpected candidates: {:#?}", multi.candidates);
    assert_eq!(multi.candidates[0].strength, Strength::Mandatory);
    assert_eq!(multi.candidates[1].strength, Strength::Mandatory);
}

#[test]
fn fr_02_checkmark_checklist_row_is_kept_and_dotted_fill_in_row_is_skipped() {
    let text = "\
Returnable Documents
Item  Document                        Status
1     Certificate of Incorporation    ✓
2     Bid Bond                        —
Bid Security                          ________
G.l   ............................    ............
";
    let scanned = scan(&doc(vec![page(1, text)]));
    assert_eq!(scanned.candidates.len(), 3, "unexpected candidates: {:#?}", scanned.candidates);
    assert!(scanned.candidates[0].quote.contains("Certificate of Incorporation"));
    assert!(scanned.candidates[1].quote.contains("Bid Bond"));
    assert!(scanned.candidates[2].quote.contains("Bid Security"));
}

#[test]
fn fr_06_french_addendum_handles_plurals_external_refs_and_lot_headings() {
    let text = "\
1. Les articles 3.2 et 3.3 sont supprimés.

2. L’article 4.1 des Conditions Générales est supprimé.

3. L’article 4.2 d’annexe B est supprimé.

Lot 2 devra inclure un plan de mobilisation.
";
    let scanned = scan_addendum(&doc(vec![page(1, text)]));
    let deleted: Vec<&str> = scanned.deletions.iter().map(|d| d.clause_ref.as_str()).collect();
    assert_eq!(deleted, vec!["3.2", "3.3"]);
    assert_eq!(scanned.candidates.len(), 1);
    assert_eq!(scanned.candidates[0].clause_ref, None);
}

#[test]
fn fr_02_french_row_condition_with_apostrophe_is_extracted() {
    let text = "\
Pièces à fournir
N°  Désignation               Statut       Observations
1   Plan de sous-traitance    Facultatif   S’il y a lieu
";
    let scanned = scan(&doc(vec![page(1, text)]));
    assert_eq!(scanned.candidates.len(), 1);
    assert_eq!(scanned.candidates[0].strength, Strength::Optional);
    assert_eq!(scanned.candidates[0].condition.as_deref(), Some("S’il y a lieu"));
}
