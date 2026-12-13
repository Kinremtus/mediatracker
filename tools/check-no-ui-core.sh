#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."

failed=0

if [ -e client ] || [ -e ui-core ] || [ -e crates/ui-core ]; then
  echo "[-] client or ui-core tree must not live in the AGPL server" >&2
  failed=1
fi

if grep -RIn --exclude-dir=target --exclude-dir=.git --exclude-dir=docs \
  --exclude='*.md' -E 'ui[-_]core' \
  Cargo.toml Cargo.lock src crates templates static 2>/dev/null; then
  echo "[-] ui-core reference in the server build" >&2
  failed=1
fi

if [ "$failed" -eq 0 ]; then
  echo "[x] no ui-core in the AGPL server"
fi
exit "$failed"
