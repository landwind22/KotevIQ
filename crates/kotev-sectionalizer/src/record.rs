//! The Tender Record draft (FR-05): deadline candidates and the submission method, each with its
//! source quote and page.
//!
//! Nothing here is confirmed. The Authority confirms a deadline through `DeadlineConfirmed`. A
//! time zone is proposed only when the quote states one; a date written as `10/03/2027` is left
//! unread when both orders are possible, because a wrong guess is the "wrong deadline" threat.

use kotev_app::ports::ParsedDocument;
use kotev_domain::tender::PageNo;
use kotev_domain::time::{PlainDate, TzName};

use crate::text::{PageText, canonical, has_any, has_phrase, sentences, words};

/// A wall-clock time as the tender writes it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ClockTime {
    hour: u8,
    minute: u8,
}

impl ClockTime {
    pub fn new(hour: u8, minute: u8) -> Option<Self> {
        (hour < 24 && minute < 60).then_some(Self { hour, minute })
    }

    pub const fn hour(self) -> u8 {
        self.hour
    }

    pub const fn minute(self) -> u8 {
        self.minute
    }
}

/// A sentence that looks like the submission deadline. Every field the text does not state is empty.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeadlineCandidate {
    pub page: PageNo,
    pub quote: String,
    pub date: Option<PlainDate>,
    pub time: Option<ClockTime>,
    /// Proposed only when the quote names a zone, an offset or a zone abbreviation.
    pub tz: Option<TzName>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum SubmissionMethod {
    Portal,
    Email,
    /// By hand, courier, post or tender box.
    Physical,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MethodCandidate {
    pub page: PageNo,
    pub quote: String,
    pub method: SubmissionMethod,
}

/// The draft the Authority reviews and confirms.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TenderRecordDraft {
    pub deadlines: Vec<DeadlineCandidate>,
    pub methods: Vec<MethodCandidate>,
}

const DEADLINE_PHRASES: &[&str] = &[
    "deadline",
    "closing date",
    "closing time",
    "closing date and time",
    "submission date",
    "due date",
    "no later than",
    "not later than",
    "on or before",
    "latest by",
    "received by",
    "bids close",
    "tender closes",
];

const SUBMISSION_WORDS: &[&str] = &[
    "submit",
    "submitted",
    "submission",
    "submissions",
    "deliver",
    "delivered",
    "delivery",
    "upload",
    "uploaded",
    "deposit",
    "deposited",
    "received",
];

const METHODS: &[(SubmissionMethod, &[&str])] = &[
    (
        SubmissionMethod::Portal,
        &[
            "portal",
            "e tender",
            "etender",
            "e procurement",
            "eprocurement",
            "online",
            "electronically",
            "electronic submission",
            "upload",
            "uploaded",
            "nipex",
        ],
    ),
    (SubmissionMethod::Email, &["email", "e mail", "electronic mail"]),
    (
        SubmissionMethod::Physical,
        &[
            "hand delivered",
            "by hand",
            "hand delivery",
            "sealed envelope",
            "sealed envelopes",
            "courier",
            "registered post",
            "registered mail",
            "tender box",
            "bid box",
            "deposited",
            "physically",
        ],
    ),
];

/// Zone abbreviations that name one fixed offset. Abbreviations that name several zones
/// (`IST`, `AST`, `CST`) or switch with daylight saving (`CET`, `BST`) are left out.
const ZONE_ABBREVIATIONS: &[(&str, &str)] = &[
    ("UTC", "UTC"),
    ("GMT", "UTC"),
    ("WAT", "Etc/GMT-1"),
    ("CAT", "Etc/GMT-2"),
    ("SAST", "Etc/GMT-2"),
    ("EAT", "Etc/GMT-3"),
];

const ZONE_PHRASES: &[(&str, &str)] = &[
    ("west africa time", "Etc/GMT-1"),
    ("west african time", "Etc/GMT-1"),
    ("nigerian time", "Africa/Lagos"),
    ("nigeria time", "Africa/Lagos"),
    ("lagos time", "Africa/Lagos"),
];

