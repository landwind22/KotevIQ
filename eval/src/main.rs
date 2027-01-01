//! `kotev-eval --set smoke|full [--report <file.json>] [--golden <dir>] [--llama-url <http://127.0.0.1:PORT>] [--embed-url <http://127.0.0.1:PORT>] [--no-embed-cache] [--llama-timeout-secs <N>] [--verify-model <file.gguf>] [--worker | --worker-bin <path>] [--worker-timeout-secs <N>]`
//!
//! Runs a golden set through the engine, prints a table per tender and overall, writes the JSON
//! report when asked, and exits 0 when every target is met, 1 when one is missed, and 2 when the
//! run itself cannot be made (bad arguments, a malformed golden file, a refused event).
#![allow(
    clippy::print_stdout,
    clippy::print_stderr,
    reason = "a command-line tool reports to its terminal; it prints identifiers and numbers, never tender text"
)]

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use kotev_ai::{API_KEY_ENV, ApiKey, LlamaClient, ModelRole, Tier, model_for, verify_model};
use kotev_app::ports::{DocumentParser, Embedder, GenerationRequest, ParsedDocument, PortResult, TextGenerator};
use kotev_domain::tender::ReadabilityReport;
use kotev_eval::golden::Set;
use kotev_eval::score::{MissReason, Ratio, Scores, Target, TenderScore};
use kotev_eval::{EvalConfig, Report, evaluate_with_config};
use kotev_worker_client::{WorkerClient, WorkerCommand};

const USAGE: &str = "usage: kotev-eval --set smoke|full [--report <file.json>] [--golden <dir>] [--llama-url <http://127.0.0.1:PORT>] [--embed-url <http://127.0.0.1:PORT>] [--no-embed-cache] [--llama-timeout-secs <N>] [--verify-model <file.gguf>] [--worker | --worker-bin <path>] [--worker-timeout-secs <N>]";
const DEFAULT_LLAMA_TIMEOUT_SECS: u64 = 60;
const DEFAULT_WORKER_TIMEOUT_SECS: u64 = 300;

struct Args {
    set: Set,
    report: Option<PathBuf>,
    golden: PathBuf,
    llama_url: Option<String>,
    embed_url: Option<String>,
    use_embed_cache: bool,
    llama_timeout_secs: u64,
    verify_model: Option<PathBuf>,
    use_worker: bool,
    worker_bin: Option<PathBuf>,
    worker_timeout_secs: u64,
}

fn parse_positive_u64(raw: &str, flag: &str) -> Result<u64, String> {
    let parsed: u64 = raw.parse().map_err(|_| format!("{flag} must be a positive integer"))?;
    if parsed == 0 {
        return Err(format!("{flag} must be at least 1"));
    }
    Ok(parsed)
}

