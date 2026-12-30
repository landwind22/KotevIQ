//! End-to-end integration tests for enterprise analytics, FR-105 match rating, FR-100 blind
//! evaluator scorecard import (CSV & JSON), `kotev-eval` report ledger import, signed C-19-clean
//! analytics bundle export, automation-bias hygiene, `Outcome::NoBid`, and overrun `hours_delta`.
#![allow(clippy::unwrap_used, clippy::expect_used, reason = "a panic in a test is a failed assertion")]

mod common;

use common::{Team, answer, gate, hse_section, indexed_certificate, open_tender, tender_id};
use kotev_crypto::{Framed, Signature};
use kotev_desktop::ErrorCode;
use kotev_domain::ids::ReqId;
use kotev_domain::learning::LossReason;
use kotev_domain::suggestion::{Checks, Origin, Suggestion, SuggestionSource};
use kotev_domain::tender::{Outcome, PageNo};
use kotev_store::{NewChunk, SourceFile};
use kotev_testkit::fixtures::{date, id, sha, text, ts};

#[test]
fn an_01_to_an_20_full_analytics_and_decision_support_pipeline() {
    let team = Team::enrolled();
    let wp = open_tender(&team);
    let authority = team.authority.app();
    let lead = team.hse_lead.app();

    let hash_hex = sha(88);
    let local = SourceFile {
        file_id: id(950),
        folder_id: id(951),
        path: std::path::Path::new("/home/hse/Vault/HSE-ISO-45001-2027.pdf"),
        sha256: &hash_hex,
        size: 2048,
        modified_at: ts("2027-02-01T08:00:00Z"),
        margins: "",
    };
    lead.index_local_file(
        &local,
        &[NewChunk {
            page: Some(PageNo::MIN),
            heading_path: &["HSE".to_owned()],
            text: "ISO 45001 certificate valid for onshore pipeline EPC operations.",
            goes_on: false,
            embedding: None,
        }],
    )
    .unwrap();
    assert_eq!(
        lead.rate_heritage_match(wp, hse_section(), hash_hex.clone(), false, true).unwrap_err().code,
        ErrorCode::Invalid
    );
    let ack = lead.rate_heritage_match(wp, hse_section(), hash_hex.clone(), true, true).unwrap();
    assert!(ack.useful && ack.forgotten);
    let search = lead.heritage_search(wp, "ISO 45001").unwrap();
    assert_eq!(search.hits[0].rated_useful, Some(true));
    assert_eq!(search.hits[0].rated_forgotten, Some(true));

    let csv = "tender_label,rail_basis_points,rail_band,blind_evaluator_basis_points,blind_evaluator_band,gates_matched\n\
               Pilot-01,9920,go,9900,go,true\n\
               Pilot-02,6500,intermediate,6400,intermediate,true\n";
    assert_eq!(lead.import_evaluator_scorecards("csv", csv).unwrap_err().code, ErrorCode::NotAllowed);
    assert_eq!(
        authority.import_evaluator_scorecards("csv", "/bad/path,9900,go,9900,go,true\n").unwrap_err().code,
        ErrorCode::Invalid
    );
    let csv_res = authority.import_evaluator_scorecards("csv", csv).unwrap();
    assert_eq!((csv_res.imported, csv_res.total_scorecards), (2, 2));

    let json_cards = r#"[{"tender_label":"Pilot-03","rail_basis_points":4500,"rail_band":"no_go","blind_evaluator_basis_points":4600,"blind_evaluator_band":"no_go","gates_matched":true}]"#;
    let json_res = authority.import_evaluator_scorecards("json", json_cards).unwrap();
    assert_eq!((json_res.imported, json_res.total_scorecards), (1, 3));

    let eval_json = r#"{
        "set": "smoke",
        "overall": {
            "mandatory_recall": { "part": 106, "whole": 108 },
            "decoys_not_found": { "part": 23, "whole": 23 },
            "confident_wrong_met": 0
        },
        "overall_statistics": {
            "calibration": { "brier_score": 0.018, "ece": 0.012 },
            "macro_f1_pct": 98.4
        }
    }"#;
    let pilot_view = authority
        .import_eval_report(
            wp,
            eval_json,
            "synthetic",
            "Qwen3-8B Q4_K_M (CPU)",
            date("2026-12-20"),
            Some(543),
            Some(9070),
        )
        .unwrap();
    assert_eq!(pilot_view.dataset_kind, "pilot");
    assert_eq!(pilot_view.evaluator_summary.tender_count, 3);
    assert_eq!(pilot_view.evaluator_summary.cohens_kappa_thousandths, Some(1_000));
    assert_eq!(pilot_view.benchmark_runs[0].dataset_kind, "synthetic");
    assert_eq!(pilot_view.benchmark_runs[0].brier_bp, Some(180));
    assert_eq!(pilot_view.benchmark_runs[0].macro_f1_bp, Some(9_840));
}

