//! End-to-end vertical-slice tests for Milestone 1 & Milestone 2 desktop wiring:
//! tender intake, addendum diff (E-03/N-08), deadline confirmation & .ics export (FR-30/N-02),
//! Q&A interrogation (FR-97/UC-14), real `release_bid` (FR-21/FR-35/FR-36/UC-09/E-04/N-10),
//! Heritage folder walker (FR-10/FR-11/UC-03/N-15), licensing (FR-70/FR-104/E-11/N-14),
//! app lock (FR-74), disk encryption (FR-101), Success Log (FR-50/FR-98/E-05), and audit export (C-14/FR-73).
#![allow(clippy::unwrap_used, reason = "a panic in a test is a failed assertion")]

mod common;

use common::{Team, hse_section, make_ready, open_tender};
use kotev_crypto::SigningKey;
use kotev_crypto::entropy::SeededEntropy;
use kotev_desktop::ErrorCode;
use kotev_domain::event::{EventBody, MissingItemOpened};
use kotev_domain::org::Package;
use kotev_domain::tender::{NonEmptyText, TenderStatus};
use kotev_licensing::{DeviceHash, Licence, LicenceStanding, issue};
use kotev_store::TenderOutcome;
use kotev_testkit::fixtures::{date, id, ts};

#[test]
fn fr_35_release_bid_seals_approval_writes_changelog_and_purges_release_on_shred() {
    let team = Team::enrolled();
    let wp = open_tender(&team);
    let authority = team.authority.app();
    make_ready(&team, wp);
    let released = authority.release_bid(wp).unwrap();
    assert_eq!(released.tender_status, TenderStatus::Approved);
    assert!(!released.blocked);
    let overview = authority.operations_overview(wp).unwrap();
    assert!(overview.in_app_alerts.iter().any(|a| a.code == "N-10"));
    let release_txt = authority.data_dir().join("releases").join(format!("{wp}-round-1.txt"));
    let release_docx = authority.data_dir().join("releases").join(format!("{wp}-round-1.docx"));
    assert!(!release_txt.exists(), "release bytes must stay encrypted inside SQLCipher, never plain on disk");
    assert!(!release_docx.exists());
    let stored_release = authority.release_file(wp, 1).unwrap().unwrap();
    assert_eq!(stored_release.format, "zip");
    assert_eq!(&stored_release.content[..2], b"PK");

    // Close as NoBid on an Approved tender: must NOT record submitted_at (MED-1).
    let entry = authority.record_outcome_and_archive(wp, TenderOutcome::NoBid, "No bid".into(), 100, 10).unwrap();
    assert!(entry.submitted_at.is_none());

    std::fs::create_dir_all(authority.data_dir().join("releases")).unwrap();
    std::fs::write(&release_txt, b"legacy").unwrap();

    authority.request_early_shred(wp, &team.kit[0], &team.kit[1]).unwrap();
    assert!(!release_txt.exists(), "shred must delete legacy release files under data_dir/releases");
    assert!(authority.release_file(wp, 1).unwrap().is_none(), "shred must purge encrypted release_file rows");
}

#[test]
fn c_11_department_lead_cannot_open_operations_overview_or_interrogate_other_departments() {
    let team = Team::enrolled();
    let wp = open_tender(&team);
    assert!(team.bid_manager.app().operations_overview(wp).is_ok());
    assert_eq!(team.hse_lead.app().operations_overview(wp).unwrap_err().code, ErrorCode::NotAllowed);

    let hse_hit = team.hse_lead.app().interrogate_tender_view(wp, "ISO 45001").unwrap();
    assert_ne!(hse_hit.status, "not_found");
    let finance_leak = team.hse_lead.app().interrogate_tender_view(wp, "bid security Nigerian naira").unwrap();
    assert_eq!(finance_leak.status, "not_found", "HSE lead must not interrogate Finance clauses");
}

#[test]
fn c_11_hybrid_embedder_never_receives_other_departments_clauses() {
    use std::io::{Read as _, Write as _};
    use std::net::TcpListener;
    use std::sync::{Arc, Mutex};

    let team = Team::enrolled();
    let wp = open_tender(&team);
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let captured = Arc::new(Mutex::new(Vec::<String>::new()));
    let captured_srv = Arc::clone(&captured);
    let server = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut raw = Vec::new();
        let mut buf = [0_u8; 4096];
        let header_end = loop {
            let n = stream.read(&mut buf).unwrap();
            assert!(n > 0, "unexpected EOF reading embedding request");
            raw.extend_from_slice(&buf[..n]);
            if let Some(pos) = raw.windows(4).position(|w| w == b"\r\n\r\n") {
                break pos + 4;
            }
        };
        let headers = String::from_utf8_lossy(&raw[..header_end]).to_ascii_lowercase();
        let content_len: usize =
            headers.lines().find_map(|line| line.strip_prefix("content-length:")).unwrap().trim().parse().unwrap();
        while raw.len() < header_end + content_len {
            let n = stream.read(&mut buf).unwrap();
            assert!(n > 0, "unexpected EOF reading embedding body");
            raw.extend_from_slice(&buf[..n]);
        }
        let body = String::from_utf8(raw[header_end..header_end + content_len].to_vec()).unwrap();
        let parsed: serde_json::Value = serde_json::from_str(&body).unwrap();
        let count = parsed["input"].as_array().unwrap().len();
        captured_srv.lock().unwrap().push(body);
        let data: Vec<_> =
            (0..count).map(|index| serde_json::json!({"index": index, "embedding": [1.0, 0.0]})).collect();
        let reply = serde_json::json!({ "data": data }).to_string();
        let http = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            reply.len(),
            reply
        );
        stream.write_all(http.as_bytes()).unwrap();
    });

    team.hse_lead.app().attach_mode_a(None, None, Some(format!("http://{addr}")), "c11-test-key".to_owned());
    let _ = team.hse_lead.app().interrogate_tender_view(wp, "Who supervises workplace precautions?").unwrap();
    server.join().unwrap();

    let bodies = captured.lock().unwrap();
    assert_eq!(bodies.len(), 1);
    let lowered = bodies[0].to_ascii_lowercase();
    assert!(lowered.contains("iso 45001"), "expected HSE clause in request body: {lowered}");
    assert!(!lowered.contains("naira"), "Finance clause leaked to embedder: {lowered}");
    assert!(!lowered.contains("bid security"), "Finance clause leaked to embedder: {lowered}");
}

