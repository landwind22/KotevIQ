//! The blind test of a released bid (FR-100, ADR-0094).
//!
//! Two people score the bid as it was before Final Polish and as it went out. Nobody tells them which is which. This
//! module writes the sheet that they fill in, reads it back and adds it up. The sheet is a CSV file, because every
//! office program opens one.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use kotev_domain::readiness::{Criterion, Tally};
use kotev_domain::tender::Score;

/// What a spreadsheet takes for the beginning of a formula, with the wide forms of some East Asian keyboards.
const FORMULA_STARTS: [char; 8] = ['=', '+', '-', '@', '＝', '＋', '－', '＠'];
/// The columns of the sheet that hold the scores of the first and of the second version.
const SCORES_AT: usize = 3;

/// What an evaluator gives the answer to a clause. On the sheet it is 0, 1 or 2, so no language gets in the way.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mark {
    NoAnswer,
    Partly,
    InFull,
}

impl Mark {
    fn read(cell: &str) -> Option<Self> {
        match cell.trim() {
            "0" => Some(Self::NoAnswer),
            "1" => Some(Self::Partly),
            "2" => Some(Self::InFull),
            _ => None,
        }
    }

    const fn score(self) -> Score {
        match self {
            Self::NoAnswer => Score::Zero,
            Self::Partly => Score::Half,
            Self::InFull => Score::Full,
        }
    }
}

/// The words of a sheet in the language of whoever fills it in.
#[derive(Debug, Clone, Copy)]
pub struct SheetWords {
    pub title: &'static str,
    pub how: &'static str,
    pub columns: [&'static str; 6],
    /// Between two cells. A French Windows opens a file with commas in one column.
    pub separator: char,
}

/// One line of the sheet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SheetRow {
    /// The clause and the page.
    pub place: String,
    pub quote: String,
}

/// The sheet of one evaluator. The words of a tender come from outside, so no cell can begin a formula.
pub fn write_sheet(code: &str, words: &SheetWords, rows: &[SheetRow]) -> String {
    // The mark tells Excel that the file is UTF-8.
    let mut sheet = String::from("\u{feff}");
    let mut line = |cells: &[&str]| {
        let cells: Vec<String> = cells.iter().map(|cell| quoted(cell)).collect();
        let _ = write!(sheet, "{}\r\n", cells.join(words.separator.encode_utf8(&mut [0; 4])));
    };
    line(&[words.title, code]);
    line(&[words.how]);
    line(&words.columns);
    for (row, number) in rows.iter().zip(1u32..) {
        line(&[&number.to_string(), &row.place, &row.quote, "", "", ""]);
    }
    sheet
}

fn quoted(cell: &str) -> String {
    let one_line = cell.split(|c: char| c.is_control() || c.is_whitespace()).filter(|part| !part.is_empty());
    let mut text = String::from("\"");
    // An office program that is set to another separator begins a cell at each of those, also inside these quotes.
    let mut can_begin_a_cell = true;
    for c in one_line.collect::<Vec<_>>().join(" ").chars() {
        if can_begin_a_cell && FORMULA_STARTS.contains(&c) {
            text.push('\'');
        }
        can_begin_a_cell = matches!(c, ',' | ';' | '"') || (can_begin_a_cell && c == ' ');
        if c == '"' {
            text.push('"');
        }
        text.push(c);
    }
    text.push('"');
    text
}

/// Why a sheet that came back cannot be used.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SheetProblem {
    /// These lines lack a 0, 1 or 2 for one of the versions, or say two different things.
    Unfinished(Vec<u32>),
}

/// The marks for the first and for the second version, in the order of the criteria.
pub type Marks = Vec<[Mark; 2]>;

/// Finds which of `codes` the sheet carries.
pub fn code_on_sheet<'a>(sheet: &str, codes: &[&'a str]) -> Option<&'a str> {
    let cells = cells_of(sheet, separator_of(sheet));
    let first = cells.first()?;
    codes.iter().copied().find(|code| first.iter().any(|cell| cell.trim().eq_ignore_ascii_case(code)))
}

/// Reads the marks of `criteria` clauses. What stands in any other cell counts for nothing.
pub fn read_marks(sheet: &str, criteria: usize) -> Result<Marks, SheetProblem> {
    let mut found: BTreeMap<usize, Option<[Mark; 2]>> = BTreeMap::new();
    for row in cells_of(sheet, separator_of(sheet)) {
        let Some(number) = row.first().and_then(|cell| cell.trim().parse::<usize>().ok()) else { continue };
        let mark = |at: usize| row.get(at).and_then(|cell| Mark::read(cell));
        let marks = mark(SCORES_AT).zip(mark(SCORES_AT + 1)).map(|(first, second)| [first, second]);
        found.entry(number).and_modify(|before| *before = before.filter(|b| Some(*b) == marks)).or_insert(marks);
    }
    let marks: Vec<Option<[Mark; 2]>> = (1..=criteria).map(|number| found.get(&number).copied().flatten()).collect();
    let open: Vec<u32> = marks.iter().zip(1u32..).filter(|(marks, _)| marks.is_none()).map(|(_, n)| n).collect();
    if open.is_empty() { Ok(marks.into_iter().flatten().collect()) } else { Err(SheetProblem::Unfinished(open)) }
}

