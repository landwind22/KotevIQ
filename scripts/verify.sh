#!/usr/bin/env bash
# The local merge gate. CI runs the same steps. Exits non-zero on the first failure.
set -euo pipefail
cd "$(dirname "$0")/.."

step() { printf '\n== %s\n' "$1"; }

step "boundary gate self-test"
node --test "scripts/*.test.mjs"

step "module boundaries"
node scripts/check-boundaries.mjs

step "rust format"
cargo fmt --all -- --check

step "rust lint (warnings are errors)"
cargo clippy --workspace --all-targets --locked -- -D warnings

step "rust tests"
cargo test --workspace --locked

if [ -f worker/pyproject.toml ]; then
  step "python worker"
  (cd worker && uv run --frozen ruff format --check . && uv run --frozen ruff check . \
    && uv run --frozen mypy --strict kotev_worker && uv run --frozen pytest -q)
fi

if [ -f apps/desktop/package.json ]; then
  step "interface"
  pnpm --dir apps/desktop install --frozen-lockfile
  pnpm --dir apps/desktop run check
fi

printf '\nverify: all gates passed\n'
