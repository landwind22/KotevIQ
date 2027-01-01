//! Linear-time detector for high-stakes EPC tender fields and OCR look-alike characters.

/// Scanned pages below this OCR confidence score (0..=100) are flagged for human review.
pub const LOW_OCR_CONFIDENCE_THRESHOLD: u8 = 85;

/// Bounds critical-field metadata returned per clause.
pub const MAX_CRITICAL_FIELDS_PER_CLAUSE: usize = 32;

const CLEAN_STANDARD_PREFIXES: &[&str] = &[
    "ISO", "IEC", "ASME", "API", "ASTM", "DIN", "EN", "BS", "ANSI", "IEEE", "NFPA", "NORSOK", "DNV", "OHSAS", "NACE",
    "AWS", "CSA", "SNI", "NF", "PED", "ATEX", "NDT",
];

const CORRUPTED_STANDARD_PREFIXES: &[&str] = &[
    "IS0", "1SO", "lSO", "I5O", "1EC", "lEC", "A5ME", "ASNE", "AP1", "APl", "A5TM", "D1N", "DlN", "1EEE", "lEEE",
    "NORS0K", "0HSAS", "OH5AS",
];

const CHEMICAL_FORMULAS: &[&str] = &["CO2", "H2O", "NO2", "SO2", "H2S", "CH4", "N2O", "NH3", "PM10"];

const CURRENCY_CODES: &[&str] = &["USD", "EUR", "GBP", "NGN", "XOF", "XAF", "CFA", "CHF", "CAD", "AUD", "ZAR"];

const CURRENCY_SCALES: &[&str] = &["milliard", "milliards", "million", "millions", "k", "m", "b"];

const UNITS: &[&str] = &[
    "inches", "semaines", "heures", "tonnes", "months", "years", "weeks", "hours", "jours", "pages", "inch", "days",
    "tons", "mois", "jour", "ans", "day", "bar", "psi", "mpa", "kpa", "kva", "mm", "cm", "km", "ft", "in", "kv", "mw",
    "kw", "hz", "kg", "m3", "m²", "m2", "l", "m", "t",
];

const MONTHS: &[&str] = &[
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
    "jan",
    "feb",
    "mar",
    "apr",
    "jun",
    "jul",
    "aug",
    "sep",
    "sept",
    "oct",
    "nov",
    "dec",
    "janvier",
    "février",
    "fevrier",
    "mars",
    "avril",
    "mai",
    "juin",
    "juillet",
    "août",
    "aout",
    "septembre",
    "octobre",
    "novembre",
    "décembre",
    "decembre",
    "févr",
    "avr",
    "juil",
    "déc",
];

/// Category of a high-consequence tender value.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum CriticalFieldKind {
    PartOrStandardCode,
    MonetaryOrPercentage,
    QuantityOrUnit,
    DateOrDeadline,
}

impl CriticalFieldKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::PartOrStandardCode => "part_or_standard_code",
            Self::MonetaryOrPercentage => "monetary_or_percentage",
            Self::QuantityOrUnit => "quantity_or_unit",
            Self::DateOrDeadline => "date_or_deadline",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "part_or_standard_code" => Some(Self::PartOrStandardCode),
            "monetary_or_percentage" => Some(Self::MonetaryOrPercentage),
            "quantity_or_unit" => Some(Self::QuantityOrUnit),
            "date_or_deadline" => Some(Self::DateOrDeadline),
            _ => None,
        }
    }
}

/// One detected field with exact Unicode scalar offsets `[char_start, char_end)` in the clause text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CriticalField {
    pub kind: CriticalFieldKind,
    pub value: String,
    pub char_start: u32,
    pub char_end: u32,
    pub lookalike: bool,
}

#[derive(Debug, Clone, Copy)]
struct Span {
    kind: CriticalFieldKind,
    start: usize,
    end: usize,
    lookalike: bool,
}

const fn is_lookalike_char(c: char) -> bool {
    matches!(c, 'O' | 'o' | 'I' | 'l')
}

const fn is_fuzzy_digit(c: char) -> bool {
    c.is_ascii_digit() || is_lookalike_char(c)
}

const fn is_h_space(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\u{00a0}' | '\u{202f}')
}

fn is_word_char(c: char) -> bool {
    c.is_alphanumeric()
}