/// Drafts the Tender Record from a parsed tender.
pub fn draft_tender_record(doc: &ParsedDocument) -> TenderRecordDraft {
    let mut draft = TenderRecordDraft::default();
    for page in &doc.pages {
        let text = PageText::new(&page.text);
        for paragraph in page.text.split("\n\n").map(canonical) {
            for sentence in sentences(&paragraph) {
                if !text.contains(sentence) {
                    continue;
                }
                let w = words(sentence);
                if has_any(&w, DEADLINE_PHRASES) {
                    let tz = find_zone(sentence);
                    for (date, time) in pairs(&find_dates(sentence), &find_times(sentence)) {
                        draft.deadlines.push(DeadlineCandidate {
                            page: page.number,
                            quote: sentence.to_owned(),
                            date,
                            time,
                            tz: tz.clone(),
                        });
                    }
                }
                if has_any(&w, SUBMISSION_WORDS) {
                    for (method, phrases) in METHODS {
                        if has_any(&w, phrases) {
                            draft.methods.push(MethodCandidate {
                                page: page.number,
                                quote: sentence.to_owned(),
                                method: *method,
                            });
                        }
                    }
                }
            }
        }
    }
    draft
}

fn month_of(word: &str) -> Option<i8> {
    const MONTHS: [&str; 12] = [
        "january",
        "february",
        "march",
        "april",
        "may",
        "june",
        "july",
        "august",
        "september",
        "october",
        "november",
        "december",
    ];
    let word = word.trim_end_matches('.');
    if word == "sept" {
        return Some(9);
    }
    let at = MONTHS.iter().position(|m| *m == word || (word.len() == 3 && m.starts_with(word)))?;
    i8::try_from(at + 1).ok()
}

fn day_of(word: &str) -> Option<i8> {
    let digits = ["st", "nd", "rd", "th"].iter().find_map(|s| word.strip_suffix(s)).unwrap_or(word);
    let day: i8 = digits.parse().ok()?;
    (1..=31).contains(&day).then_some(day)
}

fn year_of(word: &str) -> Option<i16> {
    let year: i16 = (word.len() == 4).then(|| word.parse().ok()).flatten()?;
    (1900..=2200).contains(&year).then_some(year)
}

fn iso_date(token: &str) -> Option<PlainDate> {
    let head = token.get(..10)?;
    let mut parts = head.split('-');
    let (y, m, d) = (parts.next()?, parts.next()?, parts.next()?);
    if y.len() != 4 || m.len() != 2 || d.len() != 2 {
        return None;
    }
    PlainDate::new(y.parse().ok()?, m.parse().ok()?, d.parse().ok()?).ok()
}

/// A date as the tender writes it.
#[derive(Clone, Copy)]
enum Written {
    Read(PlainDate),
    /// Written as a date, but both orders are possible or the day does not exist.
    Unread,
}

impl Written {
    fn of(date: Option<PlainDate>) -> Self {
        date.map_or(Self::Unread, Self::Read)
    }
}

/// `25/03/2027` is read only when one of the first two numbers cannot be a month.
fn numeric_date(token: &str) -> Option<Written> {
    let parts: Vec<&str> = token.split(['/', '.', '-']).collect();
    let [a, b, y] = parts.as_slice() else {
        return None;
    };
    let (a, b, year): (i8, i8, i16) = (a.parse().ok()?, b.parse().ok()?, year_of(y)?);
    let (day, month) = match (a > 12, b > 12) {
        (true, false) => (a, b),
        (false, true) => (b, a),
        _ => return Some(Written::Unread),
    };
    Some(Written::of(PlainDate::new(year, month, day).ok()))
}

