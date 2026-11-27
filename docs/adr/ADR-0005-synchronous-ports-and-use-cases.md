---
status: accepted
date: 2026-11-26
decision-makers: repository owner
---

# Keep ports and use cases synchronous

## Context and Problem Statement

The application layer reaches the outside world through ports (`crates/kotev-app/src/ports.rs`).
Some of what sits behind them is slow: parsing a tender, running a local model, uploading to a
Work Pack. The specification uses tokio for the in-process event bus. Should the ports and the
use cases be `async`?

## Considered Options

- Synchronous ports and use cases. tokio appears in the application layer only as the broadcast
  channel behind the bus, and at the edges.
- Async ports throughout, with tokio as the runtime for every use case.

## Decision Outcome

Chosen option: synchronous ports and use cases, because a command runs inside one SQLite
transaction on one writer. `WorkPackService::execute` loads the events, folds them, and calls
`WorkPackStore::commit` once. There is nothing to run concurrently inside that, and an async
core would put a runtime under every test and buy nothing.

The desktop shell moves slow calls onto blocking threads. Adapters that talk to the network may
use async internally and block at the port.

## Consequences

- Good, because domain and application tests are plain `#[test]` functions with no runtime and
  no timing. They are deterministic, because the clock, the IDs and the randomness are injected.
- Good, because one writer means no lock ordering to get wrong.
- Bad, because an adapter that is async inside must bridge to a blocking port. That bridge is
  written once per adapter.
- Bad, because a long call blocks its thread. The shell must not call a port from the thread
  that drives the web view.

## Confirmation

- `ports.rs` declares no `async fn`. A reviewer checks this. No automated check exists yet.
- `kotev-app`'s tests run without a runtime. If a port became async, they would not compile.
- `scripts/check-boundaries.mjs` keeps tokio out of the domain.