fn is_boundary_before(chars: &[char], idx: usize) -> bool {
    idx == 0 || !is_word_char(chars[idx - 1])
}

fn is_boundary_after(chars: &[char], idx: usize) -> bool {
    idx >= chars.len() || !is_word_char(chars[idx])
}

fn slice_string(chars: &[char], start: usize, end: usize) -> String {
    chars[start..end].iter().collect()
}

fn slice_lower(chars: &[char], start: usize, end: usize) -> String {
    chars[start..end].iter().copied().flat_map(char::to_lowercase).collect()
}

fn has_ascii_digit(chars: &[char], start: usize, end: usize) -> bool {
    chars[start..end].iter().any(char::is_ascii_digit)
}

fn has_lookalike_in_numeric(chars: &[char], start: usize, end: usize) -> bool {
    has_ascii_digit(chars, start, end) && chars[start..end].iter().any(|c| is_lookalike_char(*c))
}

fn skip_h_spaces(chars: &[char], mut idx: usize) -> usize {
    while idx < chars.len() && is_h_space(chars[idx]) {
        idx += 1;
    }
    idx
}

fn word_end(chars: &[char], mut idx: usize) -> usize {
    while idx < chars.len() && is_word_char(chars[idx]) {
        idx += 1;
    }
    idx
}

fn token_end_code(chars: &[char], mut idx: usize) -> usize {
    while idx < chars.len() {
        let c = chars[idx];
        if c.is_ascii_alphanumeric() || matches!(c, '-' | '/' | ':' | '.') {
            if matches!(c, '-' | '/' | ':' | '.') && (idx + 1 >= chars.len() || !chars[idx + 1].is_ascii_alphanumeric())
            {
                break;
            }
            idx += 1;
        } else {
            break;
        }
    }
    idx
}

fn scan_fuzzy_number(chars: &[char], start: usize) -> Option<(usize, bool)> {
    let mut i = start;
    if i >= chars.len() || !is_fuzzy_digit(chars[i]) {
        return None;
    }
    let mut saw_digit = chars[i].is_ascii_digit();
    let mut saw_lookalike = is_lookalike_char(chars[i]);
    i += 1;
    while i < chars.len() {
        let c = chars[i];
        if c.is_ascii_digit() {
            saw_digit = true;
            i += 1;
        } else if is_lookalike_char(c) {
            saw_lookalike = true;
            i += 1;
        } else if matches!(c, ',' | '.') && i + 1 < chars.len() && is_fuzzy_digit(chars[i + 1]) {
            i += 1;
        } else if is_h_space(c) {
            let next = skip_h_spaces(chars, i);
            if next + 3 <= chars.len()
                && chars[next..next + 3].iter().all(|ch| is_fuzzy_digit(*ch))
                && (next + 3 >= chars.len() || !chars[next + 3].is_ascii_alphanumeric())
            {
                saw_digit |= chars[next..next + 3].iter().any(char::is_ascii_digit);
                saw_lookalike |= chars[next..next + 3].iter().any(|ch| is_lookalike_char(*ch));
                i = next + 3;
            } else {
                break;
            }
        } else {
            break;
        }
    }
    (saw_digit && i > start).then_some((i, saw_lookalike))
}

fn scan_fuzzy_digits(chars: &[char], start: usize, min_len: usize, max_len: usize) -> Option<usize> {
    let mut i = start;
    while i < chars.len() && i - start < max_len && is_fuzzy_digit(chars[i]) {
        i += 1;
    }
    let len = i - start;
    if len < min_len || !has_ascii_digit(chars, start, i) {
        return None;
    }
    Some(i)
}

fn match_numeric_date(chars: &[char], start: usize) -> Option<Span> {
    if !is_boundary_before(chars, start) {
        return None;
    }
    if let Some(y_end) = scan_fuzzy_digits(chars, start, 4, 4)
        && y_end + 1 < chars.len()
        && chars[y_end] == '-'
        && let Some(m_end) = scan_fuzzy_digits(chars, y_end + 1, 2, 2)
        && m_end + 1 < chars.len()
        && chars[m_end] == '-'
        && let Some(d_end) = scan_fuzzy_digits(chars, m_end + 1, 2, 2)
        && is_boundary_after(chars, d_end)
    {
        return Some(Span {
            kind: CriticalFieldKind::DateOrDeadline,
            start,
            end: d_end,
            lookalike: has_lookalike_in_numeric(chars, start, d_end),
        });
    }
    let d_end = scan_fuzzy_digits(chars, start, 1, 2)?;
    let sep = *chars.get(d_end)?;
    if !matches!(sep, '/' | '.' | '-') {
        return None;
    }
    let m_end = scan_fuzzy_digits(chars, d_end + 1, 1, 2)?;
    if chars.get(m_end) != Some(&sep) {
        return None;
    }
    let y_end = scan_fuzzy_digits(chars, m_end + 1, 4, 4)?;
    if !is_boundary_after(chars, y_end) {
        return None;
    }
    Some(Span {
        kind: CriticalFieldKind::DateOrDeadline,
        start,
        end: y_end,
        lookalike: has_lookalike_in_numeric(chars, start, y_end),
    })
}

