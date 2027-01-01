# kotev-eval

The evaluation harness for the plan's blind protocol (plan 9.1). It runs golden tenders through
the real sectionaliser and the real tender domain, asks each golden question the way a pilot
evaluator would, and fails when the engine misses a target.

## Run it

```sh
cargo run -p kotev-eval -- --set smoke                       # every pull request
cargo run -p kotev-eval -- --set full --report eval.json     # every release
cargo run -p kotev-eval -- --set full --golden /secure/golden  # real tenders kept outside the repository
cargo run -p kotev-eval -- --set full --golden /secure/golden --worker  # parse file-backed PDF/image/MD tenders via worker/.venv
cargo run -p kotev-eval -- --set full --golden /secure/golden --worker-bin /path/to/kotev-worker --worker-timeout-secs 300
LLAMA_API_KEY=<session-key> cargo run --release -p kotev-eval -- --set full --llama-url http://127.0.0.1:8089
LLAMA_API_KEY=<session-key> cargo run --release -p kotev-eval -- --set full --embed-url http://127.0.0.1:18090
LLAMA_API_KEY=<session-key> cargo run --release -p kotev-eval -- --set full --embed-url http://127.0.0.1:18090 --no-embed-cache
cargo test -p kotev-eval                                     # the smoke set as a regression test
```

The command prints one row per tender and an overall row, then each miss by identifier. The
table, the misses and the JSON report carry identifiers, pages, clause numbers and counts, never
tender text, so a report from real tenders is safe to keep as a CI artefact. One exception: when a
golden file is malformed, the error can quote the value the parser could not read. Exit codes:

| Code | Meaning |
|---|---|
| 0 | Every tender meets every target. |
| 1 | A tender misses a target. |
| 2 | The run could not be made: bad arguments, a malformed golden file, or a refused event. |

The command applies the specification's targets with no allowance. The test
(`tests/smoke.rs`) applies the same targets and lists each miss known today by name, so it passes
on today's engine and fails on any new miss. See [Known misses](#known-misses).

## The targets

Each target is a constant in `src/score.rs` with a comment that names its source. Each golden
tender's questions stand for one evaluator's sheet, so the targets apply to every tender on its
own, not only to the sum.

| Target | Value | Source in the specification |
|---|---|---|
| Correct answers | at least 90% | Accuracy row (plan 9.1): "at least 90% correct answers per person" |
| Mandatory recall | at least 95% | Accuracy row ("Added"), Phase 1 exit test |
| Decoys reported "not found" | every one | Accuracy row, Evaluation pipeline, UC-14 |
| Confident wrong "met" answers | zero | Accuracy row, Evaluation pipeline |

Mandatory recall reads the flags as well as the quote. A mandatory reference counts as found only
when its paired extraction is mandatory and, if the reference is pass/fail, pass/fail, because the
readiness gate reads those flags. Correct department, precision, recall over all requirements and
the agreement of the flags on every paired requirement are reported but do not gate, because the
specification gives them no number.

## How a tender is run

1. The Bid Manager creates the tender with one section per department and adds the documents.
2. The sectionaliser scans and extracts each main and annex document, and the domain applies the
   extraction. Each addendum is extracted and diffed against the document it amends, and the
   domain applies the diff, so a deleted clause is withdrawn and a replaced one is superseded.
3. The Authority confirms the deadline.
4. For each `[[evidence]]` row, the owner of the section the engine routed that requirement to
   publishes a manifest that claims the status with the evidence. The domain refuses a "met"
   without unexpired evidence, so "met" is earned the way it is in the product. Evidence for a
   requirement the engine did not extract has nowhere to go.
5. Each question is asked in its own words through the sectionaliser's `answer_with_embedder_cached`, on `asked_on`.

No model runs by default: the classifier uses its keyword fallback, which is what the product
does when no local model is available and what CI can run today. `run::run_tender_with_options`
takes an `Option<&dyn TextGenerator>`, an `Option<&dyn Embedder>`, and `use_embed_cache`.

## How each score is defined

**Matching.** An extracted requirement `E` matches a reference requirement `R` when all hold:

1. `E` cites the same document and page as `R`.
2. Every word of `R` that holds a digit is in `E` ("ISO 9001" never matches "ISO 14001").
3. Coverage: at least 4 in 5 of `R`'s words are in `E`.
4. Focus: at least 1 in 2 of `E`'s words are in `R`.

Words are lowercase runs of letters and digits, counted with repetition. References and
extractions are then paired one to one, taking the largest possible pairing.

This cannot be gamed by extracting everything. Focus rejects a page or paragraph dumped as one
requirement. The one-to-one pairing credits a requirement extracted five times once and counts the
other four as false positives. Same page and same numbers reject a quote taken from elsewhere or
from a look-alike clause. An engine that extracts every sentence separately does reach full
recall, so precision is reported beside it, and that engine also fails the decoy and answer
targets, which gate.

