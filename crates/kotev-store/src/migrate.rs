//! Forward-only schema migrations. `PRAGMA user_version` counts the migrations applied.
//!
//! A released migration is never edited. A change to the schema is a new file at the end.

use kotev_app::ports::{PortError, PortErrorKind, PortResult};
use rusqlite::{Connection, OptionalExtension, Transaction, TransactionBehavior};

use crate::db;

enum Migration {
    Sql(&'static str),
    Rust(fn(&Transaction<'_>) -> PortResult<()>),
}

const MIGRATIONS: &[Migration] = &[
    Migration::Sql(include_str!("../migrations/0001_work_pack.sql")),
    Migration::Sql(include_str!("../migrations/0002_local.sql")),
    Migration::Sql(include_str!("../migrations/0003_index.sql")),
    Migration::Sql(include_str!("../migrations/0004_keys.sql")),
    Migration::Sql(include_str!("../migrations/0005_shred.sql")),
    Migration::Sql(include_str!("../migrations/0006_reminders.sql")),
    Migration::Sql(include_str!("../migrations/0007_names.sql")),
    Migration::Sql(include_str!("../migrations/0008_fold.sql")),
    Migration::Sql(include_str!("../migrations/0009_attestation.sql")),
    Migration::Sql(include_str!("../migrations/0010_first_held_attestation_envelopes.sql")),
    Migration::Sql(include_str!("../migrations/0011_narrow_sync_reads.sql")),
    Migration::Sql(include_str!("../migrations/0012_first_listed.sql")),
    Migration::Sql(include_str!("../migrations/0013_bge_m3_vectors.sql")),
    Migration::Sql(include_str!("../migrations/0014_pilot_wiring.sql")),
    Migration::Sql(include_str!("../migrations/0015_ga_hardening.sql")),
    Migration::Sql(include_str!("../migrations/0016_enterprise_analytics.sql")),
    Migration::Sql(include_str!("../migrations/0017_readiness_recompute.sql")),
    Migration::Sql(include_str!("../migrations/0018_library_handover_pages.sql")),
    Migration::Sql(include_str!("../migrations/0019_signed_team_files.sql")),
    Migration::Sql(include_str!("../migrations/0020_bid_pack.sql")),
    Migration::Sql(include_str!("../migrations/0021_suggestion_passages.sql")),
    Migration::Sql(include_str!("../migrations/0022_organisation_names.sql")),
    Migration::Sql(include_str!("../migrations/0023_one_due_date.sql")),
    Migration::Sql(include_str!("../migrations/0024_what_a_release_needs.sql")),
    Migration::Sql(include_str!("../migrations/0025_why_a_suggestion_was_decided.sql")),
    Migration::Sql(include_str!("../migrations/0026_what_a_release_was_weak_in.sql")),
    Migration::Sql(include_str!("../migrations/0027_offered_passages.sql")),
    Migration::Sql(include_str!("../migrations/0028_how_a_requirement_counts.sql")),
    Migration::Sql(include_str!("../migrations/0029_the_index_forgets.sql")),
    Migration::Sql(include_str!("../migrations/0030_what_the_recovery_kit_attested.sql")),
    Migration::Sql(include_str!("../migrations/0031_what_a_search_warns_of.sql")),
    Migration::Sql(include_str!("../migrations/0032_the_library_is_searched.sql")),
    Migration::Sql(include_str!("../migrations/0033_the_blind_test.sql")),
    Migration::Sql(include_str!("../migrations/0034_a_short_code_finds_a_vector.sql")),
    Migration::Rust(crate::index::reencode_chunk_codes),
    Migration::Sql(include_str!("../migrations/0036_ocr_provenance.sql")),
    Migration::Sql(include_str!("../migrations/0037_extraction_review_and_source_path.sql")),
    Migration::Sql(include_str!("../migrations/0038_structured_in_app_alert_detail.sql")),
    Migration::Sql(include_str!("../migrations/0039_portable_authority_decision_trail.sql")),
];

pub(crate) fn to_latest(conn: &mut Connection) -> PortResult<()> {
    to_version(conn, MIGRATIONS.len())
}

/// Applies the migrations after the file's current version up to `target`, each in its own
/// transaction with the version bump, so a crash leaves the file at a whole version.
fn to_version(conn: &mut Connection, target: usize) -> PortResult<()> {
    let current: i64 =
        conn.pragma_query_value(None, "user_version", |row| row.get(0)).map_err(db("read the schema version"))?;
    let current =
        usize::try_from(current).map_err(|_| PortError::new(PortErrorKind::Corrupt, "negative schema version"))?;
    if current > MIGRATIONS.len() {
        return Err(PortError::new(PortErrorKind::Invalid, "the store was written by a newer version of the app"));
    }
    for (done, migration) in MIGRATIONS.iter().enumerate().take(target).skip(current) {
        conn.pragma_update(None, "foreign_keys", false).map_err(db("suspend foreign keys for migration"))?;
        let outcome = (|| -> PortResult<()> {
            let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate).map_err(db("begin a migration"))?;
            match migration {
                Migration::Sql(sql) => tx.execute_batch(sql).map_err(db("apply a migration"))?,
                Migration::Rust(run) => run(&tx)?,
            }
            let version =
                i64::try_from(done + 1).map_err(|_| PortError::new(PortErrorKind::Invalid, "too many migrations"))?;
            tx.pragma_update(None, "user_version", version).map_err(db("record the schema version"))?;
            tx.commit().map_err(db("commit a migration"))?;
            Ok(())
        })();
        let reenable = conn.pragma_update(None, "foreign_keys", true).map_err(db("re-enable foreign keys"));
        outcome?;
        reenable?;
        let fk_violation: Option<String> = conn
            .query_row("PRAGMA foreign_key_check", [], |row| row.get::<_, String>(0))
            .optional()
            .map_err(db("check foreign keys after migration"))?;
        if fk_violation.is_some() {
            return Err(PortError::new(PortErrorKind::Corrupt, "foreign key violation after migration"));
        }
    }
    Ok(())
}

#[cfg(test)]
#[allow(clippy::unwrap_used, reason = "a panic in a test is a failed assertion")]
mod tests {
    use super::*;

    fn connection() -> Connection {
        let conn = Connection::open_in_memory().unwrap();
        conn.pragma_update(None, "foreign_keys", true).unwrap();
        crate::vec::register(&conn).unwrap();
        conn
    }

    fn schema(conn: &Connection) -> Vec<(String, String)> {
        let mut stmt = conn.prepare("SELECT name, sql FROM sqlite_schema WHERE sql IS NOT NULL ORDER BY name").unwrap();
        stmt.query_map([], |row| Ok((row.get(0)?, row.get(1)?))).unwrap().map(Result::unwrap).collect()
    }

    fn version(conn: &Connection) -> i64 {
        conn.pragma_query_value(None, "user_version", |row| row.get(0)).unwrap()
    }

    #[test]
    fn every_earlier_version_migrates_to_the_latest_schema() {
        let mut fresh = connection();
        to_latest(&mut fresh).unwrap();
        let latest = schema(&fresh);

        for start in 0..=MIGRATIONS.len() {
            let mut conn = connection();
            to_version(&mut conn, start).unwrap();
            assert_eq!(version(&conn), i64::try_from(start).unwrap());
            if start >= 1 {
                // The clock column went with version 8.
                let (columns, values) = if start < 8 { (", hlc", ", '1:0000'") } else { ("", "") };
                conn.execute(
                    &format!(
                        "INSERT INTO sync_event (event_id, workpack_id, device_id{columns}, event_type, event)
                         VALUES ('e1', 'w1', 'd1'{values}, 'TenderCreated', '{{}}')"
                    ),
                    [],
                )
                .unwrap();
            }
            to_latest(&mut conn).unwrap();
            assert_eq!(version(&conn), i64::try_from(MIGRATIONS.len()).unwrap(), "from version {start}");
            assert_eq!(schema(&conn), latest, "from version {start}");
            if start >= 1 {
                let kept: i64 = conn.query_row("SELECT count(*) FROM sync_event", [], |row| row.get(0)).unwrap();
                assert_eq!(kept, 1, "rows written at version {start} survive the upgrade");
            }
        }
    }

    #[test]
    fn migrating_twice_changes_nothing() {
        let mut conn = connection();
        to_latest(&mut conn).unwrap();
        let before = schema(&conn);
        to_latest(&mut conn).unwrap();
        assert_eq!(schema(&conn), before);
    }

    #[test]
    fn a_store_from_a_newer_app_is_refused() {
        let mut conn = connection();
        conn.pragma_update(None, "user_version", i64::try_from(MIGRATIONS.len()).unwrap() + 1).unwrap();
        let err = to_latest(&mut conn).unwrap_err();
        assert_eq!(err, PortError::new(PortErrorKind::Invalid, "the store was written by a newer version of the app"));
    }

    #[test]
    fn a_failed_migration_leaves_the_file_at_the_last_whole_version() {
        let mut conn = connection();
        to_version(&mut conn, 1).unwrap();
        // The second migration creates `suggestion` and then `audit_event`, which already exists here.
        conn.execute_batch("CREATE TABLE audit_event (x INTEGER)").unwrap();
        let err = to_latest(&mut conn).unwrap_err();
        assert_eq!(err.kind, PortErrorKind::Unavailable);
        assert_eq!(version(&conn), 1);
        let half_applied: i64 = conn
            .query_row("SELECT count(*) FROM sqlite_schema WHERE name = 'suggestion'", [], |row| row.get(0))
            .unwrap();
        assert_eq!(half_applied, 0);
    }

    #[test]
    fn migration_0013_rebuilds_chunk_vec_and_delete_trigger_survives_for_pre_existing_chunks() {
        let mut conn = connection();
        to_version(&mut conn, 12).unwrap();
        conn.execute(
            "INSERT INTO source_file (file_id, folder_id, path, sha256, size, modified_at)
             VALUES ('f1', 'd1', '/docs/a.pdf', '00', 10, 1)",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO chunk (file_id, page, heading_path, text) VALUES ('f1', 1, '[]', 'legacy chunk')",
            [],
        )
        .unwrap();
        let rowid = conn.last_insert_rowid();
        let legacy_blob: Vec<u8> = vec![1.0_f32; 256].iter().flat_map(|x| x.to_le_bytes()).collect();
        conn.execute("INSERT INTO chunk_vec (rowid, embedding) VALUES (?1, ?2)", rusqlite::params![rowid, legacy_blob])
            .unwrap();

        to_latest(&mut conn).unwrap();
        assert_eq!(version(&conn), i64::try_from(MIGRATIONS.len()).unwrap());
        // Deleting a pre-existing file cascades to `chunk` and fires `t05_chunk_ad` even though
        // `chunk_vec` was recreated empty at float[1024].
        conn.execute("DELETE FROM source_file WHERE file_id = 'f1'", []).unwrap();
        let remaining_chunks: i64 = conn.query_row("SELECT count(*) FROM chunk", [], |row| row.get(0)).unwrap();
        let remaining_fts: i64 = conn
            .query_row("SELECT count(*) FROM chunk_fts WHERE chunk_fts MATCH '\"legacy\"'", [], |row| row.get(0))
            .unwrap();
        assert_eq!((remaining_chunks, remaining_fts), (0, 0));
    }

    #[test]
    fn migration_0034_keeps_each_vector_and_writes_its_signs_as_a_code() {
        let mut conn = connection();
        to_version(&mut conn, 33).unwrap();
        conn.execute_batch(
            "INSERT INTO source_file (file_id, folder_id, path, sha256, size, modified_at)
             VALUES ('f1', 'd1', '/docs/f1', '00', 10, 1);
             INSERT INTO chunk (file_id, page, text) VALUES ('f1', 1, 'first'), ('f1', 2, 'read before the model ran'),
                                                            ('f1', 3, 'third');",
        )
        .unwrap();
        // The signs of the first vector are +, -, +, - and so on, and those of the third are all +.
        let blob = |other: f32| -> Vec<u8> {
            (0..1024).flat_map(|n| if n % 2 == 0 { 0.5_f32 } else { other }.to_le_bytes()).collect()
        };
        for (rowid, vector) in [(1_i64, blob(-0.5)), (3, blob(0.5))] {
            conn.execute("INSERT INTO chunk_vec (rowid, embedding) VALUES (?1, ?2)", rusqlite::params![rowid, vector])
                .unwrap();
        }
        to_version(&mut conn, 34).unwrap();
        let sql =
            "SELECT chunk_rowid, embedding, code FROM chunk_vector JOIN chunk_code USING (chunk_rowid) ORDER BY 1";
        let mut kept = conn.prepare(sql).unwrap();
        let kept: Vec<(i64, Vec<u8>, Vec<u8>)> = kept
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
            .unwrap()
            .map(Result::unwrap)
            .collect();
        assert_eq!(kept, [(1, blob(-0.5), vec![0b0101_0101; 128]), (3, blob(0.5), vec![0xFF; 128])]);
        conn.execute("DELETE FROM source_file", []).unwrap();
        let left = "SELECT (SELECT count(*) FROM chunk_vector) + (SELECT count(*) FROM chunk_code)";
        assert_eq!(conn.query_row(left, [], |row| row.get::<_, i64>(0)).unwrap(), 0);
    }

    #[test]
    fn migration_0035_rotates_existing_short_codes_for_anisotropic_recall() {
        let mut conn = connection();
        to_version(&mut conn, 34).unwrap();
        conn.execute_batch(
            "INSERT INTO source_file (file_id, folder_id, path, sha256, size, modified_at)
             VALUES ('f1', 'd1', '/docs/f1', '00', 10, 1);
             INSERT INTO chunk (file_id, page, text) VALUES ('f1', 1, 'anisotropic');",
        )
        .unwrap();
        let vec_f32: Vec<f32> = (0..1024).map(|n| if n % 16 == 0 { 4.0 } else { 0.8 }).collect();
        let blob: Vec<u8> = vec_f32.iter().flat_map(|x| x.to_le_bytes()).collect();
        conn.execute("INSERT INTO chunk_vector (chunk_rowid, embedding) VALUES (1, ?1)", [&blob]).unwrap();
        conn.execute("INSERT INTO chunk_code (chunk_rowid, code) VALUES (1, ?1)", [vec![0xFF_u8; 128]]).unwrap();

        to_latest(&mut conn).unwrap();
        assert_eq!(version(&conn), i64::try_from(MIGRATIONS.len()).unwrap());
        let (kept_blob, kept_code): (Vec<u8>, Vec<u8>) = conn
            .query_row(
                "SELECT embedding, code FROM chunk_vector JOIN chunk_code USING (chunk_rowid) WHERE chunk_rowid = 1",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .unwrap();
        assert_eq!(kept_blob, blob);
        assert_eq!(kept_code, crate::index::rotated_binary_code(&vec_f32));
        assert_ne!(kept_code, vec![0xFF_u8; 128]);
        conn.execute("DELETE FROM source_file", []).unwrap();
        let left = "SELECT (SELECT count(*) FROM chunk_vector) + (SELECT count(*) FROM chunk_code)";
        assert_eq!(conn.query_row(left, [], |row| row.get::<_, i64>(0)).unwrap(), 0);
    }

    #[test]
    fn migration_0035_reencodes_more_than_one_batch_of_short_codes() {
        let mut conn = connection();
        to_version(&mut conn, 34).unwrap();
        conn.execute(
            "INSERT INTO source_file (file_id, folder_id, path, sha256, size, modified_at)
             VALUES ('f1', 'd1', '/docs/f1', '00', 10, 1)",
            [],
        )
        .unwrap();
        let total_rows = 1_030_i64;
        let tx = conn.transaction().unwrap();
        {
            let mut ins_chunk =
                tx.prepare("INSERT INTO chunk (rowid, file_id, page, text) VALUES (?1, 'f1', 1, 'row')").unwrap();
            let mut ins_vec = tx.prepare("INSERT INTO chunk_vector (chunk_rowid, embedding) VALUES (?1, ?2)").unwrap();
            let mut ins_code = tx.prepare("INSERT INTO chunk_code (chunk_rowid, code) VALUES (?1, ?2)").unwrap();
            let stale = vec![0xFF_u8; 128];
            for rowid in 1..=total_rows {
                let offset = u16::try_from(rowid % 17).unwrap();
                let vec_f32: Vec<f32> =
                    (0..1024).map(|n| if n % 16 == usize::from(offset) { 4.0 } else { 0.8 }).collect();
                let blob: Vec<u8> = vec_f32.iter().flat_map(|x| x.to_le_bytes()).collect();
                ins_chunk.execute(rusqlite::params![rowid]).unwrap();
                ins_vec.execute(rusqlite::params![rowid, &blob]).unwrap();
                ins_code.execute(rusqlite::params![rowid, &stale]).unwrap();
            }
        }
        tx.commit().unwrap();

        to_latest(&mut conn).unwrap();
        for rowid in [1_i64, 1_024, 1_025, total_rows] {
            let offset = u16::try_from(rowid % 17).unwrap();
            let vec_f32: Vec<f32> = (0..1024).map(|n| if n % 16 == usize::from(offset) { 4.0 } else { 0.8 }).collect();
            let kept_code: Vec<u8> = conn
                .query_row("SELECT code FROM chunk_code WHERE chunk_rowid = ?1", [rowid], |row| row.get(0))
                .unwrap();
            assert_eq!(kept_code, crate::index::rotated_binary_code(&vec_f32));
        }
        let untouched: i64 = conn
            .query_row("SELECT count(*) FROM chunk_code WHERE code = ?1", [vec![0xFF_u8; 128]], |r| r.get(0))
            .unwrap();
        assert_eq!(untouched, 0);
    }

    #[test]
    fn migration_0022_has_every_file_read_again_whatever_its_time() {
        let mut conn = connection();
        to_version(&mut conn, 21).unwrap();
        for (id, modified_at) in [("f1", 0), ("f2", 1_700_000_000_000_i64)] {
            conn.execute(
                "INSERT INTO source_file (file_id, folder_id, path, sha256, size, modified_at)
                 VALUES (?1, 'd1', '/docs/' || ?1, '00', 10, ?2)",
                rusqlite::params![id, modified_at],
            )
            .unwrap();
        }
        to_latest(&mut conn).unwrap();
        let count = "SELECT count(*) FROM source_file WHERE modified_at < 0 AND margins = ''";
        assert_eq!(conn.query_row(count, [], |row| row.get::<_, i64>(0)).unwrap(), 2);
    }

    #[test]
    fn migration_0030_lists_the_take_overs_and_deletions_that_the_kit_attested_already() {
        let mut conn = connection();
        to_version(&mut conn, 29).unwrap();
        let add = |id: &str, event_type: &str, office: &str, attestation: &str| {
            let event = format!(r#"{{"payload":{{"office":"{office}"}},"attestation":{attestation}}}"#);
            conn.execute(
                "INSERT INTO sync_event (event_id, workpack_id, device_id, event_type, event, first_held_at)
                 VALUES (?1, 'w1', 'd1', ?2, ?3, 1)",
                [id, event_type, &event],
            )
            .unwrap();
        };
        add("e1", "TakeOver", "authority", r#""word""#);
        add("e2", "TakeOver", "authority", "null");
        add("e3", "TakeOver", "bid_manager", r#""word""#);
        add("e4", "TenderClosed", "authority", r#""word""#);
        add("e5", "TenderShredRequested", "authority", r#""word""#);
        to_latest(&mut conn).unwrap();
        let mut listed = conn.prepare("SELECT event_id FROM attested_event WHERE opened = 1 ORDER BY seq").unwrap();
        let listed: Vec<String> = listed.query_map([], |row| row.get(0)).unwrap().map(Result::unwrap).collect();
        assert_eq!(listed, ["e1", "e5"]);
    }

    #[test]
    fn migration_0031_has_every_file_read_again_and_counts_an_older_passage_as_cut() {
        let mut conn = connection();
        to_version(&mut conn, 30).unwrap();
        conn.execute_batch(
            "INSERT INTO source_file (file_id, folder_id, path, sha256, size, modified_at)
             VALUES ('f1', 'd1', '/docs/f1', '00', 10, 1700000000000);
             INSERT INTO chunk (file_id, page, text) VALUES ('f1', 1, 'All rights');",
        )
        .unwrap();
        to_latest(&mut conn).unwrap();
        let count = "SELECT count(*) FROM source_file JOIN chunk USING (file_id) WHERE modified_at < 0 AND goes_on = 1";
        assert_eq!(conn.query_row(count, [], |row| row.get::<_, i64>(0)).unwrap(), 1);
    }

    #[test]
    fn migration_0031_sends_each_list_of_offers_again_in_its_new_form() {
        let mut conn = connection();
        to_version(&mut conn, 30).unwrap();
        conn.execute("INSERT INTO offered_passages VALUES ('t1', 'd1', 'k1', 7, '[]', 'd2')", []).unwrap();
        to_latest(&mut conn).unwrap();
        let count = "SELECT count(*) FROM offered_passages WHERE sent_to IS NULL AND held = '[]'";
        assert_eq!(conn.query_row(count, [], |row| row.get::<_, i64>(0)).unwrap(), 1);
    }

    #[test]
    fn migration_0028_keeps_the_saved_scores_as_those_of_the_first_formula() {
        let mut conn = connection();
        to_version(&mut conn, 27).unwrap();
        conn.execute_batch(
            "INSERT INTO tender (tender_id, org_id, title, status, critical, key_epoch, created_at)
                 VALUES ('t1', 'o1', 'Gas pipeline', 'draft', 0, 1, 1);
             INSERT INTO section (tender_id, section_id, department, owner_key_id, status)
                 VALUES ('t1', 's1', 'hse', 'k1', 'published');
             INSERT INTO tender_document (tender_id, doc_id, file_name, sha256, kind, readability, received_at)
                 VALUES ('t1', 'd1', 'ITT.pdf', '00', 'main', '{}', 1);
             INSERT INTO requirement (tender_id, req_id, doc_id, section_id, page, quote, kind, mandatory, pass_fail,
                                      weight_thousandths, status, extracted_at)
                 VALUES ('t1', 'r1', 'd1', 's1', 1, 'The bidder shall name a manager.', 'requirement', 1, 0, 1000,
                         'partly_met', 1);
             INSERT INTO readiness_line (tender_id, section_id, req_id, weight_thousandths, score, reason, blocks_gate)
                 VALUES ('t1', 's1', 'r1', 1000, 0.5, 'partly_met', 0);
             INSERT INTO readiness_snapshot (tender_id, section_id, score_bp, band, gate_open, computed_at)
                 VALUES ('t1', 's1', 5000, 'no_go', 0, 7);
             INSERT INTO tender_readiness_snapshot (tender_id, score_bp, band, blocked, computed_at)
                 VALUES ('t1', 8300, 'intermediate', 0, 7);",
        )
        .unwrap();
        to_latest(&mut conn).unwrap();
        let count = |sql: &str| conn.query_row(sql, [], |row| row.get::<_, i64>(0)).unwrap();
        assert_eq!(count("SELECT count(*) FROM readiness_line"), 0, "the next commit writes the lines by formula 2");
        assert_eq!(count("SELECT count(*) FROM readiness_snapshot WHERE model = 1 AND score_bp = 5000"), 1);
        // T-03 stood in the way of "met" without a document, which is a true answer now.
        conn.execute("UPDATE requirement SET status = 'met'", []).unwrap();
        let kept: (i64, i64, Option<i64>, Option<String>) = conn
            .query_row("SELECT score_bp, model, work_bp, counts FROM tender_readiness_snapshot", [], |row| {
                Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
            })
            .unwrap();
        assert_eq!(kept, (8300, 1, None, None));
    }

    #[test]
    fn migration_0025_keeps_each_decision_that_stands_and_names_nobody_for_it() {
        type Kept = (String, String, i64, Option<String>, Option<String>);
        let mut conn = connection();
        to_version(&mut conn, 24).unwrap();
        conn.execute_batch(
            "INSERT INTO tender (tender_id, org_id, title, status, critical, key_epoch, created_at)
                 VALUES ('t1', 'o1', 'Gas pipeline', 'draft', 0, 1, 1);
             INSERT INTO section (tender_id, section_id, department, owner_key_id, status)
                 VALUES ('t1', 's1', 'hse', 'k1', 'published');
             INSERT INTO tender_document (tender_id, doc_id, file_name, sha256, kind, readability, received_at)
                 VALUES ('t1', 'd1', 'ITT.pdf', '00', 'main', '{}', 1);
             INSERT INTO requirement (tender_id, req_id, doc_id, section_id, page, quote, kind, mandatory, pass_fail,
                                      weight_thousandths, status, extracted_at)
                 VALUES ('t1', 'r1', 'd1', 's1', 1, 'The bidder shall name a manager.', 'requirement', 1, 0, 1000,
                         'met', 1);",
        )
        .unwrap();
        for (id, decision, decided_at) in [("a", "rejected", Some(7)), ("b", "proposed", None::<i64>)] {
            conn.execute(
                "INSERT INTO suggestion (suggestion_id, tender_id, req_id, round, anchor, text, origin, checks, checks_passed, decision, decided_at)
                 VALUES (?1, 't1', 'r1', 1, 'Clause 1', 'We hold it.', 'own_record', '{}', 1, ?2, ?3)",
                rusqlite::params![id, decision, decided_at],
            )
            .unwrap();
        }
        to_latest(&mut conn).unwrap();
        let kept: Vec<Kept> = conn
            .prepare("SELECT suggestion_id, decision, decided_at, decided_by, reason FROM suggestion_decision")
            .unwrap()
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?, row.get(4)?)))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        assert_eq!(kept, [("a".to_owned(), "rejected".to_owned(), 7, None, None)]);
    }

    #[test]
    fn migration_0016_preserves_live_tender_and_section_rows_and_allows_no_bid_outcome() {
        let mut conn = connection();
        to_version(&mut conn, 15).unwrap();
        conn.execute(
            "INSERT INTO tender (
                tender_id, org_id, title, status, critical, key_epoch, created_at
             ) VALUES ('t1', 'o1', 'Live Draft', 'draft', 0, 1, 1000)",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO section (tender_id, section_id, department, owner_key_id, status)
             VALUES ('t1', 's1', 'hse', 'k1', 'not_started')",
            [],
        )
        .unwrap();

        to_latest(&mut conn).unwrap();
        assert_eq!(version(&conn), i64::try_from(MIGRATIONS.len()).unwrap());
        conn.execute("UPDATE tender SET status = 'closed', outcome = 'no_bid' WHERE tender_id = 't1'", []).unwrap();
        let outcome: String =
            conn.query_row("SELECT outcome FROM tender WHERE tender_id = 't1'", [], |row| row.get(0)).unwrap();
        assert_eq!(outcome, "no_bid");
        let section_count: i64 =
            conn.query_row("SELECT count(*) FROM section WHERE tender_id = 't1'", [], |row| row.get(0)).unwrap();
        assert_eq!(section_count, 1);
    }

    #[test]
    fn migration_0036_adds_ocr_provenance_and_preserves_existing_chunks() {
        let mut conn = connection();
        to_version(&mut conn, 35).unwrap();
        conn.execute(
            "INSERT INTO source_file (file_id, folder_id, path, sha256, size, modified_at)
             VALUES ('f1', 'd1', '/docs/f1', '00', 10, 1)",
            [],
        )
        .unwrap();
        conn.execute("INSERT INTO chunk (rowid, file_id, page, text) VALUES (1, 'f1', 1, 'legacy chunk')", []).unwrap();
        to_latest(&mut conn).unwrap();
        assert_eq!(version(&conn), i64::try_from(MIGRATIONS.len()).unwrap());
        let (text, ocr_used, ocr_conf): (String, bool, Option<u8>) = conn
            .query_row("SELECT text, ocr_used, ocr_confidence FROM chunk WHERE rowid = 1", [], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?))
            })
            .unwrap();
        assert_eq!((text.as_str(), ocr_used, ocr_conf), ("legacy chunk", false, None));
        conn.execute(
            "INSERT INTO ocr_run (run_id, source_file_id, doc_sha256, engine, languages_json, pages_total, pages_ocr, created_at)
             VALUES ('r1', 'f1', '00', 'rapidocr-onnxruntime', '[\"iso:fr\"]', 1, 1, 1)",
            [],
        )
        .unwrap();
        conn.execute("DELETE FROM source_file WHERE file_id = 'f1'", []).unwrap();
        let remaining: i64 = conn.query_row("SELECT count(*) FROM ocr_run", [], |r| r.get(0)).unwrap();
        assert_eq!(remaining, 0);
    }

    #[test]
    fn migration_0037_adds_requirement_review_and_tender_source_path() {
        let mut conn = connection();
        to_version(&mut conn, 36).unwrap();
        to_latest(&mut conn).unwrap();
        assert_eq!(version(&conn), i64::try_from(MIGRATIONS.len()).unwrap());
        conn.execute(
            "INSERT INTO requirement_review (tender_id, doc_id, req_id, reasons_json, critical_fields_json)
             VALUES ('t1', 'd1', 'r1', '[\"low_ocr_confidence\"]', '[]')",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO requirement_review (tender_id, doc_id, req_id, reasons_json, critical_fields_json)
             VALUES ('t2', 'd1', 'r1', '[\"ocr_text\"]', '[]')",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO tender_source_path (tender_id, doc_id, local_path, doc_sha256)
             VALUES ('t1', 'd1', '/local/tender.pdf', 'aa')",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO tender_source_path (tender_id, doc_id, local_path, doc_sha256)
             VALUES ('t2', 'd1', '/local/decoy.pdf', 'bb')",
            [],
        )
        .unwrap();
        let review_count: i64 = conn
            .query_row("SELECT count(*) FROM requirement_review WHERE tender_id = 't1' AND doc_id = 'd1'", [], |r| {
                r.get(0)
            })
            .unwrap();
        let path_count: i64 = conn
            .query_row("SELECT count(*) FROM tender_source_path WHERE tender_id = 't1' AND doc_id = 'd1'", [], |r| {
                r.get(0)
            })
            .unwrap();
        assert_eq!((review_count, path_count), (1, 1));
    }

    #[test]
    fn migration_0038_preserves_legacy_in_app_alerts_and_stores_detail_json() {
        let mut conn = connection();
        to_version(&mut conn, 37).unwrap();
        conn.execute(
            "INSERT INTO in_app_alert (alert_id, tender_id, code, recipient_key, summary, created_at, acknowledged_at, dedupe_key)
             VALUES ('a1', 't1', 'N-07', NULL, 'Legacy English summary', 1000, NULL, 'N-07/t1')",
            [],
        )
        .unwrap();

        to_latest(&mut conn).unwrap();
        assert_eq!(version(&conn), i64::try_from(MIGRATIONS.len()).unwrap());
        let (summary, detail_json): (String, Option<String>) = conn
            .query_row("SELECT summary, detail_json FROM in_app_alert WHERE alert_id = 'a1'", [], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })
            .unwrap();
        assert_eq!((summary.as_str(), detail_json), ("Legacy English summary", None));

        conn.execute(
            "INSERT INTO in_app_alert (alert_id, tender_id, code, recipient_key, summary, created_at, acknowledged_at, dedupe_key, detail_json)
             VALUES ('a2', 't1', 'N-07', NULL, 'N-07', 2000, NULL, 'N-07/t1/new', '{\"kind\":\"mandatory_gate_open\"}')",
            [],
        )
        .unwrap();
        let stored: Option<String> =
            conn.query_row("SELECT detail_json FROM in_app_alert WHERE alert_id = 'a2'", [], |r| r.get(0)).unwrap();
        assert_eq!(stored.as_deref(), Some(r#"{"kind":"mandatory_gate_open"}"#));
    }

    #[test]
    fn migration_0039_creates_decision_trail_tables_and_cascades_on_tender_delete() {
        let mut conn = connection();
        to_version(&mut conn, 38).unwrap();
        conn.execute(
            "INSERT INTO tender (tender_id, org_id, title, status, critical, key_epoch, created_at)
             VALUES ('t1', 'o1', 'Tender 1', 'draft', 0, 1, 1000)",
            [],
        )
        .unwrap();

        to_latest(&mut conn).unwrap();
        assert_eq!(version(&conn), i64::try_from(MIGRATIONS.len()).unwrap());
        conn.execute_batch(
            "INSERT INTO transferred_decision
                (tender_id, from_device_id, suggestion_id, step_index, req_id, text, origin, decision, decided_at, decided_by, reason, lead)
             VALUES ('t1', 'd1', 's1', 0, 'r1', 'Text', 'own_record', 'rejected', 1000, 'k1', 'Why', NULL);
             INSERT INTO imported_decision_trail (tender_id, signer_device_id, written_at)
             VALUES ('t1', 'd1', 1000);
             INSERT INTO decision_trail_outbox (tender_id, recipient_id, written_at, payload)
             VALUES ('t1', 'd2', 1001, X'0102');
             INSERT INTO sent_decision_trail (tender_id, last_written_at)
             VALUES ('t1', 1001);",
        )
        .unwrap();
        conn.execute("DELETE FROM tender WHERE tender_id = 't1'", []).unwrap();
        for table in ["transferred_decision", "imported_decision_trail", "decision_trail_outbox", "sent_decision_trail"]
        {
            let count: i64 = conn.query_row(&format!("SELECT count(*) FROM {table}"), [], |r| r.get(0)).unwrap();
            assert_eq!(count, 0, "{table}");
        }
    }
}
