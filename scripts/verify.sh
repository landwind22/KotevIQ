#!/usr/bin/env bash
# The local merge gate. CI runs the same steps. Exits non-zero on the first failure.
set -euo pipefail
cd "$(dirname "$0")/.."

step() { printf '\n== %s\n' "$1"; }

step "gate script self-tests"
node --test "scripts/*.test.mjs"

step "module boundaries"
node scripts/check-boundaries.mjs

step "documentation pointers"
node scripts/check-doc-pointers.mjs

step "capabilities"
node scripts/check-capabilities.mjs

step "release"
node scripts/check-release.mjs

step "spelling"
# CI runs typos too; locally it is skipped only when the tool is not installed.
if command -v typos >/dev/null 2>&1; then
  typos
else
  printf 'SKIPPED: typos is not installed\n'
fi

step "rust format"
cargo fmt --all -- --check

step "rust lint (warnings are errors)"
cargo clippy --workspace --all-targets --locked -- -D warnings
# Optional features are off in the workspace build, so lint and test each one on its own crate.
cargo clippy -p kotev-ai --all-targets --features mode-b --locked -- -D warnings
cargo clippy -p kotev-sync --all-targets --features hosted --locked -- -D warnings
cargo clippy -p kotev-desktop --all-targets --features mode-b --locked -- -D warnings

step "rust tests"
# Every failing test binary is reported, not only the first.
cargo test --workspace --locked --no-fail-fast
cargo test -p kotev-ai --features mode-b --locked
cargo test -p kotev-sync --features hosted --locked
cargo test -p kotev-desktop --features mode-b --locked --test mode_b_online_draft

# The privacy claim as a test: the end-to-end walk across four PCs must pass with no network
# interface except loopback. The control inside the suite fails if an outside address answers.
step "end to end with no network"
if command -v unshare >/dev/null 2>&1 && unshare -rn true 2>/dev/null; then
  cargo test -p kotev-desktop --locked --no-run
  # unshare -rn leaves loopback down, so a sidecar cannot bind 127.0.0.1.
  unshare -rn bash -c 'ip link set lo up && cargo test -p kotev-desktop --locked --offline -- --include-ignored'
elif [ "${KOTEV_REQUIRE_NETNS:-0}" = "1" ]; then
  printf 'FAILED: the no-network run is required here and no network namespace is available\n'
  exit 1
else
  printf 'SKIPPED: this machine does not allow an unprivileged network namespace\n'
fi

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