struct RecordingEmbedder {
    addr: std::net::SocketAddr,
    stop: std::sync::Arc<std::sync::atomic::AtomicBool>,
    inputs: std::sync::Arc<std::sync::Mutex<Vec<Vec<String>>>>,
    server: std::thread::JoinHandle<()>,
}

fn spawn_recording_embedder() -> RecordingEmbedder {
    use std::io::{Read as _, Write as _};
    use std::net::TcpListener;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex};

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    listener.set_nonblocking(true).unwrap();
    let stop = Arc::new(AtomicBool::new(false));
    let inputs = Arc::new(Mutex::new(Vec::<Vec<String>>::new()));
    let stop_srv = Arc::clone(&stop);
    let inputs_srv = Arc::clone(&inputs);
    let server = std::thread::spawn(move || {
        while !stop_srv.load(Ordering::Relaxed) {
            match listener.accept() {
                Ok((mut stream, _)) => {
                    stream.set_nonblocking(false).unwrap();
                    let mut raw = Vec::new();
                    let mut buf = [0_u8; 4096];
                    let header_end = loop {
                        let n = stream.read(&mut buf).unwrap();
                        assert!(n > 0, "unexpected EOF reading embedding request");
                        raw.extend_from_slice(&buf[..n]);
                        if let Some(pos) = raw.windows(4).position(|w| w == b"\r\n\r\n") {
                            break pos + 4;
                        }
                    };
                    let headers = String::from_utf8_lossy(&raw[..header_end]).to_ascii_lowercase();
                    let content_len: usize = headers
                        .lines()
                        .find_map(|line| line.strip_prefix("content-length:"))
                        .unwrap()
                        .trim()
                        .parse()
                        .unwrap();
                    while raw.len() < header_end + content_len {
                        let n = stream.read(&mut buf).unwrap();
                        assert!(n > 0, "unexpected EOF reading embedding body");
                        raw.extend_from_slice(&buf[..n]);
                    }
                    let body = String::from_utf8(raw[header_end..header_end + content_len].to_vec()).unwrap();
                    let parsed: serde_json::Value = serde_json::from_str(&body).unwrap();
                    let batch: Vec<String> =
                        parsed["input"].as_array().unwrap().iter().map(|v| v.as_str().unwrap().to_owned()).collect();
                    let count = batch.len();
                    inputs_srv.lock().unwrap().push(batch);
                    let data: Vec<_> =
                        (0..count).map(|index| serde_json::json!({"index": index, "embedding": [1.0, 0.0]})).collect();
                    let reply = serde_json::json!({ "data": data }).to_string();
                    let http = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        reply.len(),
                        reply
                    );
                    stream.write_all(http.as_bytes()).unwrap();
                }
                Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => {
                    std::thread::sleep(std::time::Duration::from_millis(5));
                }
                Err(_) => break,
            }
        }
    });
    RecordingEmbedder { addr, stop, inputs, server }
}

