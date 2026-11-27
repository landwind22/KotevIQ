#![allow(clippy::unwrap_used, clippy::expect_used, reason = "a panic in a test is a failed assertion")]

use kotev_domain::ids::{MilestoneId, TenderId};
use kotev_domain::notification::ExternalPayload;
use kotev_domain::time::{Deadline, UtcMillis};
use kotev_notify::email::compose_email;
use kotev_notify::ics::{CalendarRequest, MilestoneEntry, calendar};
use kotev_notify::sms::{SMS_MAX_SEPTETS, SmsCharset, compose_sms, gsm7_septets};
use kotev_testkit::World;
use kotev_testkit::fixtures::{id, ts, tz};
use proptest::prelude::*;

fn payload(title: &str, days_remaining: i32) -> ExternalPayload {
    ExternalPayload { tender_title: title.to_owned(), deadline: World::deadline(), days_remaining }
}

// ---- SMS --------------------------------------------------------------------------------

#[test]
fn sms_follows_the_one_message_format() {
    assert_eq!(
        compose_sms(&payload("Gas Pipeline EPC, Lot 2", 3), SmsCharset::Gsm7),
        "KotevIQ: Gas Pipeline EPC, Lot 2 closes 10 Mar 2027, 16:00 WAT, 3 days left. Action needed in KotevIQ."
    );
    assert_eq!(
        compose_sms(&payload("Lot 2", 1), SmsCharset::Gsm7),
        "KotevIQ: Lot 2 closes 10 Mar 2027, 16:00 WAT, 1 day left. Action needed in KotevIQ."
    );
}

#[test]
fn sms_shortens_a_long_title_to_fit_one_message() {
    let message = compose_sms(&payload(&"Pipeline ".repeat(40), 3), SmsCharset::Gsm7);
    assert!(message.starts_with("KotevIQ: Pipeline Pipeline"));
    assert!(message.contains("... closes 10 Mar 2027, 16:00 WAT, 3 days left. Action needed in KotevIQ."), "{message}");
    assert!(gsm7_septets(&message).unwrap() <= SMS_MAX_SEPTETS);
}

#[test]
fn sms_keeps_a_title_that_fills_exactly_160_septets_and_shortens_one_more() {
    // Everything but the title takes 79 septets here, which leaves 81 for the title.
    let full = compose_sms(&payload(&"A".repeat(81), 3), SmsCharset::Gsm7);
    assert_eq!(gsm7_septets(&full), Some(160));
    assert!(full.contains(&format!("{} closes", "A".repeat(81))), "{full}");

    let over = compose_sms(&payload(&"A".repeat(82), 3), SmsCharset::Gsm7);
    assert_eq!(gsm7_septets(&over), Some(160));
    assert!(over.contains(&format!("{}... closes", "A".repeat(78))), "{over}");
}

#[test]
fn sms_counts_extension_characters_as_two_septets_when_shortening() {
    // 100 braces cost 200 septets: the title must shrink to about half as many characters.
    let message = compose_sms(&payload(&"{".repeat(100), 3), SmsCharset::Gsm7);
    let septets = gsm7_septets(&message).unwrap();
    assert!((SMS_MAX_SEPTETS - 2..=SMS_MAX_SEPTETS).contains(&septets), "{septets}: {message}");
    assert!(message.chars().count() < SMS_MAX_SEPTETS);
}

#[test]
fn sms_transliterates_only_what_gsm7_cannot_carry() {
    let title = "Société Générale: Côte d’Ivoire – Açaí, Ōsaka";
    assert_eq!(
        compose_sms(&payload(title, 3), SmsCharset::Gsm7),
        "KotevIQ: Société Générale: Cote d'Ivoire - Acai, Osaka closes 10 Mar 2027, 16:00 WAT, 3 days left. \
         Action needed in KotevIQ."
    );
    assert_eq!(
        compose_sms(&payload(title, 3), SmsCharset::Ascii),
        "KotevIQ: Societe Generale: Cote d'Ivoire - Acai, Osaka closes 10 Mar 2027, 16:00 WAT, 3 days left. \
         Action needed in KotevIQ."
    );
}

