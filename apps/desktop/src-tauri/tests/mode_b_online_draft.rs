//! Mode B, in a build that has it. `mode_b_absent.rs` covers the standard build.
#![cfg(feature = "mode-b")]

#[expect(clippy::unwrap_used, reason = "shared test helpers outside #[test] bodies")]
mod common;

use std::io::{Read as _, Write as _};
use std::net::{TcpListener, TcpStream};
use std::thread;

use common::{Team, finance_section, gate, hse_section, open_tender};
use kotev_desktop::ErrorCode;
use kotev_desktop::mode_b::{
    ConfigureModeBInput, GenerateOnlineDraftInput, ModeBReadiness, OnlineDraftReason, contains_never_send,
    redact_excerpt,
};

fn loopback_is_up() -> bool {
    TcpListener::bind("127.0.0.1:0").and_then(|l| l.local_addr().and_then(TcpStream::connect)).is_ok()
}

#[expect(clippy::unwrap_used, reason = "test helper outside #[test] body")]
fn spawn_mock_mode_b_server(expected_bearer: &str, response_json: &str) -> (String, thread::JoinHandle<String>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let bearer = expected_bearer.to_owned();
    let body_json = response_json.to_owned();
    let handle = thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut buf = Vec::new();
        let mut chunk = [0u8; 4096];
        let mut content_length = 0usize;
        let mut header_end = None;
        loop {
            let n = stream.read(&mut chunk).unwrap();
            if n == 0 {
                break;
            }
            buf.extend_from_slice(&chunk[..n]);
            if header_end.is_none()
                && let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n")
            {
                header_end = Some(pos + 4);
                let headers_str = String::from_utf8_lossy(&buf[..pos]);
                for line in headers_str.lines() {
                    if let Some((k, v)) = line.split_once(':')
                        && k.trim().eq_ignore_ascii_case("content-length")
                    {
                        content_length = v.trim().parse().unwrap_or(0);
                    }
                }
            }
            if let Some(end) = header_end
                && buf.len() >= end + content_length
            {
                break;
            }
        }
        let req_text = String::from_utf8_lossy(&buf).into_owned();
        assert!(req_text.contains(&format!("authorization: Bearer {bearer}")), "missing auth header: {req_text}");
        let chat_payload = serde_json::json!({
            "choices": [{
                "message": { "content": body_json }
            }]
        })
        .to_string();
        let http_reply = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            chat_payload.len(),
            chat_payload
        );
        stream.write_all(http_reply.as_bytes()).unwrap();
        stream.flush().unwrap();
        req_text
    });
    (format!("http://{addr}/v1"), handle)
}

#[test]
fn c_13_redaction_strips_paths_emails_phones_amounts_and_flags_never_send() {
    let raw = "Draft from /home/user/vault/bid.pdf D:/bids/cost.xlsx file:///srv/a.pdf ~/sec/b.pdf \
        path=/opt/x/c.pdf C:\\Users\\Alice Smith\\bid.pdf contact ops@example.com \
        +234 809 123 4567 08091234567 $ 250,000 USD250,000 usd 12000 250,000 USD 250,000 € 10.0.0.5";
    let (redacted, count) = redact_excerpt(raw);
    assert_eq!(count, 15);
    for leaked in [
        "/home/user/vault",
        "D:/bids/cost.xlsx",
        "file:///srv/a.pdf",
        "~/sec/b.pdf",
        "/opt/x/c.pdf",
        "Alice",
        "Smith\\bid.pdf",
        "ops@example.com",
        "+234 809",
        "08091234567",
        "$ 250,000",
        "USD250,000",
        "usd 12000",
        "250,000 USD",
        "250,000 €",
        "10.0.0.5",
    ] {
        assert!(!redacted.contains(leaked), "leaked {leaked} in {redacted}");
    }
    assert_eq!(redact_excerpt(&redacted).1, 0);

    assert!(contains_never_send("Attached curriculum vitae and bank account details"));
    assert!(contains_never_send("See unit rate in price schedule"));
    assert!(contains_never_send("Submit CV and BoQ with TIN"));
    assert!(contains_never_send("Bordereau des prix et carte d’identité avec compte bancaire"));
    assert!(contains_never_send("carte d’identité"));
    assert!(!contains_never_send("HSE management plan per ISO 45001:2018"));
}