#[test]
fn c_11_and_c_08_interrogation_cache_reuses_vectors_isolates_departments_and_purges_on_shred_and_lock() {
    use std::sync::atomic::Ordering;

    let team = Team::enrolled();
    let wp = open_tender(&team);
    let RecordingEmbedder { addr, stop, inputs, server } = spawn_recording_embedder();

    let hse = team.hse_lead.app();
    hse.attach_mode_a(None, None, Some(format!("http://{addr}")), "cache-test-key".to_owned());
    let _ = hse.interrogate_tender_view(wp, "Who supervises workplace precautions?").unwrap();
    let _ = hse.interrogate_tender_view(wp, "Who monitors jobsite precautions?").unwrap();

    hse.configure_app_lock("correct-horse-battery-staple", 5).unwrap();
    assert!(hse.lock_app_now().unwrap().locked);
    assert!(hse.unlock_app("correct-horse-battery-staple").unwrap());
    let _ = hse.interrogate_tender_view(wp, "Who monitors jobsite precautions?").unwrap();

    hse.attach_mode_a(None, None, Some(format!("http://{addr}")), "cache-test-key-2".to_owned());
    let _ = hse.interrogate_tender_view(wp, "Who monitors jobsite precautions?").unwrap();

    team.set_clocks("2027-02-01T10:20:00Z");
    assert!(hse.configure_app_lock("another-long-passphrase", 10).is_err());
    assert!(hse.store_is_sealed());
    assert!(hse.unlock_app("correct-horse-battery-staple").unwrap());
    let _ = hse.interrogate_tender_view(wp, "Who monitors jobsite precautions?").unwrap();

    let recorded_len = inputs.lock().unwrap().len();
    assert_eq!(recorded_len, 5);
    {
        let recorded = inputs.lock().unwrap();
        assert!(recorded[0].len() > 1, "cold query must embed eligible clauses: {:?}", recorded[0]);
        assert_eq!(
            recorded[1],
            vec!["Who monitors jobsite precautions?".to_owned()],
            "warm query must send question only"
        );
        assert!(recorded[2].len() > 1, "lock_app_now must purge cached clause vectors: {:?}", recorded[2]);
        assert!(recorded[3].len() > 1, "attach_mode_a must purge cached clause vectors: {:?}", recorded[3]);
        assert!(
            recorded[4].len() > 1,
            "idle-expired configure_app_lock must purge cached clause vectors: {:?}",
            recorded[4]
        );
        for batch in recorded.iter() {
            let joined = batch.join(" ").to_ascii_lowercase();
            assert!(!joined.contains("naira") && !joined.contains("bid security"), "Finance clause leaked: {joined}");
        }
    }

    let authority = team.authority.app();
    authority.attach_mode_a(None, None, Some(format!("http://{addr}")), "cache-auth-key".to_owned());
    let _ = authority.interrogate_tender_view(wp, "Who supervises workplace precautions?").unwrap();
    let _ = authority.interrogate_tender_view(wp, "Who monitors jobsite precautions?").unwrap();
    let before_shred_calls = inputs.lock().unwrap().len();
    assert_eq!(before_shred_calls, 7);
    assert_eq!(
        inputs.lock().unwrap()[6],
        vec!["Who monitors jobsite precautions?".to_owned()],
        "authority warm query must send question only"
    );

    make_ready(&team, wp);
    authority.release_bid(wp).unwrap();
    authority.record_outcome_and_archive(wp, TenderOutcome::NoBid, "Closed for shred".into(), 100, 10).unwrap();
    authority.request_early_shred(wp, &team.kit[0], &team.kit[1]).unwrap();
    assert!(authority.interrogate_tender_view(wp, "ISO 45001").is_err());
    assert!(authority.interrogate_tender_view(wp, "Who monitors jobsite precautions?").is_err());
    stop.store(true, Ordering::Relaxed);
    server.join().unwrap();
    assert_eq!(inputs.lock().unwrap().len(), before_shred_calls, "shredded tender must never call embedder");
}

#[test]
fn e_03_addendum_intake_diffs_clauses_and_raises_n_08() {
    let team = Team::enrolled();
    let wp = open_tender(&team);
    let authority = team.authority.app();
    let ingested = authority
        .ingest_document_text_view(
            wp,
            "ITT_Additional.md",
            None,
            "4.1 The contractor shall submit a valid ISO 14001 environmental certificate.",
        )
        .unwrap();
    assert!(ingested.requirements_added >= 1);

    let addendum = authority
        .ingest_document_text_view(
            wp,
            "Addendum_1.md",
            Some(ingested.doc_id),
            "Clause 4.1 is amended to read: The contractor shall submit ISO 14001:2015 and waste plan.",
        )
        .unwrap();
    assert!(addendum.requirements_added >= 1);
    let answer = authority.interrogate_tender_view(wp, "ISO 14001").unwrap();
    assert_ne!(answer.status, "not_found");
    let overview = authority.operations_overview(wp).unwrap();
    assert!(overview.in_app_alerts.iter().any(|a| a.code == "N-08"));
}

#[test]
fn fr_30_calendar_ics_export_and_deadline_revision_emit_n_02() {
    let team = Team::enrolled();
    let wp = open_tender(&team);
    let authority = team.authority.app();
    let ics = authority.export_calendar_ics(wp).unwrap();
    assert!(ics.contains("BEGIN:VCALENDAR"));
    assert!(ics.contains("BEGIN:VEVENT"));
    assert!(ics.contains("BEGIN:VALARM"));

    let updated = authority
        .confirm_or_change_deadline(wp, ts("2027-03-15T16:00:00Z").get(), "Africa/Lagos", "Portal upload")
        .unwrap();
    assert!(updated.deadline_confirmed);
    assert!(updated.in_app_alerts.iter().any(|a| a.code == "N-02"));
}

#[test]
fn fr_11_local_heritage_indexer_walks_allowed_folders_skips_private_and_emits_n_15() {
    let team = Team::enrolled();
    let wp = open_tender(&team);
    let authority = team.authority.app();
    let root = tempfile::tempdir().unwrap();
    let docs = root.path().join("PastBids");
    let personal = docs.join("Personal");
    std::fs::create_dir_all(&personal).unwrap();
    std::fs::write(docs.join("safety.md"), "ISO 45001 HSE safety management system manual.").unwrap();
    std::fs::write(personal.join("bank.txt"), "Private personal banking records.").unwrap();
    let canon = std::fs::canonicalize(&docs).unwrap();
    let folders = authority.save_heritage_folder_view(&canon.to_string_lossy(), true).unwrap();
    assert_eq!(folders.len(), 1);
    let summary = authority.run_heritage_index_view().unwrap();
    assert_eq!(summary.files_indexed, 1);
    assert_eq!(summary.files_skipped_private, 1);
    assert!(authority.operations_overview(wp).unwrap().in_app_alerts.iter().any(|a| a.code == "N-15"));
}