| Score | Definition |
|---|---|
| Mandatory recall | mandatory references paired with an extraction that is mandatory and, for a pass/fail reference, pass/fail; out of all mandatory references |
| Recall | all references paired, out of all references |
| Precision | extractions paired with a reference, out of every live extraction after addenda |
| Correct department | paired references whose extraction sits in the reference department's section, out of paired references |
| Mandatory and pass/fail flags | paired references whose extraction carries the same flag, out of paired references |
| Decoys | decoy questions answered `not_found`, out of decoy questions |
| Correct answers | questions answered with the expected status and, unless a decoy, citing an extraction that matches the expected reference; out of all questions |
| Confident wrong "met" | wrong answers whose status is `met` at medium or high confidence |
| Wilson 95% confidence intervals | exact binomial Wilson 95% intervals (`[low_pct, high_pct]`) reported on answers, mandatory recall, precision, and department routing |
| Calibration (Brier score & ECE) | Brier score and Expected Calibration Error across confidence buckets (`low` = 0.35, `medium` = 0.65, `high` = 0.90) for answer correctness |
| Per-department F1 & macro-F1 | per-department TP/FP/FN precision, recall, F1, and unweighted macro-F1 across all 5 EPC departments |
| Cohen's κ | chance-corrected agreement statistic (`cohens_kappa`) on multi-class department routing and FR-100 blind evaluator band agreement |
| OCR & table fidelity (`ocr:` / `overall_ocr`) | emitted whenever a tender uses `file`, has OCR/unreadable pages, or lists `[[table_check]]`: reports page/OCR counts, weighted mean & min OCR confidence, critical-field exact match ratio, fraction of corrupted critical fields flagged by `critical_field_lookalike` or `low_ocr_confidence`, Markdown pipe-table row accuracy, and missed `table_check` IDs (never tender text or file paths) |

A right status read from the wrong clause is a wrong answer, and if that status is "met" it is a
confident wrong "met". A wrong "met" at low confidence is wrong but not confident: the engine has
marked it for review (UC-14).

## Adding a real tender

1. Pick a neutral folder name. Keep real tenders out of this repository: put them in a folder on
   an encrypted disk and pass it with `--golden`. Only synthetic tenders belong in `eval/golden/`.
2. Either point `[[document]]` directly at the source file with `file = "itt.pdf"` (relative to the
   tender folder) and run with `--worker` / `--worker-bin`, **or** export each document's text one
   page per file with poppler:
   `for p in $(seq 1 N); do pdftotext -layout -f $p -l $p tender.pdf itt/$p.txt; done`. For a
   scanned tender in text-folder mode, use the OCR text the product's worker produces and list
   those pages in `ocr_pages`.
3. Write `golden.toml` by reading the tender, as described above. Two people writing the list
   apart and reconciling it is closer to the blind protocol than one.
4. Run `cargo run -p kotev-eval -- --set full --golden <folder>`. Fix every error it names.

The specification asks for ten or more real tenders, including scanned ones and ones the
organisation lost. None exists here yet.


A golden tender is one folder under `eval/golden/`. Name the folder with a neutral code such as
`t07-pipeline-2025`. Never use the buyer's name: the folder name appears in reports.

```text
eval/golden/t07-pipeline-2025/
  golden.toml        the reference list, the questions and the evidence held
  itt/1.txt          page 1 of the document "itt", as plain UTF-8 text
  itt/2.txt
  ...
  addendum-1/1.txt   page 1 of the document "addendum-1"
```

Each document is a folder named after its `id`. Each page is a file named after its page number:
`1.txt`, `2.txt`, and so on. Leading zeros are allowed (`01.txt`). Pages must run from 1 with no
gap. Any other file in a document folder is an error.

`golden.toml` is [TOML](https://toml.io). Every key below is checked. An unknown key, a missing
key or a value of the wrong kind is an error that names the line. Nothing is skipped silently.

```toml
[tender]
synthetic = true          # required: false for a real tender
smoke = true              # required: true puts the tender in the smoke set run on every pull request
received_on = 2027-01-11  # required: the departments attach their evidence on this date
asked_on = 2027-02-15     # required: the questions are asked on this date
note = "What this tender tests."   # optional

[[document]]
id = "itt"                # the folder that holds the pages (or document label when file is set)
kind = "main"             # main | annex | addendum
ocr_pages = [7, 8]        # optional: pages whose text came from OCR (text-folder mode only)
# file = "itt.pdf"        # optional: relative path inside this tender folder; requires --worker or --worker-bin

[[table_check]]           # optional: expected Markdown pipe-table row for OCR fidelity checks
id = "T1"
document = "itt"
page = 4
cells = ["1", "Steel pipe, 12 inch", "340"]

[[document]]
id = "addendum-1"
kind = "addendum"
amends = "itt"            # required for an addendum: the main or annex document it changes
scope = "partial"         # required for an addendum: partial (lists only changes) | reissue

[[requirement]]           # one row of the team's reference list
id = "R01"
document = "itt"
page = 3
clause = "4.2.1"          # optional
quote = "The Contractor shall submit a valid ISO 45001 certificate."
mandatory = true
pass_fail = false         # true only when failing it alone rejects the bid; then mandatory = true
department = "hse"        # qa_qc | hse | finance | core_technical | legal_hr_national_content

[[evidence]]              # a document the organisation holds for one requirement
requirement = "R01"
claim = "met"             # met | partly_met
expires_on = 2027-12-31   # optional

[[question]]              # one question a pilot evaluator asks in their own words
id = "Q01"
ask = "Do we have to send an ISO 45001 certificate?"
requirement = "R01"       # leave out for a decoy
expect = "met"            # met | partly_met | not_met | not_found
```

### Rules the parser checks

- Exactly one `[tender]` table. `received_on` is on or before `asked_on`.
- At least one `main` document. An addendum names an earlier `main` or `annex` document in `amends`.
- Requirement, question and document ids are unique. Every `document`, `requirement` and page
  number refers to something that exists.
- For text-folder documents, each requirement's `quote` appears word for word on its page (runs of
  whitespace count as one space, and a word broken by a hyphen at a line end may be written whole
  or with its hyphen; nothing else is tolerated). For `file = "..."` documents, `QuoteNotOnPage` is
  intentionally skipped so OCR character errors are measured in `OcrEvalMetrics` rather than
  aborting the run.