fn cfg<'a>(mode_a_lock: bool, base_url: &'a str, api_key: Option<&'a str>) -> ConfigureModeBInput<'a> {
    ConfigureModeBInput {
        mode_a_lock,
        provider_name: Some("Verified Cloud Gateway"),
        base_url: Some(base_url),
        model: Some("Qwen3-32B-Instruct"),
        api_key,
        contract_verified: true,
    }
}

#[test]
fn c_13_fr_71_fr_102_c_11_online_draft_refuses_unauthorized_locked_insecure_and_never_send() {
    let team = Team::enrolled();
    let wp = open_tender(&team);
    let authority = team.authority.app();
    let lead = team.hse_lead.app();
    let hse_req = gate(&team.hse_lead, hse_section());
    let finance_req = common::requirements_of(&team.finance_lead, finance_section())[0].req_id;

    let initial = authority.mode_b_status().unwrap();
    assert_eq!(initial.readiness, ModeBReadiness::Unconfigured);
    assert!(!initial.contract_verified && !initial.mode_a_lock);

    assert_eq!(
        lead.configure_mode_b(cfg(false, "https://llm.example.com/v1", Some("secret-key"))).unwrap_err().code,
        ErrorCode::NotAllowed
    );
    for bad_url in [
        "http://llm.example.com/v1",
        "http://localhost:8000/v1",
        "https://user:secret@llm.example.com/v1",
        "https://llm.example.com/v1?api_key=abc",
        "https://llm.example.com/v1#frag",
    ] {
        assert_eq!(
            authority.configure_mode_b(cfg(false, bad_url, Some("secret-key"))).unwrap_err().code,
            ErrorCode::Invalid
        );
    }
    assert_eq!(
        lead.preview_online_draft(wp, finance_req, OnlineDraftReason::InsufficientLocal, None, None).unwrap_err().code,
        ErrorCode::NotAllowed
    );

    let locked =
        authority.configure_mode_b(cfg(true, "https://llm.example.com/v1", Some("kotev-mode-b-test-token"))).unwrap();
    assert_eq!(locked.readiness, ModeBReadiness::LockedModeA);

    let locked_preview =
        authority.preview_online_draft(wp, hse_req, OnlineDraftReason::OutdatedLocal, None, None).unwrap();
    assert_eq!(locked_preview.blocked_reason, Some("mode_a_locked"));
    assert_eq!(
        authority
            .generate_online_draft(&GenerateOnlineDraftInput {
                tender_id: wp,
                req_id: hse_req,
                reason: OnlineDraftReason::OutdatedLocal,
                redacted_excerpt: &locked_preview.redacted_excerpt,
                expected_excerpt_hash: locked_preview.excerpt_hash.clone(),
                redactions: locked_preview.redactions,
                preview_confirmed: true,
                save_as_suggestion: false,
            })
            .unwrap_err()
            .code,
        ErrorCode::Refused
    );

    authority.configure_mode_b(cfg(false, "https://llm.example.com/v1", None)).unwrap();

    let forged_excerpt = "Direct unpreviewed send with /home/user/secret.pdf";
    assert_eq!(
        authority
            .generate_online_draft(&GenerateOnlineDraftInput {
                tender_id: wp,
                req_id: hse_req,
                reason: OnlineDraftReason::FlawedLocal,
                redacted_excerpt: forged_excerpt,
                expected_excerpt_hash: kotev_ai::excerpt_hash(forged_excerpt),
                redactions: 0,
                preview_confirmed: true,
                save_as_suggestion: false,
            })
            .unwrap_err()
            .code,
        ErrorCode::Refused
    );

    let never_send_preview = authority
        .preview_online_draft(
            wp,
            hse_req,
            OnlineDraftReason::FlawedLocal,
            Some("Old draft quoting confidential pricing and passport details"),
            None,
        )
        .unwrap();
    assert!(never_send_preview.includes_never_send_item);
    assert_eq!(never_send_preview.blocked_reason, Some("never_send_item"));
    assert_eq!(
        authority
            .generate_online_draft(&GenerateOnlineDraftInput {
                tender_id: wp,
                req_id: hse_req,
                reason: OnlineDraftReason::FlawedLocal,
                redacted_excerpt: &never_send_preview.redacted_excerpt,
                expected_excerpt_hash: never_send_preview.excerpt_hash,
                redactions: never_send_preview.redactions,
                preview_confirmed: true,
                save_as_suggestion: false,
            })
            .unwrap_err()
            .code,
        ErrorCode::Refused
    );
}

