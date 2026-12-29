# How to read the nightly report

Use this guide when an issue with the label `nightly` is open. The workflow `nightly` opens it when a slow test finds
something, changes it each night, and closes it after a clean run
([ADR-0088](../adr/ADR-0088-the-slow-tests-run-every-night-and-their-findings-open-an-issue.md)).

## "No test notices this change"

The mutation test made one small change to the code, such as `<` to `<=`, and every test still passed.

1. Open the line. Ask what a person would see if the code really were like that.
2. If somebody would see a difference, write a test for that difference. Check that it fails with the change.
3. If the change makes no difference to anybody, simplify the code so that the change is not possible. If that cannot be
   done, add the line to `scripts/mutants-accepted.txt`, without its line and column.

To try one function on your PC:

```bash
cargo install cargo-mutants --version 27.1.0 --locked
cargo mutants --package kotev-readiness --re forecast_readiness
```

## "A test notices this one now"

Take the line off `scripts/mutants-accepted.txt`. To make the list again from a whole run:

```bash
gh run download <run> --pattern 'mutants-*' --dir reports
node scripts/check-mutants.mjs reports --write
```

## "Fuzzing: failure"

An input made a parser crash, hang or use too much memory. Such an input can come from outside, so treat it as a security
fault ([disclosure policy](../security/disclosure-policy.md)).

1. The repository is public, so the run keeps neither the input nor the trace. Do not write them in the issue either.
2. Repeat the run on your PC, on the commit of that run, with the target and the seed that the job names:

   ```bash
   rustup toolchain install nightly-2026-12-15 --profile minimal --component rust-src
   cargo install cargo-fuzz --version 0.13.2 --locked
   cargo +nightly-2026-12-15 fuzz run --target x86_64-unknown-linux-gnu <target> "$(mktemp -d)" -- \
     -seed=<seed> -max_total_time=1800 -rss_limit_mb=4096
   ```

   This starts as the run did, on Linux with an x86-64 processor and without inputs from earlier runs. It should come to
   the same input, and writes that to `fuzz/artifacts/<target>/`. If it finds nothing, run it longer or with other
   seeds: a fault that depends on time or memory does not always come back.
3. Add the input to the smoke tests of that parser, see them fail, and then fix the parser. Publish the input with the
   fix, not before it.

## When there is no report

GitHub stops a schedule after 60 days without activity in the repository. Open the workflow **nightly** on GitHub and
choose **Enable workflow**.