#[test]
fn e_11_offline_licence_verification_reports_challenge_and_expiry_n_14() {
    let team = Team::enrolled();
    let wp = open_tender(&team);
    let authority = team.authority.app();
    let challenge = authority.activation_challenge().unwrap();
    assert_eq!(challenge.split('-').count(), 12);
    let entropy = SeededEntropy::new(99);
    let vendor = SigningKey::generate(&entropy).unwrap();
    let licence = Licence {
        licence_id: id::<kotev_domain::ids::Uuid7>(500).into(),
        org_id: id(1),
        key_id: authority.actor().unwrap().key_id,
        device_hash: DeviceHash::of(authority.device_id()),
        package: Package::Core,
        expires_at: ts("2027-02-20T00:00:00Z"),
    };
    let signed = issue(&licence, &vendor).unwrap();
    let (_, standing) = authority.install_licence(&signed, &vendor.verifying_key()).unwrap().unwrap();
    assert_eq!(standing, LicenceStanding::ExpiresWithin30Days);
    let stored_check = authority.check_stored_licence(&vendor.verifying_key()).unwrap().unwrap().unwrap();
    assert_eq!(stored_check.1, LicenceStanding::ExpiresWithin30Days);
    assert!(authority.operations_overview(wp).unwrap().in_app_alerts.iter().any(|a| a.code == "N-14"));

    let auth_key = authority.actor().unwrap().key_id;
    authority
        .save_notification_address(&kotev_store::StoredNotificationAddress {
            recipient_key: auth_key,
            email: Some("authority@example.test".to_owned()),
            push_endpoint: Some("kotev-authority".to_owned()),
            sms_number: Some("+2348005550101".to_owned()),
            time_zone: "Africa/Lagos".to_owned(),
            bid_manager: false,
            updated_at: ts("2027-02-01T10:00:00Z"),
        })
        .unwrap();
    let addrs = authority.notification_addresses().unwrap();
    assert_eq!(
        addrs.get(&(auth_key, kotev_domain::tender::Channel::Email)).map(String::as_str),
        Some("authority@example.test")
    );
    assert_eq!(
        addrs.get(&(auth_key, kotev_domain::tender::Channel::Push)).map(String::as_str),
        Some("kotev-authority")
    );
    assert_eq!(addrs.get(&(auth_key, kotev_domain::tender::Channel::Sms)).map(String::as_str), Some("+2348005550101"));
}

#[test]
fn fr_74_app_lock_and_fr_101_disk_encryption_posture_work_end_to_end() {
    let team = Team::enrolled();
    let wp = open_tender(&team);
    let authority = team.authority.app();
    let configured = authority.app_lock_action_view("configure", Some("kotev-pilot-2026"), Some(15)).unwrap();
    assert!(configured.configured && !configured.locked);
    assert!(authority.ensure_unlocked().is_ok());

    assert!(authority.app_lock_action_view("lock", None, None).unwrap().locked);
    assert!(authority.store_is_sealed(), "locking app must seal file-backed SQLCipher connection");
    assert!(authority.release_file(wp, 1).is_err(), "sealed SQLCipher store must refuse reads while locked");
    assert_eq!(authority.ensure_unlocked().unwrap_err().code, ErrorCode::Denied);
    assert_eq!(
        authority.app_lock_action_view("configure", Some("attacker-passcode"), Some(60)).unwrap_err().code,
        ErrorCode::Denied,
        "cannot overwrite passcode while locked"
    );
    assert!(authority.app_lock_action_view("unlock", Some("wrong-passcode"), None).is_err());
    assert!(!authority.app_lock_action_view("unlock", Some("kotev-pilot-2026"), None).unwrap().locked);
    assert!(!authority.store_is_sealed(), "unlocking with valid Argon2id passcode must reopen SQLCipher");
    assert!(authority.release_file(wp, 1).is_ok());

    // Activity resets idle timeout: +10m stays unlocked and touches, +20m (10m since touch) stays unlocked,
    // passive polling (`check_unlocked`) at +28m does NOT extend the timer, so +36m (16m since last active touch,
    // 8m since passive poll) locks automatically.
    team.set_clocks("2027-02-01T10:10:00Z");
    assert!(authority.ensure_unlocked().is_ok());
    team.set_clocks("2027-02-01T10:20:00Z");
    assert!(authority.ensure_unlocked().is_ok());
    team.set_clocks("2027-02-01T10:28:00Z");
    assert!(authority.check_unlocked().is_ok());
    team.set_clocks("2027-02-01T10:36:00Z");
    assert_eq!(authority.check_unlocked().unwrap_err().code, ErrorCode::Denied);
    assert_eq!(authority.ensure_unlocked().unwrap_err().code, ErrorCode::Denied);

    let _ = authority.app_lock_action_view("unlock", Some("kotev-pilot-2026"), None).unwrap();
    let overview = authority.operations_overview(wp).unwrap();
    assert_ne!(overview.disk_encryption.method, "");
}