#[expect(clippy::unwrap_used, reason = "test helper outside #[test] body")]
fn assert_offline_mode_b_logs_send_and_refuses_replay(
    authority: &kotev_desktop::App,
    wp: kotev_domain::ids::WorkpackId,
    req_id: kotev_domain::ids::ReqId,
) {
    let ready =
        authority.configure_mode_b(cfg(false, "http://127.0.0.1:9/v1", Some("kotev-mode-b-test-token"))).unwrap();
    assert_eq!(ready.readiness, ModeBReadiness::Ready);
    let preview = authority
        .preview_online_draft(
            wp,
            req_id,
            OnlineDraftReason::FlawedLocal,
            Some("Outdated draft from /home/hse/old.docx written by lead@epc.example for $50,000"),
            None,
        )
        .unwrap();
    assert_eq!(preview.blocked_reason, None);
    assert_eq!(preview.redactions, 3);
    let err = authority
        .generate_online_draft(&GenerateOnlineDraftInput {
            tender_id: wp,
            req_id,
            reason: OnlineDraftReason::FlawedLocal,
            redacted_excerpt: &preview.redacted_excerpt,
            expected_excerpt_hash: preview.excerpt_hash.clone(),
            redactions: preview.redactions,
            preview_confirmed: true,
            save_as_suggestion: true,
        })
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::Unavailable);
    assert_eq!(authority.mode_b_status().unwrap().external_send_count, 1);
    assert_eq!(
        authority
            .generate_online_draft(&GenerateOnlineDraftInput {
                tender_id: wp,
                req_id,
                reason: OnlineDraftReason::FlawedLocal,
                redacted_excerpt: &preview.redacted_excerpt,
                expected_excerpt_hash: preview.excerpt_hash,
                redactions: preview.redactions,
                preview_confirmed: true,
                save_as_suggestion: false,
            })
            .unwrap_err()
            .code,
        ErrorCode::Refused
    );
}

#[test]
fn c_13_failed_mode_b_send_still_logs_excerpt_hash_and_consumes_preview() {
    let team = Team::enrolled();
    let wp = open_tender(&team);
    let authority = team.authority.app();
    let hse_req = gate(&team.hse_lead, hse_section());
    assert_offline_mode_b_logs_send_and_refuses_replay(authority, wp, hse_req);
}

#[test]
fn c_13_fr_60_c_09_live_mode_b_round_trip_redacts_logs_send_and_labels_external_suggestion() {
    let team = Team::enrolled();
    let wp = open_tender(&team);
    let authority = team.authority.app();
    let hse_req = gate(&team.hse_lead, hse_section());

    if !loopback_is_up() {
        assert_offline_mode_b_logs_send_and_refuses_replay(authority, wp, hse_req);
        return;
    }

    let (mock_url, server_handle) = spawn_mock_mode_b_server(
        "kotev-mode-b-test-token",
        r#"{"draft_text":"The contractor maintains a certified HSE management system aligned with ISO 45001:2018 [VERIFY: certificate number and expiry date].","caveats":["Verify active ISO 45001 certificate number and attach signed PDF before marking Met (C-04)."]}"#,
    );

    let ready = authority.configure_mode_b(cfg(false, &mock_url, Some("kotev-mode-b-test-token"))).unwrap();
    assert_eq!(ready.readiness, ModeBReadiness::Ready);

    let preview = authority
        .preview_online_draft(
            wp,
            hse_req,
            OnlineDraftReason::FlawedLocal,
            Some("Outdated draft from /home/hse/old.docx written by lead@epc.example for $50,000"),
            Some("Emphasize ISO 45001 compliance without inventing dates."),
        )
        .unwrap();
    assert_eq!(preview.blocked_reason, None);
    assert_eq!(preview.redactions, 3);
    assert!(!preview.redacted_excerpt.contains("/home/hse/old.docx"));
    assert!(!preview.redacted_excerpt.contains("lead@epc.example"));
    assert!(!preview.redacted_excerpt.contains("$50,000"));

    assert_eq!(
        authority
            .generate_online_draft(&GenerateOnlineDraftInput {
                tender_id: wp,
                req_id: hse_req,
                reason: OnlineDraftReason::FlawedLocal,
                redacted_excerpt: &preview.redacted_excerpt,
                expected_excerpt_hash: preview.excerpt_hash.clone(),
                redactions: preview.redactions,
                preview_confirmed: false,
                save_as_suggestion: true,
            })
            .unwrap_err()
            .code,
        ErrorCode::Refused
    );

    let confirmed_preview = authority
        .preview_online_draft(
            wp,
            hse_req,
            OnlineDraftReason::FlawedLocal,
            Some("Outdated draft from /home/hse/old.docx written by lead@epc.example for $50,000"),
            Some("Emphasize ISO 45001 compliance without inventing dates."),
        )
        .unwrap();

    let result = authority
        .generate_online_draft(&GenerateOnlineDraftInput {
            tender_id: wp,
            req_id: hse_req,
            reason: OnlineDraftReason::FlawedLocal,
            redacted_excerpt: &confirmed_preview.redacted_excerpt,
            expected_excerpt_hash: confirmed_preview.excerpt_hash.clone(),
            redactions: confirmed_preview.redactions,
            preview_confirmed: true,
            save_as_suggestion: true,
        })
        .unwrap();

    assert_eq!(
        authority
            .generate_online_draft(&GenerateOnlineDraftInput {
                tender_id: wp,
                req_id: hse_req,
                reason: OnlineDraftReason::FlawedLocal,
                redacted_excerpt: &confirmed_preview.redacted_excerpt,
                expected_excerpt_hash: confirmed_preview.excerpt_hash,
                redactions: confirmed_preview.redactions,
                preview_confirmed: true,
                save_as_suggestion: false,
            })
            .unwrap_err()
            .code,
        ErrorCode::Refused
    );

    let captured_http = server_handle.join().unwrap();
    assert!(!captured_http.contains("/home/hse/old.docx"));
    assert!(!captured_http.contains("lead@epc.example"));
    assert!(!captured_http.contains("$50,000"));
    assert_eq!(result.origin_label.as_str(), "External · Online draft (Mode B)");
    assert!(result.draft_text.as_str().contains("ISO 45001:2018"));
    assert_eq!(result.caveats.len(), 1);
    assert!(result.suggestion_id.is_some());

    let after = authority.mode_b_status().unwrap();
    assert_eq!(after.external_send_count, 1);

    let polish = authority.final_polish(wp).unwrap();
    let saved = polish.suggestions.iter().find(|s| Some(s.suggestion_id) == result.suggestion_id).unwrap();
    assert_eq!(saved.origin, kotev_domain::suggestion::Origin::External);
    assert!(saved.external_meta.as_ref().unwrap().source.as_str().contains("Online draft (Mode B)"));
    assert_eq!(saved.checks.as_ref().map(|c| c.coverage), Some(false));
}

