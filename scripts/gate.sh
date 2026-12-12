#!/usr/bin/env bash
#MISE description="Merge gate: fmt, clippy, nextest, spec and semantic-diff checks, UI typecheck, lint, tests and e2e"
#MISE env={AEL_NO_DAEMON = "1"}
#USAGE flag "--no-e2e" help="Skip the Playwright e2e suite while iterating"
#USAGE flag "--spec-only" help="Run only the spec, lock and semantic-diff checks"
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
  echo "==> cargo fmt --check"
  cargo fmt --all -- --check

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

# Resolve the base revision for the semantic diff. CI exports AEL_BASE as the
# merge base. Local runs fall back to the merge base with the first default
# branch that resolves, so the diff also runs on a developer checkout.
if [[ -n "${AEL_BASE:-}" ]]; then
  BASE="$AEL_BASE"
  BASE_REASON="AEL_BASE"
else
  BASE="HEAD"
  BASE_REASON=""
  for candidate in upstream/main origin/main main; do
    if git rev-parse --verify --quiet "${candidate}^{commit}" >/dev/null; then
      if merge_base="$(git merge-base HEAD "$candidate" 2>/dev/null)" && [[ -n "$merge_base" ]]; then
        BASE="$merge_base"
        BASE_REASON="merge-base with $candidate; AEL_BASE unset"
        break
      fi
    fi
  done
  if [[ -z "$BASE_REASON" ]]; then
    echo "==> semantic diff skipped: AEL_BASE unset and no upstream/main, origin/main, or main resolves; checking against HEAD"
  fi
fi
if [[ -n "$BASE_REASON" ]]; then
  echo "==> base: $BASE ($BASE_REASON)"
fi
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

echo "==> ui typecheck, lint & live-engine tests"
bun run --cwd ui typecheck
bun run --cwd ui lint
bun run --cwd ui test

if [[ "$RUN_E2E" -eq 1 ]]; then
  echo "==> ui playwright e2e"
  bun run --cwd ui e2e
fi