/// The office program that saved the sheet chose what stands between two cells. The first line tells which.
fn separator_of(sheet: &str) -> char {
    let first = sheet.split(['\r', '\n']).next().unwrap_or_default();
    [';', '\t', ','].into_iter().find(|separator| first.contains(*separator)).unwrap_or(',')
}

/// The cells of a CSV file (RFC 4180), line by line. A quoted cell can hold line breaks. The quotes themselves are left
/// out, also a doubled one that stands for a quote in the text: nobody reads that text again.
fn cells_of(sheet: &str, separator: char) -> Vec<Vec<String>> {
    let mut lines = vec![vec![String::new()]];
    let mut is_quoted = false;
    let mut rest = sheet.trim_start_matches('\u{feff}').chars().peekable();
    while let Some(c) = rest.next() {
        let Some(line) = lines.last_mut() else { break };
        let Some(cell) = line.last_mut() else { break };
        match c {
            '"' => is_quoted = !is_quoted,
            _ if is_quoted => cell.push(c),
            '\r' if rest.peek() == Some(&'\n') => {}
            // Excel for the Mac can end a line with a carriage return alone.
            '\r' | '\n' => lines.push(vec![String::new()]),
            _ if c == separator => line.push(String::new()),
            _ => cell.push(c),
        }
    }
    lines
}

/// What one evaluator found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BlindResult {
    pub original_bp: u16,
    pub polished_bp: u16,
    /// The Compliance Rail gave these clauses every point, and the evaluator found no answer in the bid that went out.
    pub no_answer_found: u32,
}

/// Adds up the marks with the weights that the Compliance Rail used. None when there is nothing to score.
pub fn add_up(criteria: &[Criterion], marks: &Marks, polished_first: bool) -> Option<BlindResult> {
    let (mut original, mut polished) = (Tally::default(), Tally::default());
    let mut no_answer_found = 0;
    for (criterion, [first, second]) in criteria.iter().zip(marks) {
        let (before, after) = if polished_first { (second, first) } else { (first, second) };
        original.add(criterion.weight, before.score());
        polished.add(criterion.weight, after.score());
        no_answer_found += u32::from(criterion.counted_in_full && *after == Mark::NoAnswer);
    }
    Some(BlindResult { original_bp: original.basis_points()?, polished_bp: polished.basis_points()?, no_answer_found })
}

#[cfg(test)]
#[allow(clippy::unwrap_used, reason = "a panic in a test is a failed assertion")]
mod tests {
    use kotev_domain::tender::Weight;
    use kotev_testkit::fixtures::id;

    use super::*;

    const WORDS: SheetWords = SheetWords {
        title: "Blind test",
        how: "Give 0, 1 or 2.",
        columns: ["No.", "Clause", "Requirement", "First version", "Second version", "Notes"],
        separator: ',',
    };

    fn row(quote: &str) -> SheetRow {
        SheetRow { place: "6.2.1, page 21".to_owned(), quote: quote.to_owned() }
    }

    /// Fills the two score cells of each line, as an evaluator does.
    fn filled(sheet: &str, marks: &[&str]) -> String {
        let mut marks = marks.iter();
        let fill = |line: &str| match line.strip_suffix(",\"\",\"\",\"\"") {
            Some(line) => format!("{line},{},seen", marks.next().unwrap()),
            None => line.to_owned(),
        };
        sheet.lines().map(fill).collect::<Vec<_>>().join("\n")
    }

