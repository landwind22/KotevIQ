//! Triggers T-01 to T-08 and the CHECK and unique constraints, each attempted from a raw
//! connection that bypasses the store, as a bug or a hand edit would.
#![allow(clippy::unwrap_used, clippy::expect_used, reason = "a panic in a test is a failed assertion")]

mod common;

use common::{TempStore, count, raw, scripted_tender, service, temp_store};
use kotev_app::ports::AuditLog;
use kotev_domain::audit::AuditEntry;
use kotev_domain::event::{EventBody, OutcomeRecorded, ShredReason, TenderShredRequested};
use kotev_domain::tender::Outcome;
use kotev_testkit::World;
use kotev_testkit::fixtures::{sha, text, ts};
use rusqlite::Connection;

fn committed() -> (TempStore, World) {
    let world = scripted_tender();
    let t = temp_store();
    service(t.store.clone(), ts("2027-02-01T12:00:00Z")).receive(world.workpack_id, world.events.clone()).unwrap();
    (t, world)
}

fn refused(conn: &Connection, sql: &str) -> String {
    conn.execute_batch(sql).expect_err("the write is refused").to_string()
}

fn one(conn: &Connection, sql: &str) -> String {
    conn.query_row(sql, [], |row| row.get(0)).unwrap()
}

#[test]
fn t_01_a_section_version_cannot_be_edited() {
    let (t, _) = committed();
    let conn = raw(&t.path);
    let message = refused(&conn, "UPDATE section_version SET object_uri = 'forged'");
    assert!(message.contains("T-01: section_version is immutable"), "{message}");
}

#[test]
fn t_01_a_stored_event_cannot_be_edited_or_deleted() {
    let (t, _) = committed();
    let conn = raw(&t.path);
    for sql in ["UPDATE sync_event SET event_type = 'Forged'", "DELETE FROM sync_event"] {
        let message = refused(&conn, sql);
        assert!(message.contains("T-01: sync_event is immutable"), "{sql}: {message}");
    }
}

/// The one change a stored event takes is the recovery key's attestation, once. When the PC
/// first held it never changes.
#[test]
fn t_01_a_stored_event_changes_only_by_gaining_the_recovery_keys_attestation() {
    let (t, _) = committed();
    let conn = raw(&t.path);
    let first = "WHERE seq = (SELECT min(seq) FROM sync_event)";
    let attest = "json_set(event, '$.attestation', 'a7')";
    for sql in [
        format!("UPDATE sync_event SET event = json_set({attest}, '$.payload.rules', 2) {first}"),
        format!("UPDATE sync_event SET event_type = 'Forged', event = {attest} {first}"),
        format!("UPDATE sync_event SET first_held_at = 0, event = {attest} {first}"),
        format!("UPDATE sync_event SET first_held_at = 0 {first}"),
    ] {
        assert!(refused(&conn, &sql).contains("T-01: sync_event is immutable"), "{sql}");
    }
    conn.execute_batch(&format!("UPDATE sync_event SET event = {attest} {first}")).unwrap();
    for back in [
        format!("UPDATE sync_event SET event = json_remove(event, '$.attestation') {first}"),
        format!("UPDATE sync_event SET event = json_set(event, '$.attestation', 'b8') {first}"),
    ] {
        assert!(refused(&conn, &back).contains("T-01: sync_event is immutable"), "an attestation never changes");
    }
}

#[test]
fn t_01_events_leave_only_with_their_shredded_tender() {
    let mut world = scripted_tender();
    world.write_attested(
        world.authority,
        EventBody::TenderShredRequested(TenderShredRequested { reason: ShredReason::ClientRequested }),
    );
    let t = temp_store();
    service(t.store.clone(), ts("2027-04-01T12:00:00Z")).receive(world.workpack_id, world.events.clone()).unwrap();
    let conn = raw(&t.path);
    conn.execute_batch("DELETE FROM sync_event").unwrap();
    assert_eq!(count(&conn, "SELECT count(*) FROM sync_event"), 0);
}