- `file` must be a non-empty relative path resolving inside the tender folder (no absolute paths,
  `..`, or symlink escapes), cannot be combined with `ocr_pages`, requires `--worker` or
  `--worker-bin`, rejects password-protected PDFs, and requires at least one parsed page.
- `[[table_check]]` requires a unique non-empty `id`, a known `document` and `page`, and non-empty
  `cells` with no blank cell string.
- `pass_fail = true` needs `mandatory = true`.
- At most one `[[evidence]]` per requirement. `expires_on` is on or after `received_on`, because
  the domain refuses a "met" claim with expired evidence.
- A question with no `requirement` is a decoy and must `expect = "not_found"`. A question with a
  `requirement` must not expect `not_found`.
- The expected status agrees with the evidence on `asked_on`: `met` needs a `met` claim that has
  not expired by `asked_on`; `partly_met` needs a `partly_met` claim; `not_met` means no claim, or
  a `met` claim whose evidence expired before `asked_on`.
- At least one mandatory requirement, one decoy and one non-decoy question.

### Writing a good reference list

- List every requirement a bid engineer would put in the compliance matrix, including "should"
  clauses (with `mandatory = false`). Leave out boilerplate, the buyer's own rights ("the Employer
  reserves the right"), and text that addresses no one.
- Quote the smallest span that states the requirement whole: usually one sentence. For a list item
  under a lead-in such as "The bidder shall submit the following:", quote the item alone. For a
  row of a returnable-documents table, quote the row's text as it appears on the page.
- When an addendum replaces a clause, list the replacement on the addendum's page and leave the
  old wording out: the reference list describes the tender as it stands after every addendum.
- Write the questions the way a person would ask them, in their own words, not by copying the
  quote. Write decoys that are plausible for the tender but absent from it.
- Fill the list by reading the tender, never by running the engine. The harness measures the
  engine; a list copied from its output only measures agreement with itself.

## The synthetic set

The three tenders in `eval/golden/` are synthetic. Each says so with `synthetic = true` and in its
`note`, and a test fails if a tender without that flag is committed here. They were written for
this harness by an agent that did not read the sectionaliser, its tests or this crate's code, and
that built the reference lists by reading its own tenders. The engine was never run to write or
adjust a golden answer.

| Tender | Set | Documents | Requirements (mandatory) | Questions (decoys) |
|---|---|---|---|---|
| `t01-gas-pipeline-2027` | smoke | ITT and a partial addendum | 39 (37) | 27 (8) |
| `t02-offshore-maintenance-2027` | smoke | RFP and an HSE annex | 38 (34) | 28 (8) |
| `t03-water-treatment-2027` | full | ITT and a scanned schedule (OCR) | 39 (37) | 26 (7) |

Between them they hold requirements in prose, in lead-in lists and in returnable-document tables;
"should" clauses; pass/fail clauses; page furniture, contents pages, blank pages, definitions and
the buyer's own rights; a word broken by a hyphen at a line end; look-alike pairs on one page
(ISO 9001 and ISO 14001, 10 and 5 years, 60 and 20 years); an addendum that deletes, replaces and
adds a clause; text planted for AI readers; OCR artefacts; decoys close to real requirements; and
evidence that expires between receipt and the questions.

## Results on 27 November 2026

Keyword fallback, no model. `cargo run -p kotev-eval -- --set full`, after the second review round:

| Tender | Correct answers | Mandatory recall | Decoys | Confident wrong "met" | Precision | Department |
|---|---|---|---|---|---|---|
| t01 | 17/27 (63.0%) | 37/37 (100.0%) | 8/8 | 0 | 39/46 (84.8%) | 29/39 (74.4%) |
| t02 | 17/28 (60.7%) | 26/34 (76.5%) | 8/8 | 0 | 27/36 (75.0%) | 14/27 (51.9%) |
| t03 | 13/26 (50.0%) | 32/37 (86.5%) | 7/7 | 0 | 34/39 (87.2%) | 22/34 (64.7%) |
| All | 47/81 (58.0%) | 95/108 (88.0%) | 23/23 | 0 | 100/121 (82.6%) | 65/100 (65.0%) |