#[test]
fn fr_98_outcome_success_log_overdue_n_09_critical_flag_and_signed_audit_export() {
    let team = Team::enrolled();
    let wp = open_tender(&team);
    let authority = team.authority.app();
    let desk = authority.authority_desk(wp).unwrap();
    let req_id = desk.readiness.sections.iter().flat_map(|s| &s.lines).next().unwrap().req_id;
    authority
        .execute(
            wp,
            EventBody::MissingItemOpened(MissingItemOpened {
                item_id: id(600),
                req_id,
                brief: NonEmptyText::new("Updated tax clearance").unwrap(),
                required_format: None,
                standard_ref: None,
                source_hint: None,
                owner_key_id: team.hse_lead.app().actor().unwrap().key_id,
                due_date: Some(date("2027-01-15")),
            }),
        )
        .unwrap();
    let _ = hse_section();
    team.set_clocks("2027-03-04T09:00:00Z");
    assert!(authority.operations_overview(wp).unwrap().in_app_alerts.iter().any(|a| a.code == "N-09"));

    let crit = authority.toggle_critical_flag_view(wp, true).unwrap();
    assert!(crit.critical);
    assert!(authority.record_outcome_view(wp, "won", "Too early", 140, 22).is_err());
    make_ready(&team, wp);
    assert_eq!(authority.release_bid(wp).unwrap().tender_status, TenderStatus::Approved);

    let archived = authority.record_outcome_view(wp, "won", "Strong technical and HSE score", 140, 22).unwrap();
    assert_eq!(archived.success_log.len(), 1);
    assert_eq!(archived.success_log[0].hours_saved, 118);
    assert!(archived.audit_chain_valid);
    assert!(!archived.in_app_alerts.iter().any(|a| a.code == "N-09"), "nothing is missing in a closed bid");

    let audit_json = authority.export_audit_log_json().unwrap();
    assert!(audit_json.contains("\"records\"") && audit_json.contains("\"signature\""));
}

