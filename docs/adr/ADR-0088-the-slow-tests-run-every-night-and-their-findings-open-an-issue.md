---
status: accepted
date: 2026-12-29
decision-makers: engineering lead (an AI agent), requested by the repository owner, who has not reviewed this record.
---

# The slow tests run every night, and their findings open an issue

## Context and Problem Statement

[ADR-0026](ADR-0026-ci-on-github-hosted-runners-for-now.md) took the schedule off `nightly.yml`, because a private
repository pays for each minute. Nobody ever started it by hand (G-25). The first try, on 29 December 2026, failed within
a minute: `cargo mutants` could not create its folder, and `cargo fuzz` built for a target on which its address sanitizer
does not run. The repository is public now, and
[standard runners are free for a public repository](https://docs.github.com/en/billing/concepts/product-billing/github-actions).

The first run that worked showed why it matters. In `kotev-readiness`, 122 of 320 changes to the code passed every test
of the crate. Most of them were in the forecast, the interval of the win rate and the advice to bid. How do these tests
run without a person who starts them, and who learns what they find?

## Considered Options

- A schedule, and one issue that holds the findings, against a list of the known survivors.
- A schedule, and a red run in the list of runs.
- A threshold, such as "80% of the mutants are caught", in the merge gate.

## Decision Outcome

Chosen option: a schedule with one issue, against a list.

1. **`nightly.yml` runs each night at 02:17 UTC**, and by hand. It does not hold back a pull request.
2. **The mutation tests are split into [shards](https://mutants.rs/shards.html)**, so that one night is enough. Each of
   the four fuzz targets gets 15 minutes. A compiler and each tool are pinned. A test program gets 4 GiB of memory,
   because a mutant that fills a list without end took the whole runner down, and its report with it.
3. **`scripts/mutants-accepted.txt` names the survivors that are known.** The run finds something when a survivor is not
   on the list, and also when a test now notices one that is. So the list can only get shorter without a decision.
4. **A fuzzing fault names the target and the seed, and nothing else.** The repository is public, and an input that breaks
   a parser can be an open security fault. The same seed repeats the run on a PC.
5. **One issue with the label `nightly` says what was found.** A later run changes it, and a clean run closes it.
6. **The tests of the sums in `kotev-readiness` come with this change** (`crates/kotev-readiness/tests/sums.rs`). Their
   numbers are worked out by hand, because people decide on a bid with them.

## Consequences

- Good, because new code without a real test shows the next morning.
- Good, because a night without a finding asks nothing of anybody.
- Bad, because GitHub [stops the schedule of a public repository after 60 days without
  activity](https://docs.github.com/en/actions/reference/workflows-and-actions/events-that-trigger-workflows).
- Bad, because the owner has not named the person who reads the issue. Until then everybody who watches the repository
  gets it.
- Bad, because a stranger who reads a failed fuzzing job can repeat it with the seed. The code and the targets are public,
  so the seed saves that person the fifteen minutes of the search and no more. Without it nobody here could repeat the
  fault.
- Bad, because the list of survivors in `kotev-domain` is long, and each line is a test that is missing.
- This replaces the item "`nightly.yml` has no schedule" of ADR-0026.

## Confirmation

- `scripts/check-mutants.test.mjs` checks the comparison.
- A run by hand of this workflow, on the branch of this change.
- [How to read the nightly report](../runbooks/read-the-nightly-report.md).