fn parse_args(mut args: impl Iterator<Item = String>) -> Result<Args, String> {
    let (mut set, mut report, mut golden, mut llama_url, mut embed_url, mut verify_model, mut worker_bin) =
        (None, None, None, None, None, None, None);
    let mut use_embed_cache = true;
    let mut use_worker = false;
    let mut llama_timeout_secs = DEFAULT_LLAMA_TIMEOUT_SECS;
    let mut worker_timeout_secs = DEFAULT_WORKER_TIMEOUT_SECS;
    while let Some(flag) = args.next() {
        if flag == "--no-embed-cache" {
            use_embed_cache = false;
            continue;
        }
        if flag == "--worker" {
            use_worker = true;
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
            "--worker-bin" => worker_bin = Some(PathBuf::from(value)),
            "--llama-timeout-secs" => llama_timeout_secs = parse_positive_u64(&value, "--llama-timeout-secs")?,
            "--worker-timeout-secs" => worker_timeout_secs = parse_positive_u64(&value, "--worker-timeout-secs")?,
            _ => return Err(format!("unknown argument {flag}")),
        }
    }
    if use_worker && worker_bin.is_some() {
        return Err(String::from("use either --worker or --worker-bin, not both"));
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
        use_worker,
        worker_bin,
        worker_timeout_secs,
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

struct CountingParser<P> {
    inner: P,
    docs: AtomicU64,
    pages: AtomicU64,
    ocr_pages: AtomicU64,
    errors: AtomicU64,
    total_ms: AtomicU64,
}

impl<P> CountingParser<P> {
    const fn new(inner: P) -> Self {
        Self {
            inner,
            docs: AtomicU64::new(0),
            pages: AtomicU64::new(0),
            ocr_pages: AtomicU64::new(0),
            errors: AtomicU64::new(0),
            total_ms: AtomicU64::new(0),
        }
    }
}

impl<P: DocumentParser> DocumentParser for CountingParser<P> {
    fn preflight(&self, path: &Path) -> PortResult<ReadabilityReport> {
        let started = Instant::now();
        let outcome = self.inner.preflight(path);
        let elapsed_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
        self.total_ms.fetch_add(elapsed_ms, Ordering::Relaxed);
        if outcome.is_err() {
            self.errors.fetch_add(1, Ordering::Relaxed);
        }
        outcome
    }

    fn parse(&self, path: &Path) -> PortResult<ParsedDocument> {
        self.docs.fetch_add(1, Ordering::Relaxed);
        let started = Instant::now();
        let outcome = self.inner.parse(path);
        let elapsed_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
        self.total_ms.fetch_add(elapsed_ms, Ordering::Relaxed);
        match &outcome {
            Ok(doc) => {
                self.pages.fetch_add(u64::try_from(doc.pages.len()).unwrap_or(u64::MAX), Ordering::Relaxed);
                let ocr = doc.pages.iter().filter(|p| p.ocr_used).count();
                self.ocr_pages.fetch_add(u64::try_from(ocr).unwrap_or(u64::MAX), Ordering::Relaxed);
            }
            Err(_) => {
                self.errors.fetch_add(1, Ordering::Relaxed);
            }
        }
        outcome
    }
}

fn discover_worker_command(explicit: Option<&Path>) -> Result<WorkerCommand, String> {
    if let Some(bin) = explicit {
        if !bin.is_file() {
            return Err(String::from("--worker-bin must point to an existing worker executable"));
        }
        return Ok(WorkerCommand { program: bin.to_path_buf(), args: Vec::new() });
    }
    if let Some(env_bin) = std::env::var_os("KOTEV_WORKER") {
        let path = PathBuf::from(env_bin);
        if !path.is_file() {
            return Err(String::from("KOTEV_WORKER does not point to an existing executable"));
        }
        return Ok(WorkerCommand { program: path, args: Vec::new() });
    }
    let cwd_worker = PathBuf::from("worker");
    let manifest_worker = PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../worker"));
    let worker_dir = if cwd_worker.join("main.py").is_file() { cwd_worker } else { manifest_worker };
    let main_py = std::env::var_os("KOTEV_WORKER_MAIN").map_or_else(|| worker_dir.join("main.py"), PathBuf::from);
    if !main_py.is_file() {
        return Err(String::from("worker entrypoint main.py was not found; pass --worker-bin or set KOTEV_WORKER"));
    }
    let venv_python = if cfg!(windows) {
        worker_dir.join(".venv").join("Scripts").join("python.exe")
    } else {
        worker_dir.join(".venv").join("bin").join("python")
    };
    if !venv_python.is_file() {
        return Err(String::from(
            "worker virtual environment python was not found; sync worker/.venv or pass --worker-bin",
        ));
    }
    Ok(WorkerCommand { program: venv_python, args: vec![main_py.into_os_string()] })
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
    let parser = if args.use_worker || args.worker_bin.is_some() {
        match discover_worker_command(args.worker_bin.as_deref()) {
            Ok(command) => {
                let timeout = Duration::from_secs(args.worker_timeout_secs);
                Some(CountingParser::new(WorkerClient::new(command, timeout).with_document_timeout(timeout)))
            }
            Err(problem) => {
                eprintln!("{problem}");
                return ExitCode::from(2);
            }
        }
    } else {
        None
    };
    let generator: Option<&dyn TextGenerator> = model.as_ref().map(|m| m as &dyn TextGenerator);
    let emb: Option<&dyn Embedder> = embedder.as_ref().map(|e| e as &dyn Embedder);
    let doc_parser: Option<&dyn DocumentParser> = parser.as_ref().map(|p| p as &dyn DocumentParser);
    let started = Instant::now();
    let report = match evaluate_with_config(
        &args.golden,
        args.set,
        EvalConfig { model: generator, embedder: emb, parser: doc_parser, use_embed_cache: args.use_embed_cache },
    ) {
        Ok(report) => report,
        Err(error) => {
            eprintln!("{error}");
            return ExitCode::from(2);
        }
    };
    let elapsed_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
    print_report(&report);
    print_sidecar_stats(parser.as_ref(), model.as_ref(), embedder.as_ref(), args.use_embed_cache, elapsed_ms);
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

fn print_sidecar_stats(
    parser: Option<&CountingParser<WorkerClient>>,
    model: Option<&CountingGenerator<LlamaClient>>,
    embedder: Option<&CountingEmbedder<LlamaClient>>,
    use_embed_cache: bool,
    elapsed_ms: u64,
) {
    if let Some(stats) = parser {
        let pages = stats.pages.load(Ordering::Relaxed);
        let total_ms = stats.total_ms.load(Ordering::Relaxed);
        let ms_per_page = total_ms.checked_div(pages).map_or_else(|| String::from("-"), |v| v.to_string());
        println!(
            "kotev-eval: worker docs={} pages={} ocr_pages={} errors={} total_ms={total_ms} ms_per_page={ms_per_page}",
            stats.docs.load(Ordering::Relaxed),
            pages,
            stats.ocr_pages.load(Ordering::Relaxed),
            stats.errors.load(Ordering::Relaxed),
        );
    }
    if let Some(stats) = model {
        println!(
            "kotev-eval: model calls={} ok={} errors={} total_ms={}",
            stats.calls.load(Ordering::Relaxed),
            stats.ok.load(Ordering::Relaxed),
            stats.errors.load(Ordering::Relaxed),
            stats.total_ms.load(Ordering::Relaxed),
        );
    }
    if let Some(stats) = embedder {
        println!(
            "kotev-eval: embedder cache={} calls={} texts={} ok={} errors={} total_ms={} run_ms={elapsed_ms}",
            if use_embed_cache { "on" } else { "off" },
            stats.calls.load(Ordering::Relaxed),
            stats.texts.load(Ordering::Relaxed),
            stats.ok.load(Ordering::Relaxed),
            stats.errors.load(Ordering::Relaxed),
            stats.total_ms.load(Ordering::Relaxed),
        );
    }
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
    if let Some(ocr) = &report.overall_ocr {
        let mean_conf = ocr.mean_ocr_confidence.map_or_else(|| String::from("-"), |c| format!("{c:.1}"));
        let min_conf = ocr.min_ocr_confidence.map_or_else(|| String::from("-"), |c| c.to_string());
        println!(
            "ocr: pages={}/{} unreadable={} conf_mean={mean_conf} conf_min={min_conf} critical_fields={} lookalike_caught={} table_rows={}",
            ocr.pages_ocr,
            ocr.pages_total,
            ocr.pages_unreadable,
            ratio(ocr.critical_fields),
            ratio(ocr.lookalike_corrupted_caught),
            ratio(ocr.table_rows),
        );
    }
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
    if let Some(ocr) = &t.ocr
        && !ocr.missed_table_checks.is_empty()
    {
        println!("{}: missed table checks: {}", t.tender, ocr.missed_table_checks.join(", "));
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