#[test]
fn t_02_an_audit_row_that_does_not_extend_the_chain_is_refused() {
    let t = temp_store();
    for n in 0..2 {
        t.store
            .append(AuditEntry {
                ts: ts("2027-01-10T09:00:00Z"),
                actor_key_id: kotev_testkit::fixtures::id(1),
                event_type: text("search"),
                object_id: Some(format!("object-{n}")),
                payload_hash: sha(n),
            })
            .unwrap();
    }
    let conn = raw(&t.path);
    let last = one(&conn, "SELECT hash FROM audit_event WHERE seq = 2");
    let insert = |seq: i64, prev: &str| {
        format!(
            "INSERT INTO audit_event (seq, ts, actor_key_id, event_type, payload_hash, prev_hash, hash)
             VALUES ({seq}, 0, 'k', 'search', '{h}', '{prev}', '{h}')",
            h = "ab".repeat(32)
        )
    };
    assert!(refused(&conn, &insert(4, &last)).contains("T-02: audit chain broken"), "a gap in seq");
    assert!(refused(&conn, &insert(2, &last)).contains("T-02: audit chain broken"), "a repeated seq");
    assert!(refused(&conn, &insert(3, &"cd".repeat(32))).contains("T-02: audit chain broken"), "a wrong prev_hash");
    conn.execute_batch(&insert(3, &last)).unwrap();
}

#[test]
fn t_03_the_full_score_needs_a_document_a_logged_reason_or_a_requirement_without_one() {
    let (t, _) = committed();
    let conn = raw(&t.path);
    let set = |score: &str, reason: &str| format!("UPDATE readiness_line SET score = {score}, reason = '{reason}'");
    for reason in ["met_without_evidence", "met_but_evidence_expired", "partly_met", "not_answered_yet"] {
        let message = refused(&conn, &set("1", reason));
        assert!(message.contains("t03_full_score_needs_proof"), "{reason}: {message}");
        conn.execute_batch(&set("0.5", reason)).unwrap();
    }
    for reason in ["met_with_evidence", "met_by_authority_reason", "met_without_need_of_evidence"] {
        conn.execute_batch(&set("1", reason)).unwrap();
    }
}

#[test]
fn t_04_a_tender_cannot_open_without_a_confirmed_deadline() {
    let (t, _) = committed();
    let conn = raw(&t.path);
    let message = refused(&conn, "UPDATE tender SET status = 'open', deadline_at = NULL");
    assert!(message.contains("T-04: open requires a confirmed deadline"), "{message}");
}

#[test]
fn c_06_only_draft_closed_and_shredded_tenders_may_lack_a_deadline() {
    let t = temp_store();
    let conn = raw(&t.path);
    let insert = |n: u8, status: &str| {
        format!(
            "INSERT INTO tender (tender_id, org_id, title, status, critical, key_epoch, created_at)
             VALUES ('t{n}', 'o', 'Lot {n}', '{status}', 0, 1, 0)"
        )
    };
    for (n, status) in [(1, "open"), (2, "with_authority"), (3, "approved"), (4, "submitted")] {
        assert!(refused(&conn, &insert(n, status)).contains("CHECK constraint failed"), "{status}");
    }
    for (n, status) in [(5, "draft"), (6, "closed"), (7, "shredded")] {
        conn.execute_batch(&insert(n, status)).unwrap();
    }
}

#[test]
fn c_06_a_draft_withdrawn_before_it_opens_closes_without_a_deadline() {
    let mut world = World::new();
    world.create_tender();
    world.write(
        world.authority,
        EventBody::OutcomeRecorded(OutcomeRecorded { because: None, outcome: Outcome::Withdrawn, retention_days: 30 }),
    );
    let t = temp_store();
    service(t.store.clone(), ts("2027-01-11T09:00:00Z")).receive(world.workpack_id, world.events.clone()).unwrap();
    let conn = raw(&t.path);
    assert_eq!(count(&conn, "SELECT count(*) FROM tender WHERE status = 'closed' AND deadline_at IS NULL"), 1);
}

#[test]
fn t_07_a_replaced_or_withdrawn_requirement_is_read_only() {
    let (t, _) = committed();
    let conn = raw(&t.path);
    for how in ["replaced", "withdrawn"] {
        let message = refused(&conn, &format!("UPDATE requirement SET quote = 'edited' WHERE superseded = '{how}'"));
        assert!(message.contains("T-07: superseded requirements are read-only"), "{how}: {message}");
    }
    conn.execute_batch("UPDATE requirement SET quote = 'edited' WHERE superseded IS NULL").unwrap();
}