#[test]
fn fr_74_window_tick_skips_sealed_store_reloads_addresses_after_unlock_and_headless_stays_unsealed() {
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    use kotev_app::ports::{NotificationRoute, PortResult};
    use kotev_deadline::delivery::Route;
    use kotev_desktop::App;
    use kotev_desktop::reminders::{Addresses, WindowTick};
    use kotev_domain::notification::ExternalPayload;
    use kotev_domain::tender::Channel;
    use kotev_store::StoredNotificationAddress;

    #[derive(Default)]
    struct CaptureEmailRoute {
        sent: Mutex<Vec<String>>,
    }

    impl NotificationRoute for CaptureEmailRoute {
        fn channel(&self) -> Channel {
            Channel::Email
        }

        fn send(&self, to: &str, _payload: &ExternalPayload) -> PortResult<String> {
            self.sent.lock().unwrap().push(to.to_owned());
            Ok("msg-live-1".to_owned())
        }
    }

    let mut team = Team::enrolled();
    let wp = open_tender(&team);
    let auth_key = team.authority.app().actor().unwrap().key_id;
    team.authority.app().app_lock_action_view("configure", Some("kotev-pilot-2026"), Some(15)).unwrap();
    assert!(team.authority.app().app_lock_action_view("lock", None, None).unwrap().locked);
    assert!(team.authority.app().store_is_sealed());

    // Restarting via App::open keeps SQLCipher sealed when App Lock is configured;
    // restarting via App::open_headless leaves it open for Layer 3 --deliver-due.
    let cfg = team.authority.config();
    let platform = team.authority.platform();
    team.authority.app = None;
    {
        let headless = App::open_headless(&cfg, platform).unwrap();
        assert!(!headless.store_is_sealed(), "headless --deliver-due must stay unsealed when App Lock is configured");
    }
    let authority = Arc::new(App::open(&cfg, team.authority.platform()).unwrap());
    assert!(authority.store_is_sealed(), "UI App::open must seal SQLCipher on startup when App Lock is configured");

    let route = Arc::new(CaptureEmailRoute::default());
    let routes: Vec<(Route, Arc<dyn NotificationRoute>)> = vec![(Route::Email, route.clone())];
    let sealed_tick =
        WindowTick::start(Arc::clone(&authority), Duration::from_millis(15), routes.clone(), Addresses::new()).unwrap();
    std::thread::sleep(Duration::from_millis(75));
    sealed_tick.stop();

    assert!(!authority.app_lock_action_view("unlock", Some("kotev-pilot-2026"), None).unwrap().locked);
    assert!(
        authority.sync_status().unwrap().last_pass.is_none(),
        "WindowTick must skip passes while sealed instead of poisoning sync_status with Denied"
    );

    let live_tick =
        WindowTick::start(Arc::clone(&authority), Duration::from_millis(20), routes, Addresses::new()).unwrap();
    let mut planned = false;
    for _ in 0..400 {
        if !authority.reminders(wp).unwrap().is_empty() {
            planned = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    assert!(planned, "WindowTick must plan reminders on its initial unlocked pass");

    authority
        .save_notification_address(&StoredNotificationAddress {
            recipient_key: auth_key,
            email: Some("live-authority@example.test".to_owned()),
            push_endpoint: None,
            sms_number: None,
            time_zone: "Africa/Lagos".to_owned(),
            bid_manager: false,
            updated_at: ts("2027-02-01T10:05:00Z"),
        })
        .unwrap();
    // Step 1: advance past the 15-minute idle timeout (still well before D-7) without user activity:
    // WindowTick must seal SQLCipher on idle expiry even when no UI query polls check_unlocked().
    team.set_clocks("2027-02-01T10:20:00Z");
    let mut sealed_by_idle = false;
    for _ in 0..400 {
        if authority.store_is_sealed() {
            sealed_by_idle = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    assert!(sealed_by_idle, "WindowTick must enforce FR-74 idle timeout and seal SQLCipher even when minimized");

    // Step 2: once sealed, advance to D-7 + 1 minute and confirm multiple ticks send nothing while idle-sealed.
    team.set_clocks("2027-03-03T15:01:00Z");
    std::thread::sleep(Duration::from_millis(100));
    assert!(route.sent.lock().unwrap().is_empty(), "sealed idle app must not read store or send reminders");

    // Step 3: once the user unlocks, the already-running WindowTick resumes and delivers to the newly saved address.
    assert!(!authority.app_lock_action_view("unlock", Some("kotev-pilot-2026"), None).unwrap().locked);
    let mut delivered = false;
    for _ in 0..400 {
        if route.sent.lock().unwrap().len() >= 2 {
            delivered = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    live_tick.stop();
    assert!(delivered, "WindowTick must dynamically reload newly saved addresses after unlock");
    assert_eq!(
        route.sent.lock().unwrap().as_slice(),
        ["live-authority@example.test", "live-authority@example.test"],
        "the due email, then the Authority email"
    );
    assert!(authority.sync_status().unwrap().last_pass.is_some_and(|pass| pass.failure.is_none()));
}

#[test]
fn app_worker_client_reuses_single_shared_worker_and_stops_on_lock() {
    use kotev_app::ports::DocumentParser as _;

    let team = Team::enrolled();
    let app = team.authority.app();
    let first = app.worker_client().expect("worker should be configured");
    let second = app.worker_client().expect("worker should be reused");
    assert!(std::sync::Arc::ptr_eq(&first, &second), "App must share a single WorkerClient instance");

    let doc_dir = tempfile::tempdir().unwrap();
    let sample = doc_dir.path().join("sample.txt");
    std::fs::write(&sample, "The contractor shall supply ISO 9001.").unwrap();

    let _ = first.preflight(&sample).unwrap();
    assert!(first.is_worker_running());

    app.configure_app_lock("correct-horse-battery-staple", 5).unwrap();
    assert!(app.lock_app_now().unwrap().locked);
    assert!(!first.is_worker_running(), "lock_app_now must stop running worker subprocess");
    assert!(app.unlock_app("correct-horse-battery-staple").unwrap());

    let _ = first.preflight(&sample).unwrap();
    assert!(first.is_worker_running());
    app.attach_mode_a(Some("http://127.0.0.1:18999".to_owned()), None, None, "gen-key".to_owned());
    let view = app.final_polish(open_tender(&team)).unwrap();
    assert!(view.local_ai);
    assert!(first.is_worker_running(), "read-only local_ai probe must not evict the parsing worker");
}

#[test]
fn c_14_scanned_tender_ingest_records_ocr_provenance_ledger_and_audit_entry() {
    use kotev_app::ports::{BlockKind, NormalizedBbox, OcrProvenance, PageBlock, PageKind, ParsedDocument, ParsedPage};
    use kotev_domain::tender::{DocKind, NonEmptyText, PageNo, ReadabilityReport};

    let team = Team::enrolled();
    let wp = open_tender(&team);
    let app = team.authority.app();
    let text = "4.1 The Contractor shall hold a valid ISO 9001 certificate.".to_owned();
    let manifest_sha = kotev_testkit::fixtures::sha(99);
    let parsed = ParsedDocument {
        sha256: kotev_testkit::fixtures::sha(77),
        pages: vec![ParsedPage {
            number: PageNo::new(1).unwrap(),
            text: text.clone(),
            heading_path: vec!["4 Quality".to_owned()],
            ocr_used: true,
            ocr_confidence: Some(86),
            page_kind: PageKind::Scan,
            blocks: vec![PageBlock {
                kind: BlockKind::Paragraph,
                char_start: 0,
                char_end: u32::try_from(text.chars().count()).unwrap(),
                bbox: NormalizedBbox::new(1_000, 2_000, 9_000, 3_000),
                confidence: Some(86),
            }],
        }],
        margins: String::new(),
        ocr_provenance: Some(OcrProvenance {
            engine: "rapidocr-onnxruntime".to_owned(),
            model_manifest_sha256: Some(manifest_sha.clone()),
            languages: vec!["iso:fr".to_owned()],
            pages_ocr: 1,
            mean_confidence: Some(86),
            min_confidence: Some(86),
        }),
    };
    let readability = ReadabilityReport {
        pages_scanned: 1,
        pages_unreadable: 0,
        password_protected: false,
        ocr_confidence: Some(86),
    };
    let (doc_id, _, _) = app
        .ingest_tender_document(
            wp,
            NonEmptyText::new("scanned_itt.pdf").unwrap(),
            DocKind::Main,
            &parsed,
            readability,
            None,
        )
        .unwrap();

    let prov = app.tender_page_provenance(wp, doc_id, PageNo::new(1).unwrap()).unwrap().unwrap();
    assert!(prov.ocr_used);
    assert_eq!(prov.ocr_confidence, Some(86));
    assert_eq!(prov.page_kind, PageKind::Scan);
    assert!(prov.blocks_json.as_deref().is_some_and(|raw| raw.contains("\"paragraph\"")));

    let runs = app.ocr_runs_for_tender(wp).unwrap();
    assert_eq!(runs.len(), 1);
    assert_eq!(runs[0].engine, "rapidocr-onnxruntime");
    assert_eq!(runs[0].model_manifest_sha256, Some(manifest_sha));
    assert_eq!(runs[0].min_confidence, Some(86));

    app.verify_audit_log().unwrap();
    let exported = String::from_utf8(app.export_audit_log().unwrap()).unwrap();
    assert!(exported.contains("OcrRunCompleted"));
    assert!(exported.contains(&doc_id.to_string()));
    assert!(!exported.contains("scanned_itt.pdf"));
    assert!(!exported.contains("ISO 9001"));
}

fn find_python3() -> Option<std::path::PathBuf> {
    let venv = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(if cfg!(windows) {
        "../../../worker/.venv/Scripts/python.exe"
    } else {
        "../../../worker/.venv/bin/python"
    });
    if venv.is_file() {
        return Some(venv);
    }
    for bin in ["python3", "python"] {
        if std::process::Command::new(bin)
            .args(["-c", "import sys; assert sys.version_info[0] == 3"])
            .output()
            .is_ok_and(|out| out.status.success())
        {
            return Some(std::path::PathBuf::from(bin));
        }
    }
    None
}

fn install_crop_worker_stub(team: &mut Team) {
    let stub = team.root.path().join("crop_worker_stub.py");
    std::fs::write(
        &stub,
        r#"import base64, hashlib, json, sys
png = base64.b64decode("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==")
for line in sys.stdin:
    req = json.loads(line)
    rid = req["id"]
    if req["method"] == "render_crop":
        res = {"png_base64": base64.b64encode(png).decode(), "width": 1, "height": 1, "sha256": hashlib.sha256(png).hexdigest()}
    else:
        res = {}
    sys.stdout.write(json.dumps({"jsonrpc": "2.0", "id": rid, "result": res}) + "\n")
    sys.stdout.flush()
"#,
    )
    .unwrap();
    let settings = serde_json::json!({
        "workpack_dir": team.authority.config().workpack_dir,
        "worker_program": find_python3().unwrap(),
        "worker_args": [stub],
    });
    std::fs::write(team.authority.data_dir.join("settings.json"), settings.to_string()).unwrap();
    team.authority.restart();
}

fn assert_crop_enforces_c_11_and_returns_verified_png(
    authority: &kotev_desktop::App,
    lead: &kotev_desktop::App,
    doc_id: kotev_domain::ids::DocId,
    pdf_path: &std::path::Path,
) {
    use kotev_app::ports::NormalizedBbox;
    use kotev_domain::tender::PageNo;

    let crop_bbox = NormalizedBbox::new(1_000, 2_000, 8_200, 3_500).unwrap();
    let page = PageNo::new(1).unwrap();
    assert_eq!(lead.render_source_crop(doc_id, page, crop_bbox, Some(640)).unwrap_err().code, ErrorCode::NotAllowed);
    let unknown_doc: kotev_domain::ids::DocId = id(999_999);
    assert_eq!(
        lead.render_source_crop(unknown_doc, page, crop_bbox, Some(640)).unwrap_err().code,
        ErrorCode::NotAllowed
    );

    let crop = authority.render_source_crop(doc_id, page, crop_bbox, Some(640)).unwrap();
    assert_eq!((crop.doc_id, crop.page, crop.width, crop.height), (doc_id, page, 1, 1));
    assert_eq!(crop.bbox, [1_000, 2_000, 8_200, 3_500]);
    assert!(crop.png_base64.starts_with("iVBORw0KGgo"));

    std::fs::write(pdf_path, b"%PDF-1.4\ntampered bytes\n").unwrap();
    assert_eq!(authority.render_source_crop(doc_id, page, crop_bbox, Some(640)).unwrap_err().code, ErrorCode::Conflict);
}

#[test]
fn stage3_persists_extraction_review_and_critical_fields_into_source_page_and_enforces_c_11_on_crop() {
    use kotev_app::ports::{BlockKind, NormalizedBbox, PageBlock, PageKind, ParsedDocument, ParsedPage};
    use kotev_domain::tender::{DocKind, PageNo, ReadabilityReport, Sha256Hex};
    use sha2::{Digest as _, Sha256};

    let mut team = Team::enrolled();
    let wp = open_tender(&team);
    install_crop_worker_stub(&mut team);
    let authority = team.authority.app();
    let lead = team.hse_lead.app();

    let pdf_path = team.root.path().join("scanned_lookalike.pdf");
    let pdf_bytes = b"%PDF-1.4\nstage3 original bytes\n";
    std::fs::write(&pdf_path, pdf_bytes).unwrap();
    let pdf_sha = Sha256Hex::parse(&hex::encode(Sha256::digest(pdf_bytes))).unwrap();

    let line1 = "4.1 The Contractor shall  maintain HSE require-";
    let line2 = "ments to IS0 45OO1 and post USD 5,OOO.";
    let text = format!("{line1}\n{line2}");
    let split_at = u32::try_from(line1.chars().count() + 1).unwrap();
    let total_chars = u32::try_from(text.chars().count()).unwrap();
    let parsed = ParsedDocument {
        sha256: pdf_sha.clone(),
        pages: vec![ParsedPage {
            number: PageNo::new(1).unwrap(),
            text,
            heading_path: vec!["4 Safety".to_owned()],
            ocr_used: true,
            ocr_confidence: Some(74),
            page_kind: PageKind::Scan,
            blocks: vec![
                PageBlock {
                    kind: BlockKind::Paragraph,
                    char_start: 0,
                    char_end: split_at,
                    bbox: NormalizedBbox::new(1_000, 2_000, 8_000, 2_700),
                    confidence: Some(74),
                },
                PageBlock {
                    kind: BlockKind::Paragraph,
                    char_start: split_at,
                    char_end: total_chars,
                    bbox: NormalizedBbox::new(1_000, 2_800, 8_200, 3_500),
                    confidence: Some(74),
                },
            ],
        }],
        margins: String::new(),
        ocr_provenance: None,
    };
    let readability = ReadabilityReport {
        pages_scanned: 1,
        pages_unreadable: 0,
        password_protected: false,
        ocr_confidence: Some(74),
    };
    let (doc_id, added, _) = authority
        .ingest_tender_document_input(kotev_desktop::app::TenderDocumentInput {
            workpack_id: wp,
            file_name: NonEmptyText::new("scanned_lookalike.pdf").unwrap(),
            kind: DocKind::Main,
            parsed: &parsed,
            readability,
            model: None,
            local_path: Some(&pdf_path),
        })
        .unwrap();
    assert!(added >= 1);
    team.sync_all();

    let auth_page = authority.source_page(doc_id, PageNo::new(1).unwrap()).unwrap();
    assert_eq!(auth_page.page_kind, Some("scan"));
    assert!(auth_page.page_ocr_used);
    assert_eq!(auth_page.page_ocr_confidence, Some(74));
    assert!(auth_page.can_render_crop);
    let clause = auth_page.clauses.iter().find(|c| c.quote.as_str().contains("IS0 45OO1")).unwrap();
    for expected in ["ocr_text", "low_ocr_confidence", "critical_field_lookalike"] {
        assert!(
            clause.review_reasons.iter().any(|r| r == expected),
            "missing {expected} in {:?}",
            clause.review_reasons
        );
    }
    assert!(clause.critical_fields.iter().any(|f| f.value.as_str() == "IS0 45OO1" && f.lookalike));
    assert!(clause.critical_fields.iter().any(|f| f.value.as_str() == "USD 5,OOO" && f.lookalike));
    assert_eq!(clause.crop_bbox, Some([1_000, 2_000, 8_200, 3_500]));

    let lead_page = lead.source_page(doc_id, PageNo::new(1).unwrap()).unwrap();
    assert!(lead_page.page_text.is_none());
    assert!(!lead_page.can_render_crop);
    assert!(lead_page.page_kind.is_none());
    assert!(!lead_page.page_ocr_used);
    assert_eq!(lead_page.page_ocr_confidence, None);
    let lead_clause = lead_page.clauses.iter().find(|c| c.quote.as_str().contains("IS0 45OO1")).unwrap();
    assert!(lead_clause.crop_bbox.is_none());
    assert!(lead_clause.review_reasons.iter().any(|r| r == "critical_field_lookalike"));

    assert_crop_enforces_c_11_and_returns_verified_png(authority, lead, doc_id, &pdf_path);
    assert_scanned_heritage_ocr_propagates(team.root.path(), lead, wp);
    assert_corrupt_source_json_is_rejected(&team.authority, doc_id, PageNo::new(1).unwrap());
}

fn assert_corrupt_source_json_is_rejected(
    pc: &common::Pc,
    doc_id: kotev_domain::ids::DocId,
    page: kotev_domain::tender::PageNo,
) {
    use kotev_desktop::secrets::{SecretName, SecretStore as _};

    let key = pc.secrets.load(SecretName::StoreKey).unwrap().unwrap();
    let hex_key = hex::encode(&key);
    let conn = rusqlite::Connection::open(pc.data_dir.join("kotev.db")).unwrap();
    conn.execute_batch(&format!("PRAGMA key = \"x'{hex_key}'\";")).unwrap();

    let orig_blocks: Option<String> = conn
        .query_row(
            "SELECT blocks_json FROM tender_page WHERE doc_id = ?1 AND page = ?2",
            rusqlite::params![doc_id.to_string(), page.get()],
            |row| row.get(0),
        )
        .unwrap();
    conn.execute(
        "UPDATE tender_page SET blocks_json = '{not-json' WHERE doc_id = ?1 AND page = ?2",
        rusqlite::params![doc_id.to_string(), page.get()],
    )
    .unwrap();
    assert_eq!(pc.app().source_page(doc_id, page).unwrap_err().code, ErrorCode::Corrupt);

    conn.execute(
        "UPDATE tender_page SET blocks_json = ?1 WHERE doc_id = ?2 AND page = ?3",
        rusqlite::params![orig_blocks, doc_id.to_string(), page.get()],
    )
    .unwrap();
    conn.execute(
        "UPDATE requirement_review SET critical_fields_json = '[{\"kind\":\"unknown\",\"value\":\"x\",\"lookalike\":false}]' WHERE doc_id = ?1",
        rusqlite::params![doc_id.to_string()],
    )
    .unwrap();
    assert_eq!(pc.app().source_page(doc_id, page).unwrap_err().code, ErrorCode::Corrupt);
}

fn assert_scanned_heritage_ocr_propagates(
    root: &std::path::Path,
    lead: &kotev_desktop::App,
    wp: kotev_domain::ids::WorkpackId,
) {
    use kotev_domain::tender::PageNo;
    use kotev_store::{NewChunk, SourceFile};

    let cert_sha = kotev_testkit::fixtures::sha(88);
    let cert_path = root.join("scanned_iso.pdf");
    let cert_heading = ["Quality".to_owned()];
    lead.index_local_file(
        &SourceFile {
            file_id: id(950),
            folder_id: id(951),
            path: &cert_path,
            sha256: &cert_sha,
            size: 128,
            modified_at: ts("2027-02-01T08:00:00Z"),
            margins: "",
        },
        &[NewChunk {
            page: Some(PageNo::MIN),
            heading_path: &cert_heading,
            text: "Scanned ISO 9001 quality management certificate for onshore pipelines.",
            goes_on: false,
            ocr_used: true,
            ocr_confidence: Some(78),
            embedding: None,
        }],
    )
    .unwrap();
    let found = lead.heritage_search(wp, "ISO 9001").unwrap();
    let hit = found.hits.iter().find(|h| h.title.as_str() == "scanned_iso.pdf").unwrap();
    assert!(hit.ocr_used);
    assert_eq!(hit.ocr_confidence, Some(78));
}
