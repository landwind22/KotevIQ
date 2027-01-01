//! `kotev-eval --set smoke|full [--report <file.json>] [--golden <dir>] [--llama-url <http://127.0.0.1:PORT>] [--embed-url <http://127.0.0.1:PORT>] [--no-embed-cache] [--llama-timeout-secs <N>] [--verify-model <file.gguf>]`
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
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use kotev_ai::{API_KEY_ENV, ApiKey, LlamaClient, ModelRole, Tier, model_for, verify_model};
use kotev_app::ports::{Embedder, GenerationRequest, PortResult, TextGenerator};
use kotev_eval::golden::Set;
use kotev_eval::score::{MissReason, Ratio, Scores, Target, TenderScore};
use kotev_eval::{Report, evaluate_with_options};

const USAGE: &str = "usage: kotev-eval --set smoke|full [--report <file.json>] [--golden <dir>] [--llama-url <http://127.0.0.1:PORT>] [--embed-url <http://127.0.0.1:PORT>] [--no-embed-cache] [--llama-timeout-secs <N>] [--verify-model <file.gguf>]";
const DEFAULT_LLAMA_TIMEOUT_SECS: u64 = 60;

struct Args {
    set: Set,
    report: Option<PathBuf>,
    golden: PathBuf,
    llama_url: Option<String>,
    embed_url: Option<String>,
    use_embed_cache: bool,
    llama_timeout_secs: u64,
    verify_model: Option<PathBuf>,
}

fn parse_args(mut args: impl Iterator<Item = String>) -> Result<Args, String> {
    let (mut set, mut report, mut golden, mut llama_url, mut embed_url, mut verify_model) =
        (None, None, None, None, None, None);
    let mut use_embed_cache = true;
    let mut llama_timeout_secs = DEFAULT_LLAMA_TIMEOUT_SECS;
    while let Some(flag) = args.next() {
        if flag == "--no-embed-cache" {
            use_embed_cache = false;
            continue;
        }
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
            "--llama-url" => llama_url = Some(value),
            "--embed-url" => embed_url = Some(value),
            "--verify-model" => verify_model = Some(PathBuf::from(value)),
            "--llama-timeout-secs" => {
                let parsed: u64 =
                    value.parse().map_err(|_| String::from("--llama-timeout-secs must be a positive integer"))?;
                if parsed == 0 {
                    return Err(String::from("--llama-timeout-secs must be at least 1"));
                }
                llama_timeout_secs = parsed;
            }
            _ => return Err(format!("unknown argument {flag}")),
        }
    }
    Ok(Args {
        set: set.ok_or_else(|| String::from("--set is required"))?,
        report,
        golden: golden.unwrap_or_else(|| PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/golden"))),
        llama_url,
        embed_url,
        use_embed_cache,
        llama_timeout_secs,
        verify_model,
    })
}

/// Counts model calls, successes, errors and total elapsed time so a benchmark always knows
/// whether the local model actually answered or fell back to keywords.
struct CountingGenerator<G> {
    inner: G,
    calls: AtomicU64,
    ok: AtomicU64,
    errors: AtomicU64,
    total_ms: AtomicU64,
}

impl<G> CountingGenerator<G> {
    const fn new(inner: G) -> Self {
        Self {
            inner,
            calls: AtomicU64::new(0),
            ok: AtomicU64::new(0),
            errors: AtomicU64::new(0),
            total_ms: AtomicU64::new(0),
        }
    }
}

impl<G: TextGenerator> TextGenerator for CountingGenerator<G> {
    fn generate_json(&self, request: &GenerationRequest) -> PortResult<String> {
        self.calls.fetch_add(1, Ordering::Relaxed);
        let started = Instant::now();
        let outcome = self.inner.generate_json(request);
        let elapsed_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
        self.total_ms.fetch_add(elapsed_ms, Ordering::Relaxed);
        if outcome.is_ok() {
            self.ok.fetch_add(1, Ordering::Relaxed);
        } else {
            self.errors.fetch_add(1, Ordering::Relaxed);
        }
        outcome
    }
}

struct CountingEmbedder<E> {
    inner: E,
    calls: AtomicU64,
    ok: AtomicU64,
    errors: AtomicU64,
    texts: AtomicU64,
    total_ms: AtomicU64,
}

impl<E> CountingEmbedder<E> {
    const fn new(inner: E) -> Self {
        Self {
            inner,
            calls: AtomicU64::new(0),
            ok: AtomicU64::new(0),
            errors: AtomicU64::new(0),
            texts: AtomicU64::new(0),
            total_ms: AtomicU64::new(0),
        }
    }
}