fn match_month(chars: &[char], start: usize) -> Option<usize> {
    let mut end = word_end(chars, start);
    if end == start {
        return None;
    }
    let lower = slice_lower(chars, start, end);
    if MONTHS.contains(&lower.as_str()) {
        if chars.get(end) == Some(&'.') {
            end += 1;
        }
        return Some(end);
    }
    None
}

fn match_written_date(chars: &[char], start: usize) -> Option<Span> {
    if !is_boundary_before(chars, start) {
        return None;
    }
    if let Some(d_end) = scan_fuzzy_digits(chars, start, 1, 2) {
        let mut after_day = d_end;
        let ord = slice_lower(chars, after_day, (after_day + 2).min(chars.len()));
        if ord == "er" || ord == "st" || ord == "nd" || ord == "rd" || ord == "th" {
            after_day += 2;
        }
        let m_start = skip_h_spaces(chars, after_day);
        if m_start > after_day
            && let Some(m_end) = match_month(chars, m_start)
        {
            let y_start = skip_h_spaces(chars, m_end);
            if y_start > m_end
                && let Some(y_end) = scan_fuzzy_digits(chars, y_start, 4, 4)
                && is_boundary_after(chars, y_end)
            {
                let lookalike =
                    has_lookalike_in_numeric(chars, start, d_end) || has_lookalike_in_numeric(chars, y_start, y_end);
                return Some(Span { kind: CriticalFieldKind::DateOrDeadline, start, end: y_end, lookalike });
            }
        }
    }
    let m_end = match_month(chars, start)?;
    let d_start = skip_h_spaces(chars, m_end);
    if d_start == m_end {
        return None;
    }
    let d_end = scan_fuzzy_digits(chars, d_start, 1, 2)?;
    let mut after_day = d_end;
    if after_day < chars.len() && chars[after_day] == ',' {
        after_day += 1;
    }
    let y_start = skip_h_spaces(chars, after_day);
    if y_start == after_day {
        return None;
    }
    let y_end = scan_fuzzy_digits(chars, y_start, 4, 4)?;
    if !is_boundary_after(chars, y_end) {
        return None;
    }
    let lookalike = has_lookalike_in_numeric(chars, d_start, d_end) || has_lookalike_in_numeric(chars, y_start, y_end);
    Some(Span { kind: CriticalFieldKind::DateOrDeadline, start, end: y_end, lookalike })
}

fn match_currency_code(chars: &[char], start: usize) -> Option<usize> {
    let end = word_end(chars, start);
    if end - start != 3 || !is_boundary_before(chars, start) {
        return None;
    }
    let token = slice_string(chars, start, end);
    CURRENCY_CODES.contains(&token.as_str()).then_some(end)
}

fn extend_currency_scale(chars: &[char], end: usize) -> usize {
    let next = skip_h_spaces(chars, end);
    let w_end = word_end(chars, next);
    if w_end > next {
        let word = slice_lower(chars, next, w_end);
        if CURRENCY_SCALES.contains(&word.as_str()) && is_boundary_after(chars, w_end) {
            return w_end;
        }
    }
    end
}

#[derive(Clone, Copy, Default)]
struct CodeRunMemo {
    start: usize,
    end: usize,
    last_upper: Option<usize>,
    last_digit: Option<usize>,
    last_bad_lower: Option<usize>,
    last_sep: Option<usize>,
    last_dot_colon: Option<usize>,
}

#[derive(Default)]
struct ScanMemo {
    failed_num_until: usize,
    code: CodeRunMemo,
}

