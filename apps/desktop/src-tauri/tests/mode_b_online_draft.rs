//! Mode B, in a build that has it. `mode_b_absent.rs` covers the standard build.
#![cfg(feature = "mode-b")]

#[expect(clippy::unwrap_used, reason = "shared test helpers outside #[test] bodies")]
mod common;

use std::io::{Read as _, Write as _};
use std::net::{TcpListener, TcpStream};
use std::thread;

use common::{Team, finance_section, gate, hse_section, open_tender};
use kotev_desktop::change_trace::TracedWhat;
use kotev_desktop::mode_b::{
    ConfigureModeBInput, GenerateOnlineDraftInput, ModeBReadiness, OnlineDraftReason, contains_never_send,
    redact_excerpt,
};
use kotev_desktop::{App, ErrorCode};
use kotev_domain::ids::{SuggestionId, WorkpackId};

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
    // Six paths, one email, one PC address, and one run that holds both telephone numbers and every amount.
    assert_eq!(count, 9);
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

/// The ways French and English tenders write an amount or a number, and what must stay.
#[test]
fn c_13_redaction_takes_the_whole_of_an_amount_or_a_number_written_in_groups() {
    for (raw, redacted) in [
        ("au prix de 12 000 EUR HT", "au prix de [REDACTED:AMOUNT] HT"),
        ("soit 1 250 000 FCFA.", "soit [REDACTED:AMOUNT]."),
        ("1\u{a0}250\u{202f}000,50 € par an", "[REDACTED:AMOUNT] par an"),
        ("un total de 45 000€ et", "un total de [REDACTED:AMOUNT] et"),
        ("€ 1 250 000 or then USD 3 400 000.00", "[REDACTED:AMOUNT] or then [REDACTED:AMOUNT]"),
        ("$5 million, 2.5 millions d’euros", "[REDACTED:AMOUNT]"),
        ("3 milliards de F CFA", "[REDACTED:AMOUNT]"),
        ("the sum of 1 250\n000 EUR\nis due", "the sum of [REDACTED:AMOUNT]\nis due"),
        ("Tel 06 12 34 56 78", "Tel [REDACTED:PHONE]"),
        ("Tel +33 6 12 34 56 78 (bureau)", "Tel [REDACTED:PHONE] (bureau)"),
        ("Tel 0803 123 4567 or 01.23.45.67.89", "Tel [REDACTED:PHONE] or [REDACTED:PHONE]"),
        ("FR76 3000 6000 0112 3456 7890 189", "FR[REDACTED:PHONE]"),
        (
            "Clause 4.2.1: pipes of 100, 150, 200, 250 mm\n\n12 bars",
            "Clause 4.2.1: pipes of 100, 150, 200, 250 mm\n\n12 bars",
        ),
        ("ISO 45001:2018, 12 000 m3 in 2027", "ISO 45001:2018, 12 000 m3 in 2027"),
        ("2 CAD drawings of 50 pounds", "2 CAD drawings of 50 pounds"),
        ("payable en F CFA (hors taxes)", "payable en F CFA (hors taxes)"),
        ("See clause 5: 2 pumps, 3 bar, 40 °C", "See clause 5: 2 pumps, 3 bar, 40 °C"),
        ("de 250-300 EUR, soit 250 000–300 000 €", "de [REDACTED:AMOUNT], soit [REDACTED:AMOUNT]"),
        ("Lot2:EUR 250 000 et Lot3:1 500 000 F.", "Lot2:[REDACTED:AMOUNT] et Lot3:[REDACTED:AMOUNT]."),
        ("250,000 €\n300,000 €", "[REDACTED:AMOUNT]"),
        ("Total EUR ............ 1 500 000 net", "Total [REDACTED:AMOUNT] net"),
        ("1 500 000 ______ EUR", "[REDACTED:AMOUNT]"),
        ("Prix (EUR) ……… : 250", "Prix ([REDACTED:AMOUNT]"),
        ("Total$Lot4x250", "[REDACTED:AMOUNT]"),
        ("250,000 Canadian dollars", "[REDACTED:AMOUNT]"),
        ("Clause 4: 250 EUR HT", "Clause 4: [REDACTED:AMOUNT] HT"),
        ("Pumps\u{ad} EUR 300", "Pumps[REDACTED:AMOUNT]"),
        ("250 EUR ou\u{ad} EUR 300", "[REDACTED:AMOUNT]"),
        ("pumps\u{ad} EUR\u{ad} 300 dol\u{ad}\nlars", "pumps[REDACTED:AMOUNT]"),
        ("see\u{ad} /home/x/y and at\u{ad} 10.0.\u{ad} 0.5", "[REDACTED:PATH] and [REDACTED:IP]"),
        ("con\u{ad}tin\u{ad}ued", "continued"),
        ("250 dol‐\nlars or 300 dol-\nlars", "[REDACTED:AMOUNT] or [REDACTED:AMOUNT]"),
        ("ops@exa\u{ad} mple.com or pumps\u{ad} EUR 300", "[REDACTED:EMAIL] or pumps[REDACTED:AMOUNT]"),
        ("ops@exa\u{ad}\u{2028}mple.com, sala\u{ad}\nry", "[REDACTED:EMAIL] salary"),
        ("Montant (en EUR) :\n\n1 500 000", "Montant (en [REDACTED:AMOUNT]"),
        ("Le 27/12/2026 à 10:00, 10³ m³ pour 12 m²", "Le 27/12/2026 à 10:00, 10³ m³ pour 12 m²"),
        ("leur 5 pompes, 40F à 20 °F", "leur 5 pompes, [REDACTED:AMOUNT] à 20 °F"),
        ("Budget: UGX 5,000,000/= or 250 k€", "Budget: [REDACTED:AMOUNT] or [REDACTED:AMOUNT]"),
    ] {
        assert_eq!(redact_excerpt(raw).0, redacted, "{raw}");
        assert_eq!(redact_excerpt(redacted).1, 0, "{redacted}");
    }
}

