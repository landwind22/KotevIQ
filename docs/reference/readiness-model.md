# How readiness is counted

This page gives the whole formula behind the readiness score, so that anybody can check a score by hand. The decision and
its reasons are in [ADR-0082](../adr/ADR-0082-readiness-counts-the-answer-and-its-document-and-shows-its-sums.md). The
code is `crates/kotev-domain/src/readiness.rs` and `crates/kotev-readiness/src/lib.rs`.

This is formula 2. Each saved score keeps the number of its formula.

## One requirement

```text
s = A × (1 + r × E) / (1 + r)
```

- `A` is the answer: 1 for met, ½ for partly met, 0 for not met, not found or no answer yet.
- `r` is 1 when the requirement needs a document, and 0 when it does not. Every requirement needs one until somebody
  says otherwise.
- `E` is 1 when a document is attached and in date, and 0 when it is missing or expired.

| Answer | Document in date, or none needed | Document missing or expired |
|---|---|---|
| Met | 1 | ½ |
| Partly met | ½ | ¼ |
| Not met, not found or no answer | 0 | 0 |

An answer that the Authority set by hand with a reason counts as if its document were there. The count of missing
documents still names it, because the document is not there.

## The bid

```text
R = Σ(w × s) / Σ(w) × 100
```

The weight `w` is 1 for a normal requirement, 2 for an important one and 3 for a critical one. A requirement that does
not apply is in neither sum. A section uses the same formula over its own requirements.

There are two rules, and the Authority chooses one for each bid:

- Under the dual rule, which a new bid has, `R` leaves the mandatory gates out.
- Under the other rule, `R` counts every requirement.

The core sums whole numbers and rounds once, down, to a hundredth of a percent. So a bid at 89.99% is never shown as
90%.

## May the bid go out?

All four must hold:

1. Every mandatory gate is fully met, which means `s = 1`.
2. No critical requirement stands at 0.
3. No flag on the work of the AI is open.
4. `R` reaches the least score of the bid. That is 90% for a new bid.

A bid that meets the first three and scores from 80% to its least score is **good**. It may not go out yet. The reasons are
in [ADR-0083](../adr/ADR-0083-a-bid-is-ready-from-90-percent-and-good-from-80.md).

At 2 points or less from the least score, on either side, the app says that the result is close.

## A worked example

A bid has one gate and five other requirements. Its rule is the dual one.

| Requirement | Importance | `w` | Answer | Document | `s` | `w × s` |
|---|---|---|---|---|---|---|
| Bid bond (gate) | Critical | 3 | Met | In date | 1 | Not counted |
| Method statement | Critical | 3 | Met | In date | 1 | 3 |
| ISO 9001 certificate | Important | 2 | Met | In date | 1 | 2 |
| Safety statistics | Important | 2 | Met | Missing | ½ | 1 |
| Declaration of interests | Normal | 1 | Met | None needed | 1 | 1 |
| Training plan | Normal | 1 | Partly met | Missing | ¼ | ¼ |
| **Sum without the gate** | | **9** | | | | **7¼** |

`R = 7.25 / 9 = 80.55%`. The gate is closed and no critical requirement stands at 0. So the bid is good, and it may
not go out yet. Were the safety statistics to arrive, `R` would be `8.25 / 9 = 91.66%`, and the bid would be ready. That is
within 2 points of 90%, so the app would also say that it is close.

## What the app keeps for an audit

- Each line of the score: the weight, the share, the reason, and whether it is a gate.
- Who changed how a requirement counts, when and why. This is an event of the Work Pack, so every PC has it.
- For each saved score: the number of the formula, six counts, and the change since the last score in three parts:
  1. **Scope:** a requirement came, went, or counts in another way, or the bid got another rule.
  2. **Expired documents.**
  3. **Work of the team:** answers and documents.

The three parts add up to the whole change.

## What the score does not say

The weights, the share of ½ for a document and the least score are judgements of people. The score says how complete a
bid is. It does not say how likely it is to win.