fn code_run_info(chars: &[char], start: usize, memo: &mut ScanMemo) -> CodeRunMemo {
    if start >= memo.code.start && start < memo.code.end {
        return memo.code;
    }
    let end = token_end_code(chars, start);
    let mut run = CodeRunMemo { start, end, ..CodeRunMemo::default() };
    for (offset, &c) in chars[start..end].iter().enumerate() {
        let pos = start + offset;
        if c.is_ascii_uppercase() {
            run.last_upper = Some(pos);
        } else if c.is_ascii_digit() {
            run.last_digit = Some(pos);
        } else if c.is_ascii_lowercase() && !is_lookalike_char(c) {
            run.last_bad_lower = Some(pos);
        } else if matches!(c, '-' | '/') {
            run.last_sep = Some(pos);
        } else if matches!(c, '.' | ':') {
            run.last_dot_colon = Some(pos);
        }
    }
    memo.code = run;
    run
}

fn scan_fuzzy_number_memo(chars: &[char], start: usize, memo: &mut ScanMemo) -> Option<(usize, bool)> {
    if start < memo.failed_num_until {
        return None;
    }
    scan_fuzzy_number(chars, start)
}

fn match_monetary_or_percent(chars: &[char], start: usize, memo: &mut ScanMemo) -> Option<Span> {
    if matches!(chars[start], '$' | '€' | '£') {
        let num_start = skip_h_spaces(chars, start + 1);
        if let Some((num_end, lookalike)) = scan_fuzzy_number_memo(chars, num_start, memo)
            && is_boundary_after(chars, num_end)
        {
            let end = extend_currency_scale(chars, num_end);
            return Some(Span { kind: CriticalFieldKind::MonetaryOrPercentage, start, end, lookalike });
        }
    }
    if let Some(code_end) = match_currency_code(chars, start) {
        let num_start = skip_h_spaces(chars, code_end);
        if let Some((num_end, lookalike)) = scan_fuzzy_number_memo(chars, num_start, memo)
            && is_boundary_after(chars, num_end)
        {
            let end = extend_currency_scale(chars, num_end);
            return Some(Span { kind: CriticalFieldKind::MonetaryOrPercentage, start, end, lookalike });
        }
    }
    if !is_boundary_before(chars, start) {
        return None;
    }
    let (num_end, lookalike) = scan_fuzzy_number_memo(chars, start, memo)?;
    if !is_boundary_after(chars, num_end) {
        return None;
    }
    let after = skip_h_spaces(chars, num_end);
    if after < chars.len() && chars[after] == '%' {
        return Some(Span { kind: CriticalFieldKind::MonetaryOrPercentage, start, end: after + 1, lookalike });
    }
    if after > num_end {
        if let Some(code_end) = match_currency_code(chars, after) {
            return Some(Span { kind: CriticalFieldKind::MonetaryOrPercentage, start, end: code_end, lookalike });
        }
        if after < chars.len() && matches!(chars[after], '€' | '£' | '$') {
            return Some(Span { kind: CriticalFieldKind::MonetaryOrPercentage, start, end: after + 1, lookalike });
        }
    }
    None
}

fn is_valid_litre_unit(chars: &[char], num_end: usize, unit_start: usize, unit: &str) -> bool {
    unit != "l" || (chars[unit_start] == 'L' && unit_start > num_end)
}

fn match_quantity(chars: &[char], start: usize, memo: &mut ScanMemo) -> Option<Span> {
    if !is_boundary_before(chars, start) {
        return None;
    }
    let (num_end, lookalike) = scan_fuzzy_number_memo(chars, start, memo)?;
    let unit_start = skip_h_spaces(chars, num_end);
    let unit_end = word_end(chars, unit_start);
    if unit_end > unit_start {
        let unit = slice_lower(chars, unit_start, unit_end);
        if is_valid_litre_unit(chars, num_end, unit_start, &unit)
            && UNITS.contains(&unit.as_str())
            && is_boundary_after(chars, unit_end)
        {
            return Some(Span { kind: CriticalFieldKind::QuantityOrUnit, start, end: unit_end, lookalike });
        }
    }
    memo.failed_num_until = memo.failed_num_until.max(num_end);
    None
}

