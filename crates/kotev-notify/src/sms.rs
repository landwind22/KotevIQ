//! One SMS per reminder, in one GSM-7 message of at most 160 septets (Gammu manual):
//! "KotevIQ: [title] closes [date, time, zone], [n] days left. Action needed in KotevIQ."
//!
//! A single character outside the GSM 03.38 alphabet would switch the whole message to UCS-2
//! and cut the limit to 70 characters, so such characters are transliterated, and the title is
//! shortened to fit.

use kotev_app::ports::{PortError, PortErrorKind, PortResult};
use kotev_domain::notification::ExternalPayload;

use crate::sentence;

/// One GSM-7 message.
pub const SMS_MAX_SEPTETS: usize = 160;

const PREFIX: &str = "KotevIQ: ";
const ELLIPSIS: &str = "...";

/// The GSM 03.38 default alphabet, in code order, without line feed (0x0A), carriage return
/// (0x0D) and the escape to the extension table (0x1B), which a message never needs.
const GSM7_BASIC: &str = "@£$¥èéùìòÇØøÅåΔ_ΦΓΛΩΠΨΣΘΞÆæßÉ !\"#¤%&'()*+,-./0123456789:;<=>?\
                          ¡ABCDEFGHIJKLMNOPQRSTUVWXYZÄÖÑÜ§¿abcdefghijklmnopqrstuvwxyzäöñüà";
/// The printable characters of the GSM 03.38 extension table. Each costs two septets.
const GSM7_EXTENSION: &str = "^{}\\[~]|€";

/// Which characters the route can carry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SmsCharset {
    /// The full GSM-7 alphabet, for a route that encodes the message itself (the Android phone).
    Gsm7,
    /// Printable ASCII that GSM-7 can encode, for a modem in text mode with `AT+CSCS="IRA"`.
    /// Writing raw GSM-7 bytes there is unsafe: 0x1A ends the message and 0x1B aborts it.
    Ascii,
}

impl SmsCharset {
    /// Septets `c` costs, or `None` when this charset cannot carry it.
    fn cost(self, c: char) -> Option<usize> {
        if GSM7_EXTENSION.contains(c) && (self == Self::Gsm7 || c.is_ascii()) {
            return Some(2);
        }
        let basic = match self {
            Self::Gsm7 => GSM7_BASIC.contains(c),
            Self::Ascii => c.is_ascii() && GSM7_BASIC.contains(c),
        };
        basic.then_some(1)
    }
}

/// The septets `text` takes in GSM-7, or `None` when a character is outside the alphabet.
pub fn gsm7_septets(text: &str) -> Option<usize> {
    text.chars().map(|c| SmsCharset::Gsm7.cost(c)).sum()
}

/// The reminder as one SMS in `charset`, at most [`SMS_MAX_SEPTETS`] septets.
pub fn compose_sms(payload: &ExternalPayload, charset: SmsCharset) -> String {
    let tail = transliterate(&sentence("", payload), charset);
    let fixed = septets(PREFIX, charset) + septets(&format!(" {tail}"), charset);
    let title = fit(&transliterate(&payload.tender_title, charset), SMS_MAX_SEPTETS.saturating_sub(fixed), charset);
    if title.is_empty() { format!("{PREFIX}{tail}") } else { format!("{PREFIX}{title} {tail}") }
}

/// A phone number in E.164 form: "+", a non-zero digit, and 7 to 15 digits in all. Anything
/// else is refused before it reaches a gateway or an AT command line.
pub(crate) fn e164(number: &str) -> PortResult<&str> {
    let digits = number.strip_prefix('+').unwrap_or("");
    let valid =
        (7..=15).contains(&digits.len()) && digits.bytes().all(|b| b.is_ascii_digit()) && !digits.starts_with('0');
    if valid { Ok(number) } else { Err(PortError::new(PortErrorKind::Invalid, "phone number is not in E.164 form")) }
}

fn septets(text: &str, charset: SmsCharset) -> usize {
    text.chars().filter_map(|c| charset.cost(c)).sum()
}