/// Every way to write a number, beside every currency, in one line or broken over two: no digit stays.
#[test]
fn c_13_no_digit_of_an_amount_stays_whatever_its_form() {
    let numbers = [
        "250000",
        "250 000",
        "250,000",
        "250.000",
        "1 250 000",
        "1 250 000,50",
        "3,400,000.00",
        "1'250'000",
        "12.5",
        "250-300",
    ];
    let currencies = [
        "€",
        "$",
        "£",
        "₦",
        "EUR",
        "usd",
        "NGN",
        "XOF",
        "FCFA",
        "F CFA",
        "euros",
        "d’euros",
        "naira",
        "US$",
        "$US",
        "A$",
        "US $",
        "U.S.$",
        "US dollars",
        "dollars US",
    ];
    for (number, currency) in numbers.iter().flat_map(|n| currencies.iter().map(move |c| (n, c))) {
        let mut forms = vec![
            format!("{number} {currency}"),
            format!("{number}{currency}"),
            format!("{number} {currency}, puis {number} {currency}."),
            format!("{number} {currency} {number} {currency}"),
            format!("{number}{currency} {number}{currency}"),
            format!("{number} millions {currency}"),
        ];
        if !currency.contains('’') {
            forms.extend([
                format!("{currency} {number}"),
                format!("{currency}{number}"),
                format!("{currency} {number} et {currency} {number}"),
                format!("{currency} {number} {currency} {number}"),
                format!("{currency} {number} million"),
            ]);
        }
        for form in forms {
            let wide: String = form.chars().map(|c| if c == '2' { '\u{ff12}' } else { c }).collect();
            let broken = (0..form.len())
                .filter(|&at| form.as_bytes()[at] == b' ')
                .map(|at| format!("{}\n{}", &form[..at], &form[at + 1..]));
            let hidden = form.replace("50", "5\u{200b}0").replace(' ', "\u{a0}");
            let wrapped = ["({})", "« {} »", "«{}»", "“{}”,", "Prix:{}", "prix={}", "**{}**", "[{}]", "~{}", "-{}."]
                .map(|around| around.replace("{}", &form));
            for text in broken.chain(wrapped).chain([form.clone(), wide, hidden]) {
                let (redacted, count) = redact_excerpt(&format!("Le prix : {text} par an"));
                assert!(count > 0 && !redacted.contains(char::is_numeric), "{text:?} became {redacted:?}");
                assert_eq!(redact_excerpt(&redacted).1, 0, "{redacted:?}");
            }
        }
    }
}

