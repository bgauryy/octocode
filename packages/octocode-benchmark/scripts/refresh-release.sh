#!/usr/bin/env bash
# Reproduce the release table on macOS, without launching a model session.
set -euo pipefail
umask 077
mode=
if [[ ${1:-} == --local ]]; then
  mode=--local
  shift
fi
if [[ $# != 2 ]]; then
  echo 'Usage: bash packages/octocode-benchmark/scripts/refresh-release.sh [--local] V19_INSTALL V20_INSTALL' >&2
  exit 2
fi
v19=$(cd "$1" && pwd)/node_modules/octocode-mcp/dist/index.js
v20=$(cd "$2" && pwd)
cd "$(dirname "$0")/../../.."
export OCTOCODE_LANE=${OCTOCODE_LANE:-release-benchmark}
bench=packages/octocode-benchmark/scripts
platform=$(node -p 'require("./packages/octocode-native/bin/platform.cjs").getPlatformSuffix()')
bin="$v20/node_modules/@octocodeai/octocode-native-$platform/octocode-mcp"
entry="$v20/node_modules/@octocodeai/octocode-mcp/dist/index.js"
if [[ ! -f "$v19" || ! -f "$entry" || ! -x "$bin" || "$platform" != darwin-* ]]; then
  echo 'Expected separate macOS package installs of v19 and v20 with its native package' >&2
  exit 2
fi
if [[ -n $mode ]]; then
  cmp "packages/octocode-native/npm/$platform/octocode-mcp" "$bin" || {
    echo 'The installed executable differs from the current local build. Repack and reinstall the host package.' >&2
    exit 1
  }
fi
cmp skills/octocode-research/scripts/plan-reads.mjs "$v20/node_modules/@octocodeai/octocode-mcp/skills/octocode-research/scripts/plan-reads.mjs" || {
  echo 'The installed planner differs from the benchmark source. Run the matching package prepack step.' >&2
  exit 1
}
mkdir -p .octocode/tmp/release-benchmark
work=$(mktemp -d "$PWD/.octocode/tmp/release-benchmark/run.XXXXXXXX")
echo "Private results in $work"
run_suite() {
  node skills-dev/octocode-dev/scripts/dev.mjs e2e --bin "$bin" --tier "$1" "--$2" | tee "$work/$2.log"
  sed -n 's/^ledger: //p' "$work/$2.log" > "$work/$2.path"
  test -s "$work/$2.path"
}
run_suite all offline
run_suite github live
offline=$(<"$work/offline.path")
live=$(<"$work/live.path")
node "$bench/tool-ratings.mjs" --bin "$bin" --ledger "$offline" > "$work/tools.csv"
node "$bench/read-benchmark.mjs" --bin "$bin" > "$work/reads.json"
node "$bench/contract-checks.mjs" --bin "$bin" --ledger "$offline" > "$work/contract-checks.json"
python3 -B "$bench/performance.py" --v19 "$v19" --v20 "$entry" --out "$work/performance.csv"
node "$bench/release-report.mjs" ${mode:+"$mode"} --bin "$bin" --from "$work" --offline "$offline" --live "$live" --write
node "$bench/release-report.mjs" ${mode:+"$mode"} --bin "$bin" --check