/// The date written from token `i` on, if one starts there.
fn date_at(tokens: &[String], i: usize) -> Option<Written> {
    let at = |i: usize| tokens.get(i).map(String::as_str);
    let token = at(i)?;
    if let Some(date) = iso_date(token) {
        return Some(Written::Read(date));
    }
    if let Some(date) = numeric_date(token) {
        return Some(date);
    }
    if let Some(day) = day_of(token) {
        let j = if at(i + 1) == Some("of") { i + 2 } else { i + 1 };
        if let (Some(month), Some(year)) = (at(j).and_then(month_of), at(j + 1).and_then(year_of)) {
            return Some(Written::of(PlainDate::new(year, month, day).ok()));
        }
    }
    let month = month_of(token)?;
    let (day, year) = (at(i + 1).and_then(day_of)?, at(i + 2).and_then(year_of)?);
    Some(Written::of(PlainDate::new(year, month, day).ok()))
}

/// Every date in the text, in reading order. An addendum that moves the deadline states the old
/// date and the new one ("extended from 10 March to 24 March"), so no date may hide behind the
/// first. A date that cannot be read for certain is an empty entry.
fn find_dates(text: &str) -> Vec<Option<PlainDate>> {
    let tokens: Vec<String> = text
        .split(|c: char| c.is_whitespace() || c == ',')
        .map(|t| t.trim_matches(|c: char| !c.is_alphanumeric()).to_lowercase())
        .filter(|t| !t.is_empty())
        .collect();
    let mut dates = Vec::new();
    for written in (0..tokens.len()).filter_map(|i| date_at(&tokens, i)) {
        let date = match written {
            Written::Read(date) => Some(date),
            Written::Unread => None,
        };
        if !dates.contains(&date) {
            dates.push(date);
        }
    }
    dates
}

/// More pairs than this is a schedule, not a deadline sentence.
const MAX_PAIRS: usize = 16;