fn segment_has_numeric_lookalike(seg: &[char]) -> bool {
    let mut i = 0;
    while i < seg.len() {
        if !is_fuzzy_digit(seg[i]) {
            i += 1;
            continue;
        }
        let run_start = i;
        while i < seg.len() && is_fuzzy_digit(seg[i]) {
            i += 1;
        }
        let run = &seg[run_start..i];
        let has_digit = run.iter().any(char::is_ascii_digit);
        let has_look = run.iter().any(|c| is_lookalike_char(*c));
        if has_digit && has_look && (run_start == 0 || run[0].is_ascii_digit()) {
            return true;
        }
    }
    false
}

fn code_has_lookalike(chars: &[char], start: usize, end: usize) -> bool {
    for part in chars[start..end].split(|c| matches!(c, '-' | '/' | ':' | '.')) {
        if segment_has_numeric_lookalike(part) {
            return true;
        }
    }
    false
}

fn match_standard_code(chars: &[char], start: usize, memo: &mut ScanMemo) -> Option<Span> {
    if !is_boundary_before(chars, start) {
        return None;
    }
    let p_end = word_end(chars, start);
    if p_end - start < 2 {
        return None;
    }
    let prefix = slice_string(chars, start, p_end);
    let prefix_corrupted = if CLEAN_STANDARD_PREFIXES.contains(&prefix.as_str()) {
        false
    } else if CORRUPTED_STANDARD_PREFIXES.contains(&prefix.as_str()) {
        true
    } else {
        return None;
    };
    let next = if chars.get(p_end) == Some(&'-') { p_end + 1 } else { skip_h_spaces(chars, p_end) };
    if next == p_end || next >= chars.len() {
        return None;
    }
    let run = code_run_info(chars, next, memo);
    if run.end <= next || run.last_digit.is_none_or(|pos| pos < next) {
        return None;
    }
    let lookalike = prefix_corrupted || code_has_lookalike(chars, next, run.end);
    Some(Span { kind: CriticalFieldKind::PartOrStandardCode, start, end: run.end, lookalike })
}

fn match_part_code(chars: &[char], start: usize, memo: &mut ScanMemo) -> Option<Span> {
    if !is_boundary_before(chars, start) || !chars[start].is_ascii_alphanumeric() {
        return None;
    }
    let run = code_run_info(chars, start, memo);
    if run.end - start < 3
        || run.last_upper.is_none_or(|pos| pos < start)
        || run.last_digit.is_none_or(|pos| pos < start)
        || run.last_bad_lower.is_some_and(|pos| pos >= start)
        || (run.last_sep.is_none_or(|pos| pos < start) && run.last_dot_colon.is_some_and(|pos| pos >= start))
    {
        return None;
    }
    let raw = slice_string(chars, start, run.end);
    if CHEMICAL_FORMULAS.contains(&raw.as_str()) {
        return None;
    }
    let lookalike = code_has_lookalike(chars, start, run.end);
    Some(Span { kind: CriticalFieldKind::PartOrStandardCode, start, end: run.end, lookalike })
}

/// Detects EPC standard/part codes, monetary/percentage values, quantities, and dates in `text`,
/// returning non-overlapping spans sorted by Unicode character offset and capped at
/// [`MAX_CRITICAL_FIELDS_PER_CLAUSE`].
pub fn detect_critical_fields(text: &str) -> Vec<CriticalField> {
    let chars: Vec<char> = text.chars().collect();
    let mut spans: Vec<Span> = Vec::new();
    let mut memo = ScanMemo::default();
    let mut i = 0;
    while i < chars.len() && spans.len() < MAX_CRITICAL_FIELDS_PER_CLAUSE {
        if let Some(span) = match_numeric_date(&chars, i)
            .or_else(|| match_written_date(&chars, i))
            .or_else(|| match_standard_code(&chars, i, &mut memo))
            .or_else(|| match_monetary_or_percent(&chars, i, &mut memo))
            .or_else(|| match_quantity(&chars, i, &mut memo))
            .or_else(|| match_part_code(&chars, i, &mut memo))
        {
            let next = span.end;
            spans.push(span);
            i = next.max(i + 1);
            continue;
        }
        i += 1;
    }
    spans
        .into_iter()
        .filter_map(|s| {
            let char_start = u32::try_from(s.start).ok()?;
            let char_end = u32::try_from(s.end).ok()?;
            Some(CriticalField {
                kind: s.kind,
                value: slice_string(&chars, s.start, s.end),
                char_start,
                char_end,
                lookalike: s.lookalike,
            })
        })
        .collect()
}