#[test]
fn fr_72_mode_b_preview_redacts_the_excerpt_and_sends_nothing() {
    let team = Team::enrolled();
    let wp = open_tender(&team);
    let authority = team.authority.app();
    let req = gate(&team.hse_lead, hse_section());
    authority
        .configure_mode_b(ConfigureModeBInput {
            mode_a_lock: false,
            provider_name: Some("Verified Cloud Gateway"),
            base_url: Some("https://llm.example.com/v1"),
            model: Some("Qwen3-32B-Instruct"),
            api_key: Some("secret-key"),
            contract_verified: true,
        })
        .unwrap();
    let preview = authority
        .preview_online_draft(
            wp,
            req,
            OnlineDraftReason::InsufficientLocal,
            Some("Contact ops@example.com about /home/user/vault/bid.pdf"),
            None,
        )
        .unwrap();
    assert!(!preview.redacted_excerpt.contains("ops@example.com"));
    assert!(!preview.redacted_excerpt.contains("/home/user/vault"));
    assert!(preview.redactions >= 1);
    assert!(preview.blocked_reason.is_none());

    let blocked = authority
        .preview_online_draft(
            wp,
            req,
            OnlineDraftReason::InsufficientLocal,
            Some("Attach the CV and bank account"),
            None,
        )
        .unwrap();
    assert!(blocked.includes_never_send_item);
    assert_eq!(blocked.blocked_reason, Some("never_send_item"));
}

#[test]
fn n_16_mode_b_preview_is_required_before_anything_is_sent() {
    let team = Team::enrolled();
    let wp = open_tender(&team);
    let authority = team.authority.app();
    let req = gate(&team.hse_lead, hse_section());
    authority
        .configure_mode_b(ConfigureModeBInput {
            mode_a_lock: false,
            provider_name: Some("Verified Cloud Gateway"),
            base_url: Some("https://llm.example.com/v1"),
            model: Some("Qwen3-32B-Instruct"),
            api_key: Some("secret-key"),
            contract_verified: true,
        })
        .unwrap();
    let preview = authority.preview_online_draft(wp, req, OnlineDraftReason::InsufficientLocal, None, None).unwrap();
    assert_ne!(preview.redacted_excerpt, "");
    assert_eq!(preview.req_id, req);
}
