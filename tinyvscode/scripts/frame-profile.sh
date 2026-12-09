#!/bin/sh
# Frame profile of tinyeditor: what a frame costs to build and in all (build, tessellation and
# GPU submit) in fixed scenes, and how long a keystroke takes to reach the screen under load.
#
#   slot cargo build --release -p tiny-app --features scripted
#   PROFILE_TMP=../.octocode/tmp/tinyeditor sh scripts/frame-profile.sh target/release/tinyeditor
#
# The binary must be built with `--features scripted`: the shipped build has no scripted runs.
# The window must stay on show while the script runs (a hidden window gets no frames; such a
# run is retried, then reported as `hidden`). Numbers from a busy machine mislead, so the script
# stops when the one-minute load average is above MAX_LOAD (2); FORCE=1 runs anyway and says so.
# RUNS (3) is how often each scene runs. Output: Markdown tables on standard output.
set -eu

BIN=${1:?usage: frame-profile.sh <tinyeditor built with --features scripted>}
RUNS=${RUNS:-3}
MAX_LOAD=${MAX_LOAD:-2}
ROOT=${PROFILE_TMP:-${TMPDIR:-/tmp}}

load=$(uptime | sed 's/.*load averages*: *//' | awk '{ gsub(",", "", $1); print $1 }')
if awk -v load="$load" -v max="$MAX_LOAD" 'BEGIN { exit !(load > max) }'; then
    if [ "${FORCE:-0}" != 1 ]; then
        echo "load average $load is above $MAX_LOAD: the numbers would mislead (FORCE=1 runs anyway)" >&2
        exit 1
    fi
    echo "> Measured at load average $load: read the ratios, not the absolute values."
    echo
fi

mkdir -p "$ROOT"
work=$(mktemp -d "$ROOT/tinyeditor-profile.XXXXXX")
trap 'rm -rf "$work"' EXIT
mkdir -p "$work/home" "$work/ws/src" "$work/ws/tree"

# The fixture: 1,000 four-line functions (4,000 lines), its first 1,900 and 800 lines, a
# folder of 1,500 files, one commit, then one changed line in every function.
(
    cd "$work/ws"
    i=0
    while [ "$i" -lt 1000 ]; do
        printf 'pub fn f_%s(x: u32) -> u32 {\n    let y = x * 2; // step %s\n    y + %s\n}\n' "$i" "$i" "$i"
        i=$((i + 1))
    done >src/big.rs
    head -1900 src/big.rs >src/mid.rs
    head -800 src/big.rs >src/small.rs
    i=0
    while [ "$i" -lt 1500 ]; do
        : >"tree/file_$(printf %04d "$i").rs"
        i=$((i + 1))
    done
    git init -q .
    git config user.name profile && git config user.email profile@example.invalid
    git config commit.gpgsign false
    git add -A >/dev/null && git commit -qm base
    sed 's/let y = x \* 2;/let y = x.wrapping_mul(3);/' src/big.rs >src/big.rs.new && mv src/big.rs.new src/big.rs
)

# One run of a scene: the variables that set it up, then the lines it printed. A run whose
# window got no frames is tried again.
run() {
    attempt=0
    while [ "$attempt" -lt 3 ]; do
        env TINYEDITOR_HOME="$work/home" TINYEDITOR_TIMING=1 TINYEDITOR_SMOKE="$work/shot.png" "$@" \
            "$BIN" --trust "$work/ws" >"$work/log" 2>&1 || true
        if ! grep -q 'got no frames' "$work/log"; then
            return 0
        fi
        attempt=$((attempt + 1))
    done
    return 1
}

# The numbers of a `… frames in …` line: frames, build average, whole average, 95th, worst.
frames_row() {
    sed -n "s/^tinyeditor: $1\([0-9]*\) frames in [0-9]* ms; building one took \([0-9.]*\) ms on average, [0-9.]* ms at most; a whole frame took \([0-9.]*\) ms on average, \([0-9.]*\) ms at the 95th percentile, \([0-9.]*\) ms at most.*/\1 | \2 | \3 | \4 | \5/p" "$work/log" | tail -1
}

scene() {
    name=$1
    label=$2
    shift 2
    n=0
    while [ "$n" -lt "$RUNS" ]; do
        if run "$@"; then
            row=$(frames_row "$label")
            echo "| $name | ${row:-no timing line} |"
        else
            echo "| $name | hidden |"
        fi
        n=$((n + 1))
    done
}

typing() {
    n=0
    while [ "$n" -lt "$RUNS" ]; do
        if run TINYEDITOR_SMOKE_FILE="src/$2" TINYEDITOR_SMOKE_ACTION="typing-load:50"; then
            keys=$(sed -n 's/.*typing-under-load keystrokes=[0-9]* median_ms=\([0-9.]*\) p95_ms=\([0-9.]*\) slowest_ms=\([0-9.]*\).*/\1 | \2 | \3/p' "$work/log" | tail -1)
            echo "| $1 | ${keys:-no benchmark line} |"
        else
            echo "| $1 | hidden |"
        fi
        n=$((n + 1))
    done
}

echo "### Frames at rest"
echo
echo "| Scene | Frames | Build, average ms | Whole frame, average ms | 95th percentile ms | Worst ms |"
echo "|---|---:|---:|---:|---:|---:|"
scene "Gallery" "" TINYEDITOR_SMOKE_GALLERY=1
scene "Command palette" "" TINYEDITOR_SMOKE_OVERLAY=commands
scene "4,000-line file" "" TINYEDITOR_SMOKE_FILE=src/big.rs
scene "Split diff, 1,000 changed lines" "" TINYEDITOR_SMOKE_SELECT=src/big.rs TINYEDITOR_SMOKE_SPLIT=1
echo
echo "### Frames while the wheel turns 40 notches"
echo
echo "| Scene | Frames | Build, average ms | Whole frame, average ms | 95th percentile ms | Worst ms |"
echo "|---|---:|---:|---:|---:|---:|"
scene "800-line file" "scroll: " TINYEDITOR_SMOKE_FILE=src/small.rs TINYEDITOR_SMOKE_ACTION="scroll:700,300,40"
scene "1,900-line file" "scroll: " TINYEDITOR_SMOKE_FILE=src/mid.rs TINYEDITOR_SMOKE_ACTION="scroll:700,300,40"
scene "4,000-line file" "scroll: " TINYEDITOR_SMOKE_FILE=src/big.rs TINYEDITOR_SMOKE_ACTION="scroll:700,300,40"
scene "File tree, 1,500 files" "scroll: " TINYEDITOR_SMOKE_VIEW=files TINYEDITOR_SMOKE_ACTION="tree-double:tree;;scroll:150,400,40"
scene "Split diff" "scroll: " TINYEDITOR_SMOKE_SELECT=src/big.rs TINYEDITOR_SMOKE_SPLIT=1 TINYEDITOR_SMOKE_ACTION="scroll:900,300,40"
scene "Terminal scrollback" "scroll: " TINYEDITOR_SMOKE_TYPE='seq 1 3000\n' TINYEDITOR_SMOKE_ACTION="scroll:700,650,-40"
echo
echo "### Keystroke to frame, 50 keystrokes under terminal flood and search"
echo
echo "| File | Median ms | 95th percentile ms | Slowest ms |"
echo "|---|---:|---:|---:|"
typing "800 lines" small.rs
typing "1,900 lines" mid.rs
typing "4,000 lines" big.rs
