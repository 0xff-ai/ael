#!/usr/bin/env bash
set -euo pipefail

ROOT="${AEL_GATE_ROOT:-$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)}"
cd "$ROOT"

RUN_E2E=1
SPEC_ONLY=0
for arg in "$@"; do
  case "$arg" in
    --no-e2e) RUN_E2E=0 ;;
    --spec-only) SPEC_ONLY=1 ;;
    *) echo "unknown option: $arg (supported: --no-e2e, --spec-only)" >&2; exit 2 ;;
  esac
done

if [[ "$SPEC_ONLY" -eq 0 ]]; then
  echo "==> cargo clippy"
  cargo clippy --workspace --all-targets -- -D warnings

  echo "==> rust test suite"
  if command -v cargo-nextest >/dev/null 2>&1; then
    cargo nextest run --workspace --profile ci
  else
    cargo test --workspace
  fi

  if [[ ! -x "$ROOT/target/debug/ael" ]]; then
    echo "==> build ael binary"
    cargo build --bin ael
  fi
  export AEL_BIN="$ROOT/target/debug/ael"
else
  export AEL_BIN="${AEL_BIN:-$ROOT/target/debug/ael}"
fi

BASE="${AEL_BASE:-HEAD}"
echo "==> self-spec check & lock verification (base: $BASE)"
# `--yes` accepts a pull request's `.ael/` change; review of `.ael/` is the gate for it.
AEL_NO_DAEMON=1 "$AEL_BIN" check --yes --strict --base "$BASE"

BASE_OID="$(git rev-parse "${BASE}^{commit}")"
HEAD_OID="$(git rev-parse "HEAD^{commit}")"
if [[ "$BASE_OID" != "$HEAD_OID" ]]; then
  echo "==> semantic & lock diff (${BASE}..HEAD)"
  DIFF_STATUS=0
  DIFF_OUT="$(AEL_NO_DAEMON=1 "$AEL_BIN" diff --base "$BASE" HEAD --fail-on-breaking)" || DIFF_STATUS=$?
  printf '%s\n' "$DIFF_OUT"
  if [[ -n "${GITHUB_STEP_SUMMARY:-}" ]]; then
    printf '%s\n' "$DIFF_OUT" >> "$GITHUB_STEP_SUMMARY"
  fi
  if grep -Fq 'Contract text changed — review required' <<<"$DIFF_OUT"; then
    echo "::warning::AEL diff detected contract text changes (review required)"
  fi
  if grep -Fq 'Locked changes — review required' <<<"$DIFF_OUT"; then
    echo "::warning::AEL diff detected locked changes (review required)"
  fi
  if [[ "$DIFF_STATUS" -ne 0 ]]; then
    exit "$DIFF_STATUS"
  fi
fi

if [[ "$SPEC_ONLY" -eq 1 ]]; then
  exit 0
fi

echo "==> pi extension against the ael binary"
node npm/scripts/pi-extension.test.mjs

echo "==> ui typecheck, lint & live-engine tests"
pnpm --dir ui typecheck
pnpm --dir ui lint
pnpm --dir ui test

if [[ "$RUN_E2E" -eq 1 ]]; then
  echo "==> ui playwright e2e"
  pnpm --dir ui e2e
fi