#[test]
fn sms_turns_line_breaks_and_scripts_without_a_latin_form_into_safe_text() {
    let message = compose_sms(&payload("Lot 2\r\n\tНефтепровод 🚧", 3), SmsCharset::Gsm7);
    assert!(message.starts_with("KotevIQ: Lot 2 ??????????? ? closes"), "{message}");
}

#[test]
fn gsm7_uses_the_real_alphabet_and_extension_table() {
    assert_eq!(gsm7_septets("Ç@£$¥èéùìòØøÅåΔ_ΦΓΛΩΠΨΣΘΞÆæßÉ¤¡ÄÖÑÜ§¿äöñüà"), Some(42));
    assert_eq!(gsm7_septets("^{}\\[~]|€"), Some(18));
    assert_eq!(gsm7_septets("`"), None, "the backtick is not in GSM-7");
    assert_eq!(gsm7_septets("ç"), None, "only the capital C cedilla is");
    assert_eq!(gsm7_septets("ô"), None);
}

const ZONES: [&str; 5] = ["Africa/Lagos", "Europe/London", "Asia/Kolkata", "Asia/Kathmandu", "America/St_Johns"];

/// Titles from empty to far past one message: any Unicode, or text dense in the characters
/// that cost two septets or need transliterating.
fn any_title() -> impl Strategy<Value = String> {
    let tricky = prop::sample::select(vec!['A', ' ', '{', '€', '\\', 'é', 'ç', 'Ω', '’', '\n', '🚧', '`']);
    prop_oneof![
        prop::collection::vec(any::<char>(), 0..400).prop_map(String::from_iter),
        prop::collection::vec(tricky, 0..400).prop_map(String::from_iter),
    ]
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    /// Any title yields one GSM-7 message: at most 160 septets, every character in the alphabet,
    /// and the deadline and the fixed phrase intact.
    #[test]
    fn sms_any_title_fits_one_gsm7_message(
        title in any_title(),
        days in any::<i32>(),
        zone in 0..ZONES.len(),
        at in 1_700_000_000_000i64..2_000_000_000_000,
    ) {
        let payload = ExternalPayload {
            tender_title: title,
            deadline: Deadline { at: UtcMillis::new(at).unwrap(), tz: tz(ZONES[zone]) },
            days_remaining: days,
        };
        let message = compose_sms(&payload, SmsCharset::Gsm7);
        let septets = gsm7_septets(&message);
        prop_assert!(septets.is_some_and(|n| n <= SMS_MAX_SEPTETS), "{septets:?}: {message}");
        prop_assert!(message.starts_with("KotevIQ: ") && message.ends_with(". Action needed in KotevIQ."));

        let ascii = compose_sms(&payload, SmsCharset::Ascii);
        prop_assert!(ascii.bytes().all(|b| (0x20..0x7f).contains(&b) && b != b'`'), "{ascii}");
        prop_assert!(gsm7_septets(&ascii).is_some_and(|n| n <= SMS_MAX_SEPTETS));
    }
}

// ---- email ------------------------------------------------------------------------------

#[test]
fn c_12_an_email_carries_only_the_title_the_deadline_and_the_days_left() {
    let text = compose_email(&payload("Gas Pipeline EPC, Lot 2", 3));
    assert_eq!(text.subject, "KotevIQ: Gas Pipeline EPC, Lot 2 closes 10 Mar 2027, 16:00 WAT, 3 days left");
    assert_eq!(
        text.body,
        "Gas Pipeline EPC, Lot 2\nCloses: 10 Mar 2027, 16:00 WAT\n3 days left\n\nAction needed in KotevIQ.\n"
    );
}

#[test]
fn a_line_break_in_the_title_cannot_add_an_email_header() {
    let text = compose_email(&payload("Lot 2\r\nBcc: someone@example.com", 3));
    assert!(!text.subject.contains(['\r', '\n']), "{:?}", text.subject);
    assert!(text.subject.starts_with("KotevIQ: Lot 2 Bcc: someone@example.com closes"));
}

// ---- .ics -------------------------------------------------------------------------------

/// One content line of a calendar file, unfolded: its name with any parameters, and its value.
#[derive(Debug)]
struct Property {
    name: String,
    value: String,
}