/// The deadline candidates of one sentence: each date with each time. The rules cannot tell
/// which time goes with which date ("opened at 14:00 ... deposited no later than 12:00 on
/// 10 March"), so the Authority sees every pairing and confirms one.
fn pairs(dates: &[Option<PlainDate>], times: &[ClockTime]) -> Vec<(Option<PlainDate>, Option<ClockTime>)> {
    let dates_or_none = if dates.is_empty() { vec![None] } else { dates.to_vec() };
    let times_or_none: Vec<Option<ClockTime>> =
        if times.is_empty() { vec![None] } else { times.iter().copied().map(Some).collect() };
    if dates.is_empty() && times.is_empty() {
        return Vec::new();
    }
    if dates_or_none.len() * times_or_none.len() > MAX_PAIRS {
        return dates.iter().map(|d| (*d, None)).chain(times.iter().map(|t| (None, Some(*t)))).collect();
    }
    dates_or_none.iter().flat_map(|d| times_or_none.iter().map(move |t| (*d, *t))).collect()
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Meridiem {
    Am,
    Pm,
    Noon,
    Midnight,
}

fn meridiem(word: &str) -> Option<Meridiem> {
    match word.replace('.', "").as_str() {
        "am" => Some(Meridiem::Am),
        "pm" => Some(Meridiem::Pm),
        "noon" => Some(Meridiem::Noon),
        "midnight" => Some(Meridiem::Midnight),
        _ => None,
    }
}

fn time_token(token: &str, next: &str) -> Option<ClockTime> {
    if matches!(token, "noon" | "midday") {
        return ClockTime::new(12, 0);
    }
    // "12:00 midnight on 10 March" names the start or the end of the day. The start is proposed:
    // if the tender meant the end, the reminders run a day early, never late.
    if token == "midnight" {
        return ClockTime::new(0, 0);
    }
    let split = token.find(|c: char| !(c.is_ascii_digit() || c == ':' || c == '.')).unwrap_or(token.len());
    let (number, suffix) = token.split_at(split);
    let number = number.trim_end_matches('.');
    if number.is_empty() {
        return None;
    }
    let suffix = if suffix.is_empty() { next } else { suffix };
    let meridiem = meridiem(suffix);
    let in_hours = matches!(suffix.trim_end_matches('.'), "hrs" | "hours" | "hr" | "h");
    let (hour, minute) = if let Some((h, m)) = number.split_once([':', '.']) {
        // "1.5" is a number, not a time: a full stop needs a suffix to count.
        if !(number.contains(':') || meridiem.is_some() || in_hours) {
            return None;
        }
        (h, m)
    } else if number.len() == 4 && in_hours {
        number.split_at(2)
    } else if number.len() <= 2 && matches!(meridiem, Some(Meridiem::Am | Meridiem::Pm)) {
        (number, "00")
    } else {
        return None;
    };
    if minute.len() != 2 {
        return None;
    }
    let (hour, minute): (u8, u8) = (hour.parse().ok()?, minute.parse().ok()?);
    let hour = match meridiem {
        Some(Meridiem::Am | Meridiem::Pm) if !(1..=12).contains(&hour) => return None,
        Some(Meridiem::Am) if hour == 12 => 0,
        Some(Meridiem::Pm) if hour < 12 => hour + 12,
        Some(Meridiem::Noon | Meridiem::Midnight) if hour != 12 => return None,
        Some(Meridiem::Midnight) => 0,
        _ => hour,
    };
    ClockTime::new(hour, minute)
}

/// Every time in the text, in reading order: a sentence may state the opening time beside the
/// closing time.
fn find_times(text: &str) -> Vec<ClockTime> {
    let tokens: Vec<String> = text
        .split(|c: char| c.is_whitespace() || c == ',')
        .map(|t| t.trim_matches(|c: char| matches!(c, '(' | ')' | ';' | '"')).to_lowercase())
        .filter(|t| !t.is_empty())
        .collect();
    let mut times = Vec::new();
    for i in 0..tokens.len() {
        let next = tokens.get(i + 1).map_or("", String::as_str);
        if let Some(time) = tokens.get(i).and_then(|token| time_token(token, next))
            && !times.contains(&time)
        {
            times.push(time);
        }
    }
    times
}

/// "UTC+1" and "GMT+01:00" as an IANA name. Only whole hours have one.
fn offset_zone(token: &str) -> Option<TzName> {
    let rest = token.strip_prefix("UTC").or_else(|| token.strip_prefix("GMT"))?;
    let (ahead, digits) = match rest.chars().next()? {
        '+' => (true, &rest[1..]),
        '-' => (false, &rest[1..]),
        _ => return None,
    };
    let (hours, minutes) = match digits.split_once(':') {
        Some(parts) => parts,
        None if digits.len() == 4 => digits.split_at(2),
        None => (digits, "00"),
    };
    let (hours, minutes): (u8, u8) = (hours.parse().ok()?, minutes.parse().ok()?);
    if minutes != 0 || hours > 14 {
        return None;
    }
    if hours == 0 {
        return TzName::parse("UTC").ok();
    }
    // The Etc zones invert the sign: Etc/GMT-1 is one hour ahead of UTC.
    let name = if ahead { format!("Etc/GMT-{hours}") } else { format!("Etc/GMT+{hours}") };
    TzName::parse(&name).ok()
}

fn find_zone(text: &str) -> Option<TzName> {
    for raw in text.split_whitespace() {
        let token = raw.trim_matches(|c: char| matches!(c, '(' | ')' | ',' | ';' | '.' | '"'));
        if token.contains('/')
            && token.starts_with(char::is_uppercase)
            && let Ok(tz) = TzName::parse(token)
        {
            return Some(tz);
        }
        if let Some(tz) = offset_zone(token) {
            return Some(tz);
        }
        if let Some((_, name)) = ZONE_ABBREVIATIONS.iter().find(|(abbreviation, _)| *abbreviation == token) {
            return TzName::parse(name).ok();
        }
    }
    let w = words(text);
    ZONE_PHRASES.iter().find(|(phrase, _)| has_phrase(&w, phrase)).and_then(|(_, name)| TzName::parse(name).ok())
}