impl<E: Embedder> Embedder for CountingEmbedder<E> {
    fn embed(&self, texts: &[&str]) -> PortResult<Vec<Vec<f32>>> {
        self.calls.fetch_add(1, Ordering::Relaxed);
        self.texts.fetch_add(u64::try_from(texts.len()).unwrap_or(u64::MAX), Ordering::Relaxed);
        let started = Instant::now();
        let outcome = self.inner.embed(texts);
        let elapsed_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
        self.total_ms.fetch_add(elapsed_ms, Ordering::Relaxed);
        if outcome.is_ok() {
            self.ok.fetch_add(1, Ordering::Relaxed);
        } else {
            self.errors.fetch_add(1, Ordering::Relaxed);
        }
        outcome
    }
}

fn build_client(url: &str, flag: &str, timeout_secs: u64) -> Result<LlamaClient, String> {
    let raw_key = std::env::var(API_KEY_ENV).map_err(|_| format!("{API_KEY_ENV} must be set when using {flag}"))?;
    let key = ApiKey::new(raw_key).map_err(|error| error.to_string())?;
    LlamaClient::new(url, key, Duration::from_secs(timeout_secs)).map_err(|error| error.to_string())
}

fn main() -> ExitCode {
    let args = match parse_args(std::env::args().skip(1)) {
        Ok(args) => args,
        Err(problem) => {
            eprintln!("{problem}\n{USAGE}");
            return ExitCode::from(2);
        }
    };
    let model = match args.llama_url.as_deref() {
        Some(url) => match build_client(url, "--llama-url", args.llama_timeout_secs) {
            Ok(client) => Some(CountingGenerator::new(client)),
            Err(problem) => {
                eprintln!("{problem}");
                return ExitCode::from(2);
            }
        },
        None => None,
    };
    let embedder = match args.embed_url.as_deref() {
        Some(url) => match build_client(url, "--embed-url", args.llama_timeout_secs) {
            Ok(client) => Some(CountingEmbedder::new(client)),
            Err(problem) => {
                eprintln!("{problem}");
                return ExitCode::from(2);
            }
        },
        None => None,
    };
    if let Some(path) = &args.verify_model {
        let Some(entry) = model_for(ModelRole::Generation(Tier::Ram16Gb)) else {
            eprintln!("no 16 GB generation model entry in manifest");
            return ExitCode::from(2);
        };
        if let Err(error) = verify_model(entry, path) {
            eprintln!("model verification failed: {error}");
            return ExitCode::from(2);
        }
    }
    let generator: Option<&dyn TextGenerator> = model.as_ref().map(|m| m as &dyn TextGenerator);
    let emb: Option<&dyn Embedder> = embedder.as_ref().map(|e| e as &dyn Embedder);
    let started = Instant::now();
    let report = match evaluate_with_options(&args.golden, args.set, generator, emb, args.use_embed_cache) {
        Ok(report) => report,
        Err(error) => {
            eprintln!("{error}");
            return ExitCode::from(2);
        }
    };
    let elapsed_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
    print_report(&report);
    if let Some(stats) = &model {
        println!(
            "kotev-eval: model calls={} ok={} errors={} total_ms={}",
            stats.calls.load(Ordering::Relaxed),
            stats.ok.load(Ordering::Relaxed),
            stats.errors.load(Ordering::Relaxed),
            stats.total_ms.load(Ordering::Relaxed),
        );
    }
    if let Some(stats) = &embedder {
        println!(
            "kotev-eval: embedder cache={} calls={} texts={} ok={} errors={} total_ms={} run_ms={elapsed_ms}",
            if args.use_embed_cache { "on" } else { "off" },
            stats.calls.load(Ordering::Relaxed),
            stats.texts.load(Ordering::Relaxed),
            stats.ok.load(Ordering::Relaxed),
            stats.errors.load(Ordering::Relaxed),
            stats.total_ms.load(Ordering::Relaxed),
        );
    }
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
    let st = &report.overall_statistics;
    println!(
        "statistics: answers_95ci=[{:.1}%, {:.1}%] mand_recall_95ci=[{:.1}%, {:.1}%] macro_f1={:.1}% brier={:.4} ece={:.4}",
        st.correct_answers_ci95.lower_pct,
        st.correct_answers_ci95.upper_pct,
        st.mandatory_recall_ci95.lower_pct,
        st.mandatory_recall_ci95.upper_pct,
        st.macro_f1_pct,
        st.calibration.brier_score,
        st.calibration.ece,
    );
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
