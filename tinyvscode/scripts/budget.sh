#!/bin/sh
# Measures a release build against the size and speed budget and fails past any limit.
#
#   scripts/budget.sh [path/to/tinyeditor]     (default: target/release/tinyeditor)
#   BUDGET_RUNS=5 scripts/budget.sh [path/to/tinyeditor]   # independent launches, all must pass
#
# Keep the pointer off the app's window while it runs: every mouse move over it draws a frame,
# which the idle measurement counts.
# With BUDGET_INPUT=isolated the native window stays visible, passes mouse events through and
# doesn't take keyboard focus on launch. Use this on a desktop that someone is actively using.
#
# BUDGET_WORKSPACE=/path/to/source measures an existing tree without changing its files.
# It opens the app for about 12 seconds on a small scratch repository, with its own home
# folder, so it neither reads nor changes your settings. BUDGET_TMP names the folder for
# that scratch data (default: the system temporary folder).
set -eu

BIN=${1:-target/release/tinyeditor}
# 10.75 MiB. Raised from 9 MiB when ripgrep's engine was linked in (measured +1.59 MB, the size
# of ripgrep's own release build) so that search needs nothing installed; then from 10.5 MiB on
# 2026-12-10, measured on aarch64-apple-darwin: the build had grown to 11,113,872 B (+103,824 B
# over 10.5 MiB) from editor work, and the OS text recognizer behind `ocr` (tiny-ocr) added at most
# 49,952 B more (11,163,824 B). A ceiling, not a target.
MAX_BINARY_BYTES=11272192
MAX_FIRST_FRAME_MS=200
MAX_IDLE_CPU_MS=50         # CPU the process may use in 6 idle seconds
MAX_RSS_KB=153600          # 150 MiB with one shell

[ -x "$BIN" ] || { echo "budget: $BIN is not built" >&2; exit 2; }
input=${BUDGET_INPUT:-interactive}
case $input in
    interactive|isolated) ;;
    *) echo "budget: BUDGET_INPUT must be interactive or isolated" >&2; exit 2 ;;
esac
runs=${BUDGET_RUNS:-1}
case $runs in
    0*|*[!0-9]*) echo "budget: BUDGET_RUNS must be a positive integer" >&2; exit 2 ;;
esac
if [ "$runs" -gt 1 ]; then
    run=1
    passed=0
    while [ "$run" -le "$runs" ]; do
        echo "Launch $run of $runs"
        if BUDGET_RUNS=1 sh "$0" "$BIN"; then
            passed=$((passed + 1))
        fi
        run=$((run + 1))
    done
    echo "Launches within every budget: $passed/$runs"
    [ "$passed" -eq "$runs" ]
    exit
fi
work=$(mktemp -d "${BUDGET_TMP:-${TMPDIR:-/tmp}}/tinyeditor-budget.XXXXXX")
trap 'rm -rf "$work"' EXIT
mkdir -p "$work/repo" "$work/home"
if [ -n "${BUDGET_WORKSPACE:-}" ]; then
    repo=$(CDPATH= cd -- "$BUDGET_WORKSPACE" && pwd)
else
    repo="$work/repo"
(
    cd "$work/repo"
    git init -q -b main .
    git config user.name budget && git config user.email budget@example.invalid
    git config commit.gpgsign false
    echo one > file.txt && git add . && git commit -qm base
    echo two >> file.txt
)
fi

# CPU time of a process in milliseconds, from ps's [[hh:]mm:]ss.cc.
cpu_ms() {
    ps -o cputime= -p "$1" | awk -F: '{ s = 0; for (i = 1; i <= NF; i++) s = s * 60 + $i; printf "%d", s * 1000 }'
}

echo "Window input: $input"
TINYEDITOR_HOME="$work/home" TINYEDITOR_BUDGET_INPUT="$input" TINYEDITOR_TIMING=1 "$BIN" --trust "$repo" 2>"$work/log" &
pid=$!
sleep 6
before=$(cpu_ms "$pid")
sleep 6
after=$(cpu_ms "$pid")
rss=$(ps -o rss= -p "$pid" | tr -d ' ')
children_table=$(ps -eo pid=,ppid=,args= | awk -v p="$pid" '$2 == p { print $0 }')
non_daemon_children=$(printf '%s\n' "$children_table" | awk 'NF > 0 && $0 !~ /--pty-daemon/ { print $1 }')
daemon_children=$(printf '%s\n' "$children_table" | awk 'NF > 0 && $0 ~ /--pty-daemon/ { print $1 }')
kill "$pid" 2>/dev/null || :
wait "$pid" 2>/dev/null || :
sleep 1
leaked=0
for c in $non_daemon_children; do
    if kill -0 "$c" 2>/dev/null; then
        leaked=$((leaked + 1))
    fi
done

binary=$(wc -c <"$BIN" | tr -d ' ')
first_frame=$(sed -n 's/.*first frame after \([0-9]*\) ms.*/\1/p' "$work/log" | head -1)
idle=$((after - before))

failed=0
check() { # name value limit unit
    if [ -z "$2" ]; then
        printf '%-22s %12s  (not measured)  FAIL\n' "$1" "-"; failed=1
    elif [ "$2" -le "$3" ]; then
        printf '%-22s %12s  limit %s %s\n' "$1" "$2" "$3" "$4"
    else
        printf '%-22s %12s  limit %s %s  FAIL\n' "$1" "$2" "$3" "$4"; failed=1
    fi
}
check "binary" "$binary" "$MAX_BINARY_BYTES" bytes
check "first frame" "$first_frame" "$MAX_FIRST_FRAME_MS" ms
check "idle CPU in 6 s" "$idle" "$MAX_IDLE_CPU_MS" ms
check "memory with a shell" "$rss" "$MAX_RSS_KB" KiB
check "leaked child procs" "$leaked" 0 procs
if [ "$failed" -ne 0 ]; then
    # The fixture is removed at exit. Keep its timing evidence in the batch report.
    printf 'CPU counter before and after idle sampling: %s ms, %s ms\n' "$before" "$after"
    sed -n -e '/^tinyeditor: first .* after [0-9]/p' \
        -e '/^tinyeditor: [0-9][0-9]* frames in /p' "$work/log"
fi
# Clean up the isolated scratch pty-daemon started inside $work/home
for c in $daemon_children; do
    if kill -0 "$c" 2>/dev/null; then
        kill "$c" 2>/dev/null || :
    fi
done
exit "$failed"