/// `text` in characters `charset` can carry, with each run of white space or control
/// characters as one space.
fn transliterate(text: &str, charset: SmsCharset) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if c.is_whitespace() || c.is_control() {
            out.push(' ');
        } else if charset.cost(c).is_some() {
            out.push(c);
        } else {
            let folded = fold(c).unwrap_or("?");
            out.extend(folded.chars().filter(|f| charset.cost(*f).is_some()));
        }
    }
    out.split(' ').filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" ")
}

/// `title` cut to `budget` septets, ending in "..." when it was shortened.
fn fit(title: &str, budget: usize, charset: SmsCharset) -> String {
    if septets(title, charset) <= budget {
        return title.to_owned();
    }
    let room = budget.saturating_sub(ELLIPSIS.len());
    let mut used = 0;
    let kept: String = title
        .chars()
        .take_while(|c| {
            used += charset.cost(*c).unwrap_or(0);
            used <= room
        })
        .collect();
    let kept = kept.trim_end();
    if kept.is_empty() { String::new() } else { format!("{kept}{ELLIPSIS}") }
}

/// An ASCII stand-in for a character GSM-7 or the modem cannot carry.
fn fold(c: char) -> Option<&'static str> {
    const FOLDS: &[(&str, &str)] = &[
        ("ÀÁÂÃÄÅĀĂĄǍΑ", "A"),
        ("àáâãäåāăąǎª", "a"),
        ("ÇĆĈĊČ", "C"),
        ("çćĉċč¢", "c"),
        ("ĎĐÐΔ", "D"),
        ("ďđð", "d"),
        ("ÈÉÊËĒĔĖĘĚΕ", "E"),
        ("èéêëēĕėęě", "e"),
        ("Φ", "F"),
        ("ĜĞĠĢΓ", "G"),
        ("ĝğġģ", "g"),
        ("ĤĦ", "H"),
        ("ĥħ", "h"),
        ("ÌÍÎÏĨĪĬĮİΙ", "I"),
        ("ìíîïĩīĭįı", "i"),
        ("Ĵ", "J"),
        ("ĵ", "j"),
        ("ĶΚ", "K"),
        ("ķĸ", "k"),
        ("ĹĻĽĿŁΛ", "L"),
        ("ĺļľŀł", "l"),
        ("ÑŃŅŇŊ", "N"),
        ("ñńņňŉŋ", "n"),
        ("ÒÓÔÕÖØŌŎŐΩΟ", "O"),
        ("òóôõöøōŏőº", "o"),
        ("Π", "P"),
        ("ŔŖŘ", "R"),
        ("ŕŗř", "r"),
        ("ŚŜŞŠȘΣ§", "S"),
        ("śŝşšș", "s"),
        ("ŢŤŦȚ", "T"),
        ("ţťŧț", "t"),
        ("ÙÚÛÜŨŪŬŮŰŲ", "U"),
        ("ùúûüũūŭůűų", "u"),
        ("Ŵ", "W"),
        ("ŵ", "w"),
        ("ΞΧ", "X"),
        ("×", "x"),
        ("ÝŶŸ", "Y"),
        ("ýÿŷ", "y"),
        ("ŹŻŽ", "Z"),
        ("źżž", "z"),
        ("Æ", "AE"),
        ("æ", "ae"),
        ("Œ", "OE"),
        ("œ", "oe"),
        ("ß", "ss"),
        ("Þ", "Th"),
        ("þ", "th"),
        ("Θ", "TH"),
        ("Ψ", "PS"),
        ("Ĳ", "IJ"),
        ("ĳ", "ij"),
        ("£", "GBP"),
        ("¥", "JPY"),
        ("€", "EUR"),
        ("¡", "!"),
        ("¿", "?"),
        ("‘’‚‛′´`", "'"),
        ("“”„‟″«»", "\""),
        ("‐‑‒–—―−", "-"),
        ("…", "..."),
        ("•·", "."),
    ];
    FOLDS.iter().find(|(from, _)| from.contains(c)).map(|(_, to)| *to)
}