#[test]
fn t_08_a_suggestion_is_accepted_only_with_passed_checks_and_a_source() {
    let (t, _) = committed();
    let conn = raw(&t.path);
    let req = one(&conn, "SELECT req_id FROM requirement WHERE superseded IS NULL LIMIT 1");
    let tender = one(&conn, "SELECT tender_id FROM tender");
    let suggest = |id: &str, passed: u8| {
        format!(
            "INSERT INTO suggestion (suggestion_id, tender_id, req_id, round, text, anchor, origin, checks, checks_passed)
             VALUES ('{id}', '{tender}', '{req}', 1, 'Add the 2026 audit', 'p4', 'own_record', '{{}}', {passed})"
        )
    };
    let accept = |id: &str| format!("UPDATE suggestion SET decision = 'accepted' WHERE suggestion_id = '{id}'");
    let source =
        |id: &str| format!("INSERT INTO suggestion_source (suggestion_id, source_ref, page) VALUES ('{id}', 'f1', 3)");

    conn.execute_batch(&suggest("no-source", 1)).unwrap();
    assert!(refused(&conn, &accept("no-source")).contains("T-08"), "no source");
    conn.execute_batch(&(suggest("failed", 0) + ";" + &source("failed"))).unwrap();
    assert!(refused(&conn, &accept("failed")).contains("T-08"), "failed checks");
    conn.execute_batch(&source("no-source")).unwrap();
    conn.execute_batch(&accept("no-source")).unwrap();
}

#[test]
fn c_05_weights_are_above_zero_and_scores_are_zero_a_quarter_half_or_one() {
    let (t, _) = committed();
    let conn = raw(&t.path);
    for sql in [
        "UPDATE requirement SET weight_thousandths = 0 WHERE superseded IS NULL",
        "UPDATE readiness_line SET weight_thousandths = 0",
        "UPDATE readiness_line SET score = 0.75",
        "UPDATE readiness_line SET score = 2",
    ] {
        assert!(refused(&conn, sql).contains("CHECK constraint failed"), "{sql}");
    }
    conn.execute_batch("UPDATE readiness_line SET score = 0.5").unwrap();
}

#[test]
fn c_08_a_section_has_one_version_per_seq() {
    let (t, _) = committed();
    let conn = raw(&t.path);
    let message = refused(
        &conn,
        "INSERT INTO section_version (tender_id, version_id, section_id, seq, author_key_id, object_uri, created_at)
         SELECT tender_id, 'copy', section_id, seq, author_key_id, object_uri, created_at FROM section_version LIMIT 1",
    );
    let unique = "UNIQUE constraint failed: section_version.tender_id, section_version.section_id, section_version.seq";
    assert!(message.contains(unique), "{message}");
}

#[test]
fn c_17_a_requirement_has_at_most_one_open_missing_item() {
    let (t, _) = committed();
    let conn = raw(&t.path);
    let open = "INSERT INTO missing_item (tender_id, item_id, req_id, brief, owner_key_id, status)
                SELECT tender_id, 'second', req_id, 'Again', owner_key_id, 'requested' FROM missing_item
                WHERE status = 'open'";
    assert!(refused(&conn, open).contains("UNIQUE constraint failed: missing_item.tender_id, missing_item.req_id"));
    conn.execute_batch(
        "INSERT INTO missing_item (tender_id, item_id, req_id, brief, owner_key_id, status, waived_reason, waived_by)
         SELECT tender_id, 'closed', req_id, 'Old', owner_key_id, 'waived', 'n/a', owner_key_id FROM missing_item
         WHERE status = 'open'",
    )
    .unwrap();
}

#[test]
fn t_06_a_status_change_queues_a_readiness_recompute() {
    let (t, _) = committed();
    let conn = raw(&t.path);
    assert_eq!(count(&conn, "SELECT count(*) FROM readiness_recompute"), 0);
    conn.execute_batch("DELETE FROM readiness_recompute").unwrap();
    conn.execute_batch(
        "UPDATE requirement SET status = 'in_progress' WHERE superseded IS NULL AND status <> 'in_progress'",
    )
    .unwrap();
    assert_eq!(count(&conn, "SELECT count(*) FROM readiness_recompute WHERE reason = 'requirement'"), 1);
    conn.execute_batch("DELETE FROM readiness_recompute").unwrap();
    conn.execute_batch("UPDATE missing_item SET status = 'requested' WHERE status = 'open'").unwrap();
    assert_eq!(count(&conn, "SELECT count(*) FROM readiness_recompute WHERE reason = 'missing_item'"), 1);
}