    #[test]
    fn fr_100_a_sheet_that_comes_back_gives_the_marks_whatever_program_saved_it() {
        let sheet = write_sheet("BT-7KQ2M9XD", &WORDS, &[row("Hold a \"valid\" certificate,\nin date"), row("Two")]);
        let back = filled(&sheet, &["2,1", "0,2"]);
        let marks = vec![[Mark::InFull, Mark::Partly], [Mark::NoAnswer, Mark::InFull]];
        assert_eq!(code_on_sheet(&back, &["BT-00000000", "BT-7KQ2M9XD"]), Some("BT-7KQ2M9XD"));
        assert_eq!(read_marks(&back, 2), Ok(marks.clone()));

        // LibreOffice drops the quotes that it does not need, and Excel writes what Windows is set to.
        let other = "Blind test;bt-7kq2m9xd;;\r\nHow\r\n1;6.2.1;\"Hold; a\r\nline\";2;1\r\n2;x;Two; 0 ;2\r\n;;;;\r\n";
        assert_eq!(code_on_sheet(other, &["BT-7KQ2M9XD"]), Some("BT-7KQ2M9XD"));
        assert_eq!(read_marks(other, 2), Ok(marks.clone()));
        let mac = "Blind test,BT-7KQ2M9XD,,\rHow\r1,6.2.1,\"Hold; a\rline\",2,1\r2,x,Two,0,2\r";
        assert_eq!(code_on_sheet(mac, &["BT-7KQ2M9XD"]), Some("BT-7KQ2M9XD"));
        assert_eq!(read_marks(mac, 2), Ok(marks));
        assert_eq!(code_on_sheet("Budget,2027\n1,a,b,2,2\n", &["BT-7KQ2M9XD"]), None);
        assert_eq!(code_on_sheet("", &["BT-7KQ2M9XD"]), None);
    }

    #[test]
    fn fr_100_a_line_without_two_marks_is_named_and_nothing_is_counted() {
        let sheet = write_sheet("BT-7KQ2M9XD", &WORDS, &[row("One"), row("Two"), row("Three"), row("Four")]);
        assert_eq!(read_marks(&sheet, 4), Err(SheetProblem::Unfinished(vec![1, 2, 3, 4])));
        let partly = filled(&sheet, &["2,1", "3,1", "2,", "1,1"]);
        assert_eq!(read_marks(&partly, 4), Err(SheetProblem::Unfinished(vec![2, 3])));
        // The same line twice is no problem as long as both say the same.
        let twice = filled(&sheet, &["2,1", "2,1", "2,1", "1,1"]) + "\n4,x,Four,1,1,\n3,x,Three,0,1,\n";
        assert_eq!(read_marks(&twice, 4), Err(SheetProblem::Unfinished(vec![3])));
    }

    #[test]
    fn owasp_csv_no_word_of_a_tender_begins_a_formula() {
        for start in ["=1+1", "+1", "-1", "@SUM(A1)", "\t=1", "\r\n=1", "  =1", "＝1", "\u{0}=1"] {
            let sheet = write_sheet("BT-7KQ2M9XD", &WORDS, &[row(start)]);
            let cells = cells_of(&sheet, ',');
            assert!(cells[3][2].starts_with('\''), "{start:?} gave {:?}", cells[3][2]);
        }
        // The program that opens the sheet can be set to another separator than the one that this PC wrote.
        let inside = "Supply pipes;=1+1, -2 ;  \"@SUM(A1)\",\t+3;-4";
        for separator in [',', ';', '\t'] {
            let sheet = write_sheet("BT-7KQ2M9XD", &SheetWords { separator, ..WORDS }, &[row(inside)]);
            for read_with in [',', ';', '\t'] {
                // Excel heeds quotes only where a cell begins, so behind the first cell they protect nothing.
                for cell in sheet.lines().flat_map(|line| line.split(read_with)) {
                    let begins = cell.trim_start_matches([' ', '"']);
                    assert!(!begins.starts_with(FORMULA_STARTS), "{separator:?} read with {read_with:?}: {cell:?}");
                }
            }
        }
    }

    #[test]
    fn fr_100_both_versions_are_added_up_with_the_weights_of_the_rail_and_put_back_in_their_order() {
        let criterion = |n, weight, counted_in_full| Criterion {
            req_id: id(n),
            weight: Weight::from_thousandths(weight).unwrap(),
            counted_in_full,
        };
        let criteria = [criterion(1, 3_000, true), criterion(2, 1_000, true), criterion(3, 1_000, false)];
        let marks =
            vec![[Mark::InFull, Mark::Partly], [Mark::NoAnswer, Mark::NoAnswer], [Mark::NoAnswer, Mark::InFull]];
        let read_first = BlindResult { original_bp: 5_000, polished_bp: 6_000, no_answer_found: 1 };
        assert_eq!(add_up(&criteria, &marks, true), Some(read_first));
        let read_second = BlindResult { original_bp: 6_000, polished_bp: 5_000, no_answer_found: 1 };
        assert_eq!(add_up(&criteria, &marks, false), Some(read_second));
        let answered = BlindResult { original_bp: 5_000, polished_bp: 10_000, no_answer_found: 0 };
        assert_eq!(add_up(&criteria[..1], &marks[..1].to_vec(), true), Some(answered));
        assert_eq!(add_up(&[], &Vec::new(), false), None);
    }
}