#[test]
fn an_03_to_an_20_hygiene_signed_export_no_bid_and_overrun_delta() {
    let team = Team::enrolled();
    let wp = open_tender(&team);
    let authority = team.authority.app();
    let lead = team.hse_lead.app();

    let hse_gate = gate(&team.hse_lead, hse_section());
    let certificate = indexed_certificate(&team.authority);
    for (idx, sec_offset) in [(960u64, 0i64), (961, 1), (962, 2)] {
        team.set_clocks(&format!("2027-02-02T10:00:0{sec_offset}Z"));
        let mut s = Suggestion::propose(
            id(idx),
            hse_gate,
            1,
            text(&format!("Verified HSE clause refinement #{idx}.")),
            text("Section 6.2"),
            Origin::OwnRecord,
            vec![SuggestionSource {
                source_ref: certificate.clone(),
                page: Some(PageNo::MIN),
                doc_date: Some(date("2027-02-01")),
                stale: false,
                title: None,
                passage: None,
                offered_by: None,
            }],
        );
        s.record_checks(Checks { freshness: true, confidentiality: true, consistency: true, coverage: true }).unwrap();
        authority.save_suggestion(wp, &s).unwrap();
        authority.decide_suggestion(wp, id(idx), true, "The draft names no certificate").unwrap();
    }
    let polish = authority.final_polish(wp).unwrap();
    assert!(polish.automation_hygiene.rapid_accept_warning);
    assert!(polish.automation_hygiene.max_rapid_accept_streak >= 3);

    assert_eq!(lead.export_analytics_bundle(wp, "json").unwrap_err().code, ErrorCode::NotAllowed);
    let json_bundle = authority.export_analytics_bundle(wp, "json").unwrap();
    assert_eq!(json_bundle.format, "json");
    assert!(!json_bundle.payload.contains("/home/hse/Vault"), "C-19: no file path may appear in analytics export");
    let sig_bytes: [u8; 64] = hex::decode(json_bundle.signature_hex.as_str()).unwrap().try_into().unwrap();
    let framed = Framed::new(
        "KotevIQ/analytics-export/signature/v1",
        &[
            json_bundle.format.as_bytes(),
            json_bundle.device_id.get().get().as_bytes(),
            &json_bundle.generated_at.get().to_be_bytes(),
            json_bundle.payload_sha256.as_str().as_bytes(),
        ],
    );
    let device_pub = authority.device_public().unwrap();
    device_pub.ed25519_public.verify(&framed, &Signature::from_bytes(sig_bytes)).unwrap();

    let csv_bundle = authority.export_analytics_bundle(wp, "csv").unwrap();
    assert!(csv_bundle.payload.starts_with("section,key,metric,value\n"));

    let others: Vec<ReqId> = common::requirements_of(&team.hse_lead, hse_section())
        .iter()
        .map(|r| r.req_id)
        .filter(|r| *r != hse_gate)
        .collect();
    team.set_clocks("2027-02-02T11:00:00Z");
    answer(&team.hse_lead, wp, hse_section(), "HSE plan v1", &others);
    team.sync_all();

    let ops = authority
        .record_outcome_detailed_view(
            wp,
            "no_bid",
            "Capacity conflict",
            80,
            115,
            Some("$25M-$50M"),
            Some("USD"),
            Some(LossReason::Capacity),
        )
        .unwrap();
    assert!(ops.audit_chain_valid);
    assert!(ops.audit_records_verified > 0);
    let log = &ops.success_log[0];
    assert_eq!(log.outcome, "no_bid");
    assert_eq!(log.hours_saved, 0);
    assert_eq!(log.hours_delta, -35);
    assert_eq!(log.contract_value_band.as_deref(), Some("$25M-$50M"));
    assert_eq!(log.currency.as_deref(), Some("USD"));
    assert_eq!(log.loss_reason_code.as_deref(), Some("capacity"));
    assert!(log.pack_loaded_at.is_some());
    assert!(log.first_draft_at.is_some());
    assert_eq!(log.go_reached_at, None, "tender never reached GO, must not fake go_reached_at at close");
    let desk = authority.authority_desk(tender_id()).unwrap();
    assert_eq!(desk.tender.outcome, Some(Outcome::NoBid));
}