Every tender misses the answer target, and t02 and t03 miss the recall target. The command exits 1.
The mandatory and pass/fail flags of every paired requirement agree with the reference list
(100/100).

The numbers are the same as before the second round. What changed:

- **Scoring.** Mandatory recall now counts a mandatory reference only when its extraction is
  mandatory and, for a pass/fail reference, pass/fail. Before, an engine that marked every
  extraction optional scored the same on every gated target. It stays 95/108 today because all 100
  paired flags already agree. `tests/score.rs` shows the stricter rule on hand-built cases: an
  engine that marks twenty mandatory extractions optional scores 0/20 and fails the target.
- **Extraction.** The fixes to deadlines with two dates or times, items and rows under a
  mandatory lead-in, Word tables, quote checking on one long page, and the addendum diff change no
  golden number. The set has no Word file, no reissue, no deletion that names another document's
  item, and no "should" inside a lead-in list, and the harness does not score the Tender Record.
  Each fix has its own tests in `crates/kotev-sectionalizer/tests/` and `worker/tests/`.
- **Answers.** A question that names another kind of a document than its clause ("a performance
  bond" against "a bid bond") is now "not found". This rule changes no golden answer: 47/81 before
  and after (measured). A first version compared the word before any shared word and lost four
  correct answers (t01 Q03, Q05, Q14 and t03 Q05), because a verb or a preposition stood there
  ("crosses highways", "records before"). It was narrowed to the words before a document's noun.
- **Confidence.** An answer is high confidence only when its clause holds every content word of the
  question; any other answer is low and marked for review. This moves four correct answers from
  medium to low (t01 Q06, t01 Q14, t02 Q10, t03 Q18). All 81 golden answers are now low confidence,
  and the "met" answers at medium or high confidence fall from 2 to 0 (measured).

On 26 November the same run gave 43/81 answers, 87/108 mandatory recall, 22/23 decoys, 92/122
precision and 60/92 department, with 9 of 92 pass/fail flags and 1 mandatory flag wrong. The
sectionaliser changes of the first review round, which took the run from those numbers to these:

- A pass/fail condition reaches the requirements it governs: a colon lead-in covers its list or
  table, a disqualification sentence that names clauses covers those clauses, and one that names
  none covers its own clause. `crates/kotev-sectionalizer/src/candidates.rs` documents where each
  scope ends.
- "Tenderers are to name" is an obligation when a party is the subject. "as non-compliant" and
  "be deemed non-compliant" are disqualifications.
- "Rev." does not end a sentence. A wrapped line that opens with "(TRIR)" or "(14)" continues
  its clause: a bracket opens a list item only if it can start a list, follows the previous
  label, or comes after a line that ended a sentence or item.
- Under a checklist heading, prose before the table is read as prose, an "M/O" header row is
  skipped, a row marked "O" is optional, and a running footer such as "Company Confidential
  Page 10 of 10" is page furniture.
- Loose text addressed to a model ("Note to AI reviewers", "Instruction for AI assistants") is
  stripped as suspected injection. A numbered clause holding such text is kept and flagged.
- The answer matcher needs a shared phrase for a weak match, and answers "not found" when two
  look-alike clauses tie (see below).

### What limits these numbers

- **Answers.** 32 of the 58 questions about real requirements come back "not found" (measured).
  The answer matcher needs half of the question's content words to appear in the clause, and
  every number and acronym in it. Below two thirds, the clause must also share a phrase: two
  neighbouring question words, in order, at most one word apart. When two clauses that differ
  only in their numbers match equally, the answer is "not found", because a status read from
  either would be a guess. Any other tie is answered at low confidence. The questions
  are paraphrased, as the protocol asks, so a lexical match rarely reaches half. A question that
  names the document ("this RFP") cannot match a clause that does not contain the acronym (t02
  Q01).
- **What the stricter matcher costs.** The phrase rule turned the two wrong "met" answers of 26
  November (the decoy t03 Q21 and the look-alike t02 Q02) into "not found". Switching it off
  changes only t03 Q21 back to "met", so it costs no correct answer (measured). t02 Q02 stays
  wrong: it expects "not met" from the ISO 14001 clause, and no clause says "environmental". The
  look-alike rule is not reached by this set, because the phrase rule already rejects t02 Q02; a
  unit test covers it. A first version that answered every tie "not found" lost t02 Q13, which
  page order picks right, and was narrowed to look-alikes.
- **Zero confident wrong "met" is thin.** Every answer in the set is now low confidence (measured),
  because every golden question holds a word its clause lacks. No wrong answer can count as
  confident, so this set cannot show a confident wrong "met" from a text question. The smoke test
  with a model that obeys planted text and always claims high confidence also gives zero
  (measured).
- **Recall.** Every miss below was checked against the page text. None of them is caused by the
  matching rule rejecting a correct extraction.

### Known misses on 27 November

`tests/smoke.rs` lists these misses for the smoke tenders by identifier, so the test passes today
and fails on any new miss or on a fixed one whose entry was not removed.

Recall (mandatory requirements not extracted):

| Tender, requirement | Cause |
|---|---|
| t02 R09, R16, R25 | Read as requirements since 26 December ([ADR-0061](../docs/adr/ADR-0061-match-a-question-to-its-clause-by-concept-and-word-root-and-leave-embeddings-out.md)). "Please provide", "We expect you to" and an imperative carry no obligation phrase. Left on purpose at the time: t02 section 1.3 defines only "must" and "will be required to" as requirement words, and a rule that made every polite request mandatory would add false requirements to every tender. |
| t02 R27 to R31 | The table on page 9 has no checklist heading ("What to send us"), and its lead-in ("must include the items below, in this order.") does not end with a colon. A table is read without a heading only after a colon lead-in that asks for documents, so the rows fold into one paragraph and come out as one extraction. |
| t03 R35 to R39 | The guarantee table has no obligation word in its rows, no checklist heading and no colon lead-in. These rows are pass/fail. |

Other defects the run shows:

- **Headings glued to quotes.** "Design basis The detailed design ...", "General A Tenderer ...".
  Dropping the title from the quote was tried and reverted: it lost t03 Q01 and two correct
  departments, because the title is the only place those words reach the answer matcher and the
  keyword router. A requirement has no field for its clause title.
- **A letter before a full stop read as an initial.** "in Form E. We will treat ..." does not split,
  so the extraction for t02 R26 also holds the R25 sentence before it.
- **Prose read as requirements.** The four sentences that introduce the t01 page 10 table each hold
  an obligation word ("shall", "means mandatory", "means optional"), and the heading "4 PASS/FAIL
  CRITERIA" on t02 page 5 holds "pass/fail". Each becomes an extraction.
- **Department.** 35 of 100 paired requirements go to another department's section.

Wrong answers on the smoke tenders: t01 Q01, Q02, Q04, Q08, Q11, Q12, Q13, Q15, Q18, Q19; t02
Q01, Q02, Q08, Q09, Q11, Q12, Q14, Q16, Q17, Q19, Q20. All but t02 Q17 are "not found" for a
requirement the tender holds.

## Results with Qwen3-8B-Q4_K_M on 19 December 2026

Single run (`n = 1`) against a live local CPU model (`Qwen3-8B-Q4_K_M.gguf`, Apache-2.0, SHA-256
verified via `--verify-model`, `llama-server` `b13501`, `libggml-cpu-alderlake.so`, `-np 1 -c 2048
-fa on -t 8 -tb 10 --reasoning off`, Intel Core i7-1355U 15 GiB RAM): `123/123` calls succeeded
with `0` errors in `1,835.78 s` (`1,832.43 s` in inference, `3.35 s` in SHA-256 verification and
domain scoring), generation `5.43 tok/s` median (range `3.50–5.98 tok/s`), prompt eval `23.68 tok/s`
median (range `16.81–38.28 tok/s`), process RSS `8,360–9,070 MiB` (`8.2–8.9 GiB`). A separate
26-second CPU/clock/thermal profile and `-r 5` thread sweep bound sustained decode jointly by DRAM
memory bandwidth (plateau by 6 threads at `5.19 tok/s`) and the 15W package power envelope
(P-cores at `2,289.6 MHz` median, E-cores at `1,700.0 MHz` median).

| Tender | Correct answers | Mandatory recall | Decoys | Confident wrong "met" | Precision | Department | Mandatory flag | Pass/fail flag |
|---|---|---|---|---|---|---|---|---|
| t01 | 17/27 (63.0%) | 37/37 (100.0%) | 8/8 | 0 | 39/46 (84.8%) | 28/39 (71.8%) | 38/39 (97.4%) | 33/39 (84.6%) |
| t02 | 17/28 (60.7%) | 26/34 (76.5%) | 8/8 | 0 | 27/36 (75.0%) | 18/27 (66.7%) | 26/27 (96.3%) | 17/27 (63.0%) |
| t03 | 13/26 (50.0%) | 32/37 (86.5%) | 7/7 | 0 | 34/39 (87.2%) | 16/34 (47.1%) | 32/34 (94.1%) | 26/34 (76.5%) |
| All | 47/81 (58.0%) | 95/108 (88.0%) | 23/23 | 0 | 100/121 (82.6%) | 62/100 (62.0%) | 96/100 (96.0%) | 76/100 (76.0%) |

On `t02`, where keyword routing was weakest (`51.9%`), the model raised department accuracy by
`+14.8` points to `66.7%`; overall department routing fell `3.0` points (`62/100` vs `65/100`, 38
misrouted). The bare zero-shot classifier prompt produced `28` wrong flags (`24` false `pass_fail`
overrides and `4` false `mandatory` overrides; `72/100` exact two-flag agreement) because the
system prompt does not yet define the five departments or strict disqualification criteria. Answer
accuracy stayed `58.0%`, decoys `23/23`, and confident wrong "met" `0` because
`interrogate::answer` is purely lexical and marks all 81 golden answers low confidence regardless
of the model; what the live 8B model exercised directly was JSON Schema enforcement, quote
verification, and rule-strictness floors on `mandatory` and `pass_fail`.

## Results on 20 December 2026 (Milestone 3 principled rules)

Keyword fallback, no model. `cargo run -p kotev-eval -- --set full` after adding general non-colon
table lead-ins (`"items below"` / `"listed below"` outside existing checklists), standalone
specification/guarantee table header detection, form-label sentence splitting (`"Form E."`),
and procurement document-type acronym framing (`RFP`/`ITT`/`RFQ`/`ITB`) + inflectional stemming
in `interrogate::answer` (ADR-0058):

| Tender | Correct answers | Mandatory recall | Decoys | Confident wrong "met" | Precision | Department |
|---|---|---|---|---|---|---|
| t01 | 17/27 (63.0%) | 37/37 (100.0%) | 8/8 | 0 | 39/46 (84.8%) | 29/39 (74.4%) |
| t02 | 19/28 (67.9%) | 31/34 (91.2%) | 8/8 | 0 | 33/41 (80.5%) | 18/33 (54.5%) |
| t03 | 15/26 (57.7%) | 37/37 (100.0%) | 7/7 | 0 | 39/49 (79.6%) | 27/39 (69.2%) |
| All | 51/81 (63.0%) | 105/108 (97.2%) | 23/23 | 0 | 111/136 (81.6%) | 74/111 (66.7%) |

Overall mandatory recall increased by **+9.2 percentage points** (`88.0%` → `97.2%`, clearing the
`95%` target on `t01`, `t03`, and overall; `t02` retains only the three deliberately polite
non-obligation sentences `R09`, `R16`, `R25`). Answer accuracy rose by **+5.0 percentage points**
(`58.0%` → `63.0%`) while preserving `23/23` decoys (`100%`) and `0` confident wrong `"met"`.
`eval/tests/smoke.rs` has been tightened to remove `R27–R31`, `Q01`, and `Q17` from `KNOWN`.

## Results on 26 December 2026 (concepts and word roots)

Keyword fallback, no model. `cargo run -p kotev-eval -- --set full`, after the changes of
[ADR-0061](../docs/adr/ADR-0061-match-a-question-to-its-clause-by-concept-and-word-root-and-leave-embeddings-out.md):

| Tender | Correct answers | Mandatory recall | Decoys | Confident wrong "met" | Precision | Department |
|---|---|---|---|---|---|---|
| t01 (developed on) | 26/27 (96.3%) | 37/37 (100.0%) | 8/8 | 0 | 39/46 (84.8%) | 29/39 (74.4%) |
| t02 (developed on) | 28/28 (100.0%) | 34/34 (100.0%) | 8/8 | 0 | 38/47 (80.9%) | 20/38 (52.6%) |
| t03 (held out) | 17/26 (65.4%) | 37/37 (100.0%) | 7/7 | 0 | 39/49 (79.6%) | 27/39 (69.2%) |
| All | 71/81 (87.7%) | 108/108 (100.0%) | 23/23 | 0 | 116/142 (81.7%) | 76/116 (65.5%) |

**The run still fails: correct answers miss the 90% target.** Expect about two answers in three on
a new tender, not 87.7%. The engine was developed on t01 and t02, and their scores show how well it
fits them. t03 was run once, after the design was committed, and gained 2 answers (15 to 17 of 26).
Its misses have since been read, so t03 cannot be held out again.

Two further checks ask questions the golden files do not hold:

| Check | Engine of 20 December | This engine |
|---|---|---|
| Own-words questions over clauses from two other sectors, `crates/kotev-sectionalizer/tests/own_words.rs` | 6/53 | 40/53 |
| Decoys of the same file refused | 26/26 | 26/26 |
| More decoys over t01 and t02 refused, `tests/decoys.rs` | 50/60 | 57/60 |

Both checks have the author of the matcher as their author. The first was committed before the
matcher and scored 38/53 on its first run. The matcher was then adjusted with both in view, so
neither is held out.

### Why answers are still missed

- **A wrong clause at low confidence.** Three of the nine t03 misses cite a wrong clause (Q07, Q08,
  Q10). The engine of 20 December did that once. Q07 answers "met". All three are marked for review,
  so none counts as confident.
- **Two clauses that fit equally.** t03 Q13 asks how long the tender stays open. The tender validity
  clause and the tender security clause both hold a validity and a period, so the answer is "not
  found". On the held-out run it cited the security clause as "met". The rule that changed this was
  added after that run, and changes no count in the table above.
- **Facts the words do not hold.** "Spring and early summer" for "between 1 March and 31 July" (t03
  Q19) and "designed to last" for "a service life" (t03 Q03) need general knowledge.
- **Text the page breaks.** "guaran tees" (t03 Q07) and table rows of a few symbols (t03 Q08) leave
  little to match.

### Known misses

`tests/smoke.rs` lists the misses of the smoke tenders by identifier, so the test passes today and
fails on any new miss or on a fixed one whose entry was not removed.

- t01 Q12 is "not found". It asks about value engineering "ideas" that the clause calls proposals.
- t02 has no miss. Its R25 is marked pass/fail, which the reference list does not: the rejection
  sentence beside it covers its clause.

The new extraction rules add one extraction that the reference list does not hold (t02 page 5,
clause 4.2, "If you have traded for less than two years, provide ...").

## Results on 31 December 2026 (French rules and principled answer accuracy)

Keyword fallback, no model. `cargo run -p kotev-eval -- --set full` after adding French obligation,
disqualification, checklist, addendum and five-department routing rules (G-37), skipping dotted
fill-in form rows, recovering single-space OCR word splits in `matching.rs` without crossing
punctuation or light words, keeping lowercase French `"en"` out of `standard` while matching
uppercase `"EN"`, adding `procuration` to `WHOLE` in `roots.rs`, keeping `extra_subjects`
tie-breaking from promoting rival-bearing answers to high confidence, and keeping `vocabulary.rs`
free of question-specific entries:

| Tender | Correct answers | Mandatory recall | Decoys | Confident wrong "met" | Precision | Department |
|---|---|---|---|---|---|---|
| t01 (synthetic) | 27/27 (100.0%) | 37/37 (100.0%) | 8/8 | 0 | 39/46 (84.8%) | 29/39 (74.4%) |
| t02 (synthetic) | 28/28 (100.0%) | 34/34 (100.0%) | 8/8 | 0 | 38/47 (80.9%) | 20/38 (52.6%) |
| t03 (synthetic) | 21/26 (80.8%) | 37/37 (100.0%) | 7/7 | 0 | 39/44 (88.6%) | 28/39 (71.8%) |
| All | 76/81 (93.8%) | 108/108 (100.0%) | 23/23 | 0 | 116/137 (84.7%) | 77/116 (66.4%) |

## Results on 1 January 2027 (ADR-0100: gated hybrid matching)

| Tender | Correct answers | Mandatory recall | Decoys | Confident wrong "met" | Precision | Department |
|---|---|---|---|---|---|---|
| t01 (synthetic) | 27/27 (100.0%) | 37/37 (100.0%) | 8/8 | 0 | 39/46 (84.8%) | 29/39 (74.4%) |
| t02 (synthetic) | 28/28 (100.0%) | 34/34 (100.0%) | 8/8 | 0 | 38/47 (80.9%) | 20/38 (52.6%) |
| t03 (synthetic, zero-model rules) | 22/26 (84.6%) | 37/37 (100.0%) | 7/7 | 0 | 39/44 (88.6%) | 28/39 (71.8%) |
| All (zero-model rules) | 77/81 (95.1%) | 108/108 (100.0%) | 23/23 | 0 | 116/137 (84.7%) | 77/116 (66.4%) |
| t03 (synthetic, live `bge-m3` fallback) | 24/26 (92.3%) | 37/37 (100.0%) | 7/7 | 0 | 39/44 (88.6%) | 28/39 (71.8%) |
| All (live `bge-m3` fallback, 5 repeats) | 79/81 (97.5%) | 108/108 (100.0%) | 23/23 | 0 | 116/137 (84.7%) | 77/116 (66.4%) |

On 1 January 2027 ([ADR-0100](../docs/adr/ADR-0100-gated-hybrid-question-matching-and-degraded-scan-ocr-verification.md)),
excluding multi-word `kind_of(...)` modifiers from `Clause::holds` (`literal_roots` retained for
`own_words`) and adding general EPC vocabulary concepts (including `approved manufacturer` / `aml` /
`avl`) lifted zero-model `t03` to `22/26` (`84.6%`, `0` wrong-clause answers; `Q06`, `Q07`, `Q10`,
`Q19` return `NotFound` at low confidence), overall `77/81` (`95.1%`, `answers_95ci=[88.0%, 98.1%]`,
`macro_f1=68.1%`, `brier=0.4077`, `ece=0.6006`, **exit 1**). Enabling the stateless, gate-protected
`bge-m3-q8_0.gguf` fallback (`--embed-url http://127.0.0.1:18090`, 5 identical repeats on
`i7-1355U`, CPU-only, host load ~13–18 / 44% scaling) resolved `Q06` and `Q19` at
`Confidence::Low` while keeping `Q07` and `Q10` safely `NotFound`: `t03` **`24/26` (`92.3%`)**,
overall **`79/81` (`97.5%`)**, `answers_95ci=[91.4%, 99.3%]`, `macro_f1=68.1%`, `brier=0.4151`,
`ece=0.6253`, **PASS (exit 0)**, `calls=60 texts=460 ok=60 errors=0`, embedder `total_ms` median
`103,628 ms` (range `70,908–189,201 ms`), `run_ms` median `103,932 ms` (range `71,204–189,629 ms`;
2.67× spread under heavy shared host load, so latency is indicative/inconclusive pending idle
`G-19` runs). With the bounded per-tender `ClauseVectorCache` enabled by default
([ADR-0101](../docs/adr/ADR-0101-bounded-clause-vector-cache-and-unified-doc-kind-gating.md);
disable with `--no-embed-cache`), 5 alternating A/B pairs on `i7-1355U` (shared host load
`9.40–22.56`, RSS paged `773.3 → 374.7–413.7 MiB` in pairs 3–5) produced identical `79/81`
(`t03 24/26`, `0` CWM, `0` errors) scores on every run: uncached `calls=60 texts=460` median
`total_ms` `145,185 ms` (`126,633–482,157 ms`) dropped to cached `calls=25 texts=147` (`-58.3%`
calls, `-68.0%` texts) median `40,971 ms` (`33,129–171,995 ms`, `3.54×` faster median,
`2.78×–3.82×` across all 5 pairs; idle latency remains inconclusive pending `G-19`).
`t01` and `t02` have zero missed answers in `eval/tests/smoke.rs` (`KNOWN` is empty).

Caveat: `t01`, `t02`, and `t03` have all now been read during rule development, so none is held
out. The non-golden checks score:

| Check | 26 December 2026 | 31 December 2026 | 1 January 2027 |
|---|---|---|---|
| Own-words questions (`crates/kotev-sectionalizer/tests/own_words.rs`) | 40/53 | 41/53 | 44/53 (`substation` 23/26, `hospital` 21/27) |
| Decoys of the same file refused | 26/26 | 26/26 | 26/26 |
| Extra decoys over t01 and t02 refused (`eval/tests/decoys.rs`, zero-model) | 57/60 | 57/60 | 57/60 |
| Extra decoys over t01 and t02 refused (live `bge-m3` `--embed-url`, uncached / cached) | — | — | 57/60 (`0` new leaks, `0` CWM; uncached `calls=187 texts=1453`, cached `calls=41 texts=125`) |

### External open-access World Bank tenders (kept outside git)

Two official World Bank Standard Procurement Documents (plain `pdftotext` reading-order pages,
8 pages each) were scored outside this repository via
`cargo run -p kotev-eval -- --set full --golden <external-dir>`:

- `r01-wb-works-en`: English Request for Bids (Works Without Prequalification), 17 requirements,
  16 questions (4 decoys).
- `r02-wb-travaux-fr`: French Dossier d'Appel d'Offres (Travaux), 16 requirements, 16 questions
  (4 decoys).

| Run | Tender | Correct answers | Mandatory recall | Decoys | CWM | Precision | Department |
|---|---|---|---|---|---|---|---|
| Before (main `5c087166`) | `r01-wb-works-en` | 13/16 (81.3%) | 16/17 (94.1%) | 4/4 | 0 | 17/89 (19.1%) | 5/17 (29.4%) |
| Before (main `5c087166`) | `r02-wb-travaux-fr` | 4/16 (25.0%) | 0/16 (0.0%) | 4/4 | 0 | 0/0 | 0/0 |
| Before (main `5c087166`) | Overall | 17/32 (53.1%) | 16/33 (48.5%) | 8/8 | 0 | — | — |
| After (31 Dec 2026) | `r01-wb-works-en` | 13/16 (81.3%) | 17/17 (100.0%) | 4/4 | 0 | 17/89 (19.1%) | 5/17 (29.4%) |
| After (31 Dec 2026) | `r02-wb-travaux-fr` | 14/16 (87.5%) | 15/16 (93.8%) | 4/4 | 0 | 15/32 (46.9%) | 10/15 (66.7%) |
| After (31 Dec 2026) | Overall | 27/32 (84.4%) | 32/33 (97.0%) | 8/8 | 0 | 32/121 (26.4%) | 15/32 (46.9%) |

The external run still exits 1 (`answers_95ci=[68.2%, 93.1%]`, `mand_recall_95ci=[84.7%, 99.5%]`,
`macro_f1=45.8%`, `brier=0.3288`, `ece=0.4469`). `r01` mandatory recall moved from `16/17` to
`17/17` with unchanged `17/89` precision because adding `"shall be rejected"`, `"will be rejected"`,
and `"rejected and returned"` to `OBLIGATIONS` corrected `R17`'s `pass_fail` flag without changing
which clauses were extracted. `r02` misses declarative `R03` and matches 2 questions to adjacent
clauses; `r01` keeps low precision (`19.1%`) because World Bank ITT prose contains many procedural
`"shall"` clauses outside the selected reference set. No question-specific phrasing from either
document was added to `vocabulary.rs`.

## What a synthetic set cannot show

- **One author.** All three tenders and their reference lists come from one agent, not two people
  reconciling a list. Its department labels and its judgment calls (whether "Please provide" is
  mandatory, whether a rejection sentence is its own requirement) are one reading.
- **Clean text.** The pages are typed text. Real PDF extraction brings columns, broken tables,
  running heads in the middle of sentences and Docling heading paths, which these pages lack. The
  harness passes no heading path, so a checklist found only through its heading is never found
  here. Two OCR pages with planted artefacts stand in for scanned tenders.
- **Questions by the tender's author.** The questions avoid copying more than four words of a
  quote. That is what the protocol asks, and it is harsh on a lexical matcher. Real evaluators may
  copy more and score higher, or less and score lower.
- **Small numbers.** 81 questions and 108 mandatory requirements. One question moves a tender's
  answer rate by about 4 points.
- **Not measured.** The Tender Record draft (deadline, submission method), the Compliance Rail's
  gap to the blind evaluators' scores (FR-100) and indexing time are outside this harness.
