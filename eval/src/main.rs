//! `kotev-eval --set smoke|full [--report <file.json>] [--golden <dir>]`
//!
//! Runs a golden set through the engine, prints a table per tender and overall, writes the JSON
//! report when asked, and exits 0 when every target is met, 1 when one is missed, and 2 when the
//! run itself cannot be made (bad arguments, a malformed golden file, a refused event).
#![allow(
    clippy::print_stdout,
    clippy::print_stderr,
    reason = "a command-line tool reports to its terminal; it prints identifiers and numbers, never tender text"
)]

use std::path::PathBuf;
use std::process::ExitCode;

use kotev_eval::golden::Set;
use kotev_eval::score::{MissReason, Ratio, Scores, Target, TenderScore};
use kotev_eval::{Report, evaluate};

const USAGE: &str = "usage: kotev-eval --set smoke|full [--report <file.json>] [--golden <dir>]";

struct Args {
    set: Set,
    report: Option<PathBuf>,
    golden: PathBuf,
}

fn parse_args(mut args: impl Iterator<Item = String>) -> Result<Args, String> {
    let (mut set, mut report, mut golden) = (None, None, None);
    while let Some(flag) = args.next() {
        let value = args.next().ok_or_else(|| format!("{flag} needs a value"))?;
        match flag.as_str() {
            "--set" => {
                set = Some(match value.as_str() {
                    "smoke" => Set::Smoke,
                    "full" => Set::Full,
                    _ => return Err(String::from("--set is smoke or full")),
                });
            }
            "--report" => report = Some(PathBuf::from(value)),
            "--golden" => golden = Some(PathBuf::from(value)),
            _ => return Err(format!("unknown argument {flag}")),
        }
    }
    Ok(Args {
        set: set.ok_or_else(|| String::from("--set is required"))?,
        report,
        golden: golden.unwrap_or_else(|| PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/golden"))),
    })
}

fn main() -> ExitCode {
    let args = match parse_args(std::env::args().skip(1)) {
        Ok(args) => args,
        Err(problem) => {
            eprintln!("{problem}\n{USAGE}");
            return ExitCode::from(2);
        }
    };
    // The keyword fallback: no local model runs in CI yet. A real `TextGenerator` goes here.
    let report = match evaluate(&args.golden, args.set, None) {
        Ok(report) => report,
        Err(error) => {
            eprintln!("{error}");
            return ExitCode::from(2);
        }
    };
    print_report(&report);
    if let Some(path) = &args.report {
        let written = serde_json::to_string_pretty(&report)
            .map_err(|e| e.to_string())
            .and_then(|json| std::fs::write(path, json + "\n").map_err(|e| e.kind().to_string()));
        if let Err(problem) = written {
            eprintln!("the report cannot be written: {problem}");
            return ExitCode::from(2);
        }
    }
    if report.passed { ExitCode::SUCCESS } else { ExitCode::from(1) }
}

fn ratio(r: Ratio) -> String {
    format!("{}/{} {:.1}%", r.part, r.whole, r.percent)
}

fn row(name: &str, s: &Scores, failed: &[Target]) {
    let verdict = if failed.is_empty() {
        String::from("pass")
    } else {
        let names: Vec<&str> = failed.iter().map(|t| target_name(*t)).collect();
        format!("FAIL: {}", names.join(", "))
    };
    println!(
        "{name:<42} {:>16} {:>16} {:>14} {:>5} {:>16} {:>16}  {verdict}",
        ratio(s.correct_answers),
        ratio(s.mandatory_recall),
        ratio(s.decoys_not_found),
        s.confident_wrong_met,
        ratio(s.precision),
        ratio(s.correct_department),
    );
}

const fn target_name(target: Target) -> &'static str {
    match target {
        Target::CorrectAnswers => "correct answers below 90%",
        Target::MandatoryRecall => "mandatory recall below 95%",
        Target::DecoysNotFound => "a decoy was not answered not found",
        Target::ZeroConfidentWrongMet => "a confident wrong met",
    }
}

fn print_report(report: &Report) {
    println!("kotev-eval: {} set, {} tenders", report.set, report.tenders.len());
    println!(
        "{:<42} {:>16} {:>16} {:>14} {:>5} {:>16} {:>16}  verdict",
        "tender", "answers", "mand. recall", "decoys", "cwm", "precision", "department"
    );
    for tender in &report.tenders {
        let name = if tender.synthetic { format!("{} (synthetic)", tender.tender) } else { tender.tender.clone() };
        row(&name, &tender.scores, &tender.failed);
    }
    row("overall", &report.overall, &report.failed);
    for tender in &report.tenders {
        print_misses(tender);
    }
    println!("{}", if report.passed { "PASS" } else { "FAIL" });
}

fn print_misses(t: &TenderScore) {
    let ids = |mandatory: bool, reason: MissReason| -> Vec<&str> {
        t.missed
            .iter()
            .filter(|m| m.mandatory == mandatory && m.reason == reason)
            .map(|m| m.requirement.as_str())
            .collect()
    };
    let lists = [
        ("mandatory not extracted", ids(true, MissReason::NotExtracted)),
        ("mandatory extracted without its mandatory or pass/fail flag", ids(true, MissReason::ExtractedWithoutFlag)),
        ("optional not extracted", ids(false, MissReason::NotExtracted)),
    ];
    for (what, list) in lists.iter().filter(|(_, list)| !list.is_empty()) {
        println!("{}: {what}: {}", t.tender, list.join(", "));
    }
    for m in &t.misrouted {
        println!("{}: {} routed to {:?}, expected {:?}", t.tender, m.requirement, m.engine, m.expected);
    }
    for w in &t.wrong_flags {
        println!(
            "{}: {} mandatory {} pass/fail {}, expected mandatory {} pass/fail {}",
            t.tender, w.requirement, w.engine.mandatory, w.engine.pass_fail, w.expected.mandatory, w.expected.pass_fail
        );
    }
    for x in &t.extra {
        println!(
            "{}: extra extraction on {} page {} clause {}",
            t.tender,
            x.document,
            x.page,
            x.clause.as_deref().unwrap_or("-")
        );
    }
    for a in &t.wrong_answers {
        println!(
            "{}: {} expected {:?} from {}, engine said {:?} from {} (page {}, clause {}) at {:?} confidence{}",
            t.tender,
            a.question,
            a.expected,
            a.expected_requirement.as_deref().unwrap_or("nothing"),
            a.engine,
            a.engine_requirement.as_deref().unwrap_or("no reference requirement"),
            a.engine_page.map_or_else(|| String::from("-"), |p| p.to_string()),
            a.engine_clause.as_deref().unwrap_or("-"),
            a.confidence,
            if a.confident_wrong_met { ", a confident wrong met" } else { "" },
        );
    }
}
