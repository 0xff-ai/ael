#!/usr/bin/env bash
set -euo pipefail

cd "$(dirname "${BASH_SOURCE[0]}")/.."
export AEL_NO_DAEMON=1
exec bun run scripts/gate.ts "$@"