/// Parses a calendar file the strict way RFC 5545 reads it, failing on any rule this file must
/// keep: CRLF line ends, at most 75 octets per line, folding by a leading space, balanced
/// components, and UTC times.
fn parse(file: &str) -> Vec<Property> {
    assert!(file.ends_with("\r\n"), "the file ends with CRLF");
    let mut logical: Vec<String> = Vec::new();
    for line in file.strip_suffix("\r\n").unwrap().split("\r\n") {
        assert!(line.len() <= 75, "{} octets: {line:?}", line.len());
        assert!(!line.contains(['\r', '\n']), "a bare line break: {line:?}");
        if let Some(rest) = line.strip_prefix(' ') {
            logical.last_mut().expect("a continuation follows a line").push_str(rest);
        } else {
            logical.push(line.to_owned());
        }
    }
    let mut open: Vec<String> = Vec::new();
    let properties: Vec<Property> = logical
        .iter()
        .map(|line| {
            let (name, value) = line.split_once(':').expect("NAME:value");
            assert!(name.chars().all(|c| c.is_ascii_uppercase() || "-;=".contains(c)), "{name}");
            match name {
                "BEGIN" => open.push(value.to_owned()),
                "END" => assert_eq!(open.pop().as_deref(), Some(value), "balanced components"),
                "DTSTAMP" | "DTSTART" | "TRIGGER;VALUE=DATE-TIME" => {
                    let utc = value.len() == 16
                        && value.ends_with('Z')
                        && value.as_bytes()[8] == b'T'
                        && value.bytes().enumerate().all(|(i, b)| i == 8 || i == 15 || b.is_ascii_digit());
                    assert!(utc, "{name} is not a UTC DATE-TIME: {value}");
                }
                _ => {}
            }
            Property { name: name.to_owned(), value: value.to_owned() }
        })
        .collect();
    assert_eq!(open, Vec::<String>::new(), "every component is closed");
    properties
}

/// The text a TEXT value stands for, failing on an unescaped `,` or `;` or an unknown escape.
fn unescape(value: &str) -> String {
    try_unescape(value).unwrap()
}

fn try_unescape(value: &str) -> Result<String, String> {
    let mut out = String::new();
    let mut chars = value.chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' => match chars.next() {
                Some('\\') => out.push('\\'),
                Some(';') => out.push(';'),
                Some(',') => out.push(','),
                Some('n' | 'N') => out.push('\n'),
                other => return Err(format!("unknown escape \\{other:?} in {value}")),
            },
            ',' | ';' => return Err(format!("unescaped {c} in {value}")),
            c => out.push(c),
        }
    }
    Ok(out)
}

fn values<'a>(properties: &'a [Property], name: &str) -> Vec<&'a str> {
    properties.iter().filter(|p| p.name == name).map(|p| p.value.as_str()).collect()
}

const HOSTILE_TITLE: &str =
    "Lot 2; Phase A, Ikeja\nSão Tomé Gás Natural — Ünïcödé Pipeline, Engineering \\ Procurement \\, Construction";

fn n01_alarms() -> Vec<UtcMillis> {
    [
        "2027-02-24T15:00:00Z",
        "2027-03-03T15:00:00Z",
        "2027-03-07T15:00:00Z",
        "2027-03-09T15:00:00Z",
        "2027-03-10T06:00:00Z",
    ]
    .into_iter()
    .map(ts)
    .collect()
}

fn request<'a>(
    payload: &'a ExternalPayload,
    alarms: &'a [UtcMillis],
    milestones: &'a [MilestoneEntry],
    sequence: u32,
) -> CalendarRequest<'a> {
    CalendarRequest {
        tender_id: id(70),
        payload,
        deadline_alarms: alarms,
        milestones,
        sequence,
        stamped_at: ts("2027-01-10T09:00:00Z"),
    }
}

#[test]
fn fr_30_a_hostile_title_still_produces_a_valid_calendar_file() {
    let payload = payload(HOSTILE_TITLE, 3);
    let alarms = n01_alarms();
    let file = calendar(&request(&payload, &alarms, &[], 0));
    let properties = parse(&file);

    assert!(file.lines().any(|l| l.starts_with(' ')), "the long title was folded");
    assert_eq!(values(&properties, "VERSION"), ["2.0"]);
    assert_eq!(values(&properties, "DTSTART"), ["20270310T150000Z"]);
    let summary = unescape(values(&properties, "SUMMARY")[0]);
    assert_eq!(summary, format!("{HOSTILE_TITLE} closes 10 Mar 2027, 16:00 WAT"));
}

