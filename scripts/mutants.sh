#!/usr/bin/env bash
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

export AEL_NO_DAEMON=1
export HEGEL_DATABASE="${HEGEL_DATABASE:-disabled}"
export HEGEL_SEED="${HEGEL_SEED:-42}"
export HEGEL_TEST_CASES="${HEGEL_TEST_CASES:-40}"

exec cargo mutants \
  --test-tool nextest \
  --test-workspace=true \
  --copy-target=true \
  --timeout 60 \
  "$@"
