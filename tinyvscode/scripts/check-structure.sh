#!/bin/sh
# Structure rules for tinyeditor (RFC 2026-12-07-tinyeditor-structure-and-lints):
#   1. every Rust source file under crates/ and examples/ has at most MAX_LINES lines (tests included);
#   2. every crate inherits the strict workspace lint profile (`[lints] workspace = true`).
# Data files (catalog.toml, grammars.toml, themes), Markdown and generated bundles are not Rust source and
# are not checked. Exit 1 lists every violation.
set -eu
cd "$(dirname "$0")/.."
MAX_LINES=${MAX_LINES:-400}
status=0

long=$(find crates examples -name '*.rs' -not -path '*/target/*' -exec wc -l {} + |
  awk -v max="$MAX_LINES" '$2 != "total" && $1 > max { print $1 " " $2 }' | sort -rn)
if [ -n "$long" ]; then
  echo "Rust files over $MAX_LINES lines:"
  echo "$long" | sed 's/^/  /'
  status=1
fi

for manifest in crates/*/Cargo.toml; do
  if ! awk '/^\[lints\]/ { section = 1; next } /^\[/ { section = 0 } section && /^workspace *= *true/ { found = 1 }
            END { exit !found }' "$manifest"; then
    echo "Crate without the workspace lint profile ([lints] workspace = true): $manifest"
    status=1
  fi
done

[ "$status" -eq 0 ] && echo "structure: every Rust file has at most $MAX_LINES lines; every crate uses the workspace lints"
exit "$status"