#[test]
fn c_13_no_part_of_a_telephone_number_stays_whatever_its_form() {
    for number in [
        "06 12 34 56 78",
        "0612345678",
        "01.23.45.67.89",
        "01-23-45-67-89",
        "01/23/45/67/89",
        "+33 6 12 34 56 78",
        "+33 (0)6 12 34 56 78",
        "0033 6 12 34 56 78",
        "+33612345678",
        "+33.6.12.34.56.78",
        "0803 123 4567",
        "(0803) 123-4567",
        "+234-803-123-4567",
        "+234 (0) 803 123 4567",
        "555 123 4567",
    ] {
        let broken = (0..number.len())
            .filter(|&at| number.as_bytes()[at] == b' ')
            .map(|at| format!("{}\n{}", &number[..at], &number[at + 1..]));
        for text in
            broken.chain(["{}", "({})", "Tél:{}", "tel:{},", "«{}»."].map(|around| around.replace("{}", number)))
        {
            let (redacted, count) = redact_excerpt(&format!("Appeler {text} avant midi"));
            assert!(count > 0 && !redacted.contains(char::is_numeric), "{text:?} became {redacted:?}");
        }
    }
}

/// A soft hyphen at any two places, with nothing, a space or a line break after it, hides nothing.
#[test]
fn c_13_a_soft_hyphen_anywhere_hides_nothing() {
    let phrases = ["salary", "unit price", "compte bancaire"];
    for secret in
        ["ops@example.com", "+33 6 12 34 56 78", "250 000 dollars", "EUR 1 500", "10.20.30.40"].iter().chain(&phrases)
    {
        for (first, second) in (0..=secret.len()).flat_map(|a| (a..=secret.len()).map(move |b| (a, b))) {
            for hyphen in ["\u{ad}", "\u{ad} ", "\u{ad}\n"] {
                let (start, middle, end) = (&secret[..first], &secret[first..second], &secret[second..]);
                let text = format!("voir {start}{hyphen}{middle}{hyphen}{end}, merci");
                if phrases.contains(secret) {
                    assert!(contains_never_send(&text), "{text:?}");
                } else {
                    let redacted = redact_excerpt(&text).0;
                    assert!(!redacted.contains(|c: char| c.is_numeric() || c == '@'), "{text:?} became {redacted:?}");
                }
            }
        }
    }
}

#[test]
fn c_13_a_phrase_that_must_not_leave_is_found_however_the_page_breaks_it() {
    let accents_apart = "pièce\nd’identité".replace('è', "e\u{300}").replace('é', "e\u{301}");
    for text in [
        "unit\nprice",
        "bank\u{a0}account",
        "conﬁdential  pricing",
        "sala\u{ad}\nry",
        "sala\u{ad} ry",
        "sala\u{ad}\u{a0}\nry",
        "sala\u{ad}\u{2028}ry",
        "unit\u{ad} pri\u{ad}\nce",
        "unit\u{ad} price",
        "unit\u{ad}\nprice",
        "sa\u{200b}lary",
        "sala-\r\nry",
        "sala‐\nry",
        "sala‑\nry",
        "unit-\nprice",
        "bank‑account",
        &accents_apart,
        &accents_apart.to_uppercase(),
    ] {
        assert!(contains_never_send(text), "{text:?}");
    }
    assert!(!contains_never_send("a unit, and its price, con\u{ad}tin\u{ad}ued"));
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
    named_once_in_the_trace(authority, wp, saved.suggestion_id);
}

/// The window puts "External" before the source itself.
#[expect(clippy::unwrap_used, clippy::panic, reason = "test helper outside #[test] body")]
fn named_once_in_the_trace(authority: &App, wp: WorkpackId, suggestion_id: SuggestionId) {
    authority.decide_suggestion(wp, suggestion_id, false, "It names no certificate").unwrap();
    let trace = authority.change_trace(wp).unwrap();
    let TracedWhat::TextDecided { sources: Some(sources), .. } = &trace.changes[0].what else {
        panic!("{:?}", trace.changes[0])
    };
    let title = sources[0].title.as_ref().unwrap();
    assert!(title.as_str().starts_with("Online draft (Mode B)"), "{title:?}");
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