#[test]
fn fr_30_the_deadline_entry_has_an_alarm_at_each_n01_time() {
    let payload = payload("Gas Pipeline EPC, Lot 2", 30);
    let alarms = n01_alarms();
    let properties = parse(&calendar(&request(&payload, &alarms, &[], 0)));
    assert_eq!(
        values(&properties, "TRIGGER;VALUE=DATE-TIME"),
        ["20270224T150000Z", "20270303T150000Z", "20270307T150000Z", "20270309T150000Z", "20270310T060000Z"]
    );
    assert_eq!(values(&properties, "ACTION"), ["DISPLAY"; 5]);
    let descriptions: Vec<String> = values(&properties, "DESCRIPTION").into_iter().map(unescape).collect();
    let alarm = |left: &str| {
        format!("Gas Pipeline EPC, Lot 2 closes 10 Mar 2027, 16:00 WAT, {left}. Action needed in KotevIQ.")
    };
    assert_eq!(
        descriptions,
        [
            "Gas Pipeline EPC, Lot 2 closes 10 Mar 2027, 16:00 WAT. Action needed in KotevIQ.".to_owned(),
            alarm("14 days left"),
            alarm("7 days left"),
            alarm("3 days left"),
            alarm("1 day left"),
            alarm("0 days left"),
        ]
    );
}

#[test]
fn e_02_a_moved_deadline_replaces_the_entry_under_the_same_uid() {
    let alarms = n01_alarms();
    let first = payload("Lot 2", 3);
    let mut moved = first.clone();
    moved.deadline = Deadline { at: ts("2027-03-17T15:00:00Z"), tz: tz("Africa/Lagos") };

    let before = parse(&calendar(&request(&first, &alarms, &[], 0)));
    let after = parse(&calendar(&request(&moved, &alarms, &[], 1)));
    assert_eq!(values(&before, "UID"), values(&after, "UID"));
    assert_eq!(values(&before, "UID"), [format!("{}-deadline@kotev-iq", id::<TenderId>(70))]);
    assert_eq!((values(&before, "SEQUENCE"), values(&after, "SEQUENCE")), (vec!["0"], vec!["1"]));
    assert_eq!(values(&after, "DTSTART"), ["20270317T150000Z"]);
}

#[test]
fn c_12_a_milestone_entry_carries_no_milestone_detail() {
    let payload = payload("Lot 2", 3);
    let milestone: MilestoneId = id(90);
    let milestones = [MilestoneEntry {
        milestone_id: milestone,
        due_at: ts("2027-03-03T08:00:00Z"),
        alarms: vec![ts("2027-03-02T08:00:00Z"), ts("2027-03-03T08:00:00Z")],
    }];
    let properties = parse(&calendar(&request(&payload, &[], &milestones, 0)));
    assert_eq!(values(&properties, "UID")[1], format!("{}-{milestone}@kotev-iq", id::<TenderId>(70)));
    assert_eq!(values(&properties, "DTSTART")[1], "20270303T080000Z");
    assert_eq!(unescape(values(&properties, "SUMMARY")[1]), "Lot 2: Action needed in KotevIQ");
    let texts: Vec<String> = properties
        .iter()
        .filter(|p| p.name == "SUMMARY" || p.name == "DESCRIPTION")
        .map(|p| unescape(&p.value))
        .collect();
    for text in &texts {
        let allowed = text.starts_with("Lot 2") && text.contains("Action needed in KotevIQ")
            || text == "Lot 2 closes 10 Mar 2027, 16:00 WAT";
        assert!(allowed, "{text}");
    }
    assert!(texts.contains(&"Lot 2 closes 10 Mar 2027, 16:00 WAT, 8 days left. Action needed in KotevIQ.".to_owned()));
}

#[test]
fn fr_30_the_same_reminders_give_the_same_file() {
    let payload = payload(HOSTILE_TITLE, 3);
    let alarms = n01_alarms();
    assert_eq!(calendar(&request(&payload, &alarms, &[], 4)), calendar(&request(&payload, &alarms, &[], 4)));
}
