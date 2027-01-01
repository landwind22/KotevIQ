//! Pilot store contracts: `ExternalSendLog` (C-13/FR-72), Success Log (FR-50/FR-98),
//! local heritage folder rules & locked files (FR-10/FR-12), match ratings (FR-105),
//! in-app alerts (N-08/N-09/N-10/N-14/N-15/N-18/N-20), and device-attributed reminder logs.
#![allow(clippy::unwrap_used, reason = "a panic in a test is a failed assertion")]

mod common;

use common::temp_store;
use kotev_app::ports::{ExternalSendLog as _, ExternalSendRecord};
use kotev_store::{FolderRuleKind, InAppAlert, NewMatchRating, SuccessLogEntry, TenderOutcome};
use kotev_testkit::fixtures::{id, sha, ts, workpack};

#[test]
fn c_13_and_fr_72_store_records_external_send_excerpt_hashes_never_content() {
    let t = temp_store();
    let rec = ExternalSendRecord {
        send_id: id(1),
        tender_id: workpack(2),
        provider: "vllm-self-hosted".into(),
        excerpt_hash: sha(3),
        redactions: 2,
        confirmed_by: id(4),
        sent_at: ts("2027-02-20T10:00:00Z"),
    };
    t.store.append(rec).unwrap();
    assert_eq!(t.store.external_send_count().unwrap(), 1);
}

#[test]
fn fr_50_and_fr_98_success_log_records_outcome_timestamps_and_hours_saved() {
    let t = temp_store();
    let entry = SuccessLogEntry {
        tender_id: workpack(10),
        title: "Gas Compression Station EPC".into(),
        outcome: TenderOutcome::Won,
        score_bps: Some(9_900),
        debrief: "Strong HSE compliance package.".into(),
        pack_loaded_at: Some(ts("2027-02-01T08:00:00Z")),
        first_draft_at: Some(ts("2027-02-05T12:00:00Z")),
        go_reached_at: Some(ts("2027-02-20T16:00:00Z")),
        approved_at: Some(ts("2027-02-24T14:00:00Z")),
        submitted_at: Some(ts("2027-02-25T10:00:00Z")),
        baseline_hours: 160,
        actual_hours: 24,
        recorded_at: ts("2027-03-10T09:00:00Z"),
        buyer: Some("Delta Energy Ltd".into()),
        jurisdiction: Some("Nigeria".into()),
        contract_value_band: Some("$50M-$100M".into()),
        currency: Some("USD".into()),
        loss_reason_code: None,
        addendum_count: 1,
        deadline_revision_count: 0,
        override_count: 0,
        gate_blocks_at_submit: 0,
        dept_scores_json: Some(r#"{"hse":9900}"#.into()),
    };
    t.store.record_success_log(&entry).unwrap();
    assert!(t.store.success_log(workpack(10)).unwrap().is_some());
    let logs = t.store.success_logs().unwrap();
    assert_eq!(logs, vec![entry]);
}

#[test]
fn fr_10_and_fr_12_store_persists_heritage_folder_rules_and_locked_files_without_paths() {
    let t = temp_store();
    t.store.save_heritage_folder("/data/projects/epc", FolderRuleKind::Allow, ts("2027-02-01T08:00:00Z")).unwrap();
    t.store
        .save_heritage_folder("/data/projects/epc/private", FolderRuleKind::Exclude, ts("2027-02-01T08:01:00Z"))
        .unwrap();
    let rules = t.store.heritage_folders().unwrap();
    assert_eq!(rules.len(), 2);
    assert_eq!(rules[0].rule, FolderRuleKind::Allow);
    assert_eq!(rules[1].rule, FolderRuleKind::Exclude);

    t.store
        .record_locked_file(
            id(20),
            "folder-1",
            "/data/projects/epc/sealed-pricing.docx",
            4096,
            ts("2027-01-10T00:00:00Z"),
            ts("2027-02-01T08:02:00Z"),
        )
        .unwrap();
    assert_eq!(t.store.locked_file_names().unwrap(), vec!["sealed-pricing.docx"]);
}

#[test]
fn fr_105_and_in_app_alerts_deduplicate_and_aggregate_per_department() {
    let t = temp_store();
    let wp = workpack(30);
    t.store
        .record_match_rating(&NewMatchRating {
            rating_id: id(31),
            tender_id: wp,
            department: "hse",
            file_id: "doc-a",
            useful: true,
            forgotten: true,
            at: ts("2027-02-10T10:00:00Z"),
        })
        .unwrap();
    t.store
        .record_match_rating(&NewMatchRating {
            rating_id: id(32),
            tender_id: wp,
            department: "hse",
            file_id: "doc-b",
            useful: true,
            forgotten: false,
            at: ts("2027-02-10T10:05:00Z"),
        })
        .unwrap();
    t.store
        .record_match_rating(&NewMatchRating {
            rating_id: id(33),
            tender_id: wp,
            department: "hse",
            file_id: "doc-c",
            useful: false,
            forgotten: false,
            at: ts("2027-02-10T10:06:00Z"),
        })
        .unwrap();
    let ratings = t.store.match_ratings(wp).unwrap();
    assert_eq!(ratings.len(), 1);
    assert_eq!(
        (ratings[0].department.as_str(), ratings[0].total, ratings[0].useful, ratings[0].forgotten),
        ("hse", 3, 2, 1)
    );

    let alert = InAppAlert {
        alert_id: id(40),
        tender_id: Some(wp),
        code: "N-09".into(),
        recipient_key: Some(id(1)),
        summary: "Missing item overdue".into(),
        detail_json: None,
        created_at: ts("2027-02-20T09:00:00Z"),
        acknowledged_at: None,
        dedupe_key: "N-09/req-1".into(),
    };
    let structured = InAppAlert {
        alert_id: id(41),
        tender_id: Some(wp),
        code: "N-07".into(),
        recipient_key: None,
        summary: "N-07".into(),
        detail_json: Some(r#"{"kind":"mandatory_gate_open"}"#.into()),
        created_at: ts("2027-02-20T10:00:00Z"),
        acknowledged_at: None,
        dedupe_key: "N-07/wp".into(),
    };
    assert!(t.store.record_in_app_alert(&alert).unwrap());
    assert!(!t.store.record_in_app_alert(&alert).unwrap(), "duplicate dedupe_key is skipped");
    assert!(t.store.record_in_app_alert(&structured).unwrap());
    assert_eq!(t.store.in_app_alerts(Some(wp)).unwrap(), vec![structured, alert]);
}
