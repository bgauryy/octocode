#!/bin/sh
# Structure rules for tinyeditor (RFC 2026-12-07-tinyeditor-structure-and-lints):
#   1. every Rust source file under crates/ and examples/ has at most MAX_LINES lines (tests included);
#   2. every crate inherits the strict workspace lint profile (`[lints] workspace = true`);
#   3. only crates/tiny-ui and crates/tiny-app may depend on `egui`;
#   4. crates/tiny-ui must not depend on any `tiny-*` crate or `eframe`.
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

for manifest in crates/*/Cargo.toml; do
  case "$manifest" in
    crates/tiny-ui/Cargo.toml|crates/tiny-app/Cargo.toml) ;;
    *)
      if awk '
        /^\[.*dependencies\]/ { section = 1; next }
        /^\[/ { section = 0 }
        section && /^[[:space:]]*egui(\.workspace)?[[:space:]]*=/ { found = 1 }
        END { exit !found }
      ' "$manifest"; then
        echo "Only crates/tiny-ui and crates/tiny-app may depend on egui: $manifest"
        status=1
      fi
      ;;
  esac
done

if awk '
  /^\[.*dependencies\]/ { section = 1; next }
  /^\[/ { section = 0 }
  section && (/^[[:space:]]*tiny-[a-z0-9_-]*[[:space:]]*=/ || /^[[:space:]]*eframe[[:space:]]*=/) { found = 1 }
  END { exit !found }
' crates/tiny-ui/Cargo.toml; then
  echo "crates/tiny-ui/Cargo.toml must not depend on any tiny-* crate or eframe"
  status=1
fi

[ "$status" -eq 0 ] && echo "structure: every Rust file has at most $MAX_LINES lines; every crate uses the workspace lints; egui/tiny-ui boundaries hold"
exit "$status"
