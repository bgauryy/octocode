#!/bin/sh
# Measures a release build against the size and speed budget and fails past any limit.
#
#   scripts/budget.sh [path/to/tinyeditor]     (default: target/release/tinyeditor)
#
# Keep the pointer off the app's window while it runs: every mouse move over it draws a frame,
# which the idle measurement counts.
#
# It opens the app for about 12 seconds on a small scratch repository, with its own home
# folder, so it neither reads nor changes your settings. BUDGET_TMP names the folder for
# that scratch data (default: the system temporary folder).
set -eu

BIN=${1:-target/release/tinyeditor}
# 10.5 MiB, raised from 9 MiB when ripgrep's engine was linked in (measured +1.59 MB, the size
# of ripgrep's own release build) so that search needs nothing installed. A ceiling, not a target.
MAX_BINARY_BYTES=11010048
MAX_FIRST_FRAME_MS=200
MAX_IDLE_CPU_MS=50         # CPU the process may use in 6 idle seconds
MAX_RSS_KB=153600          # 150 MiB with one shell

[ -x "$BIN" ] || { echo "budget: $BIN is not built" >&2; exit 2; }
work=$(mktemp -d "${BUDGET_TMP:-${TMPDIR:-/tmp}}/tinyeditor-budget.XXXXXX")
trap 'rm -rf "$work"' EXIT
mkdir -p "$work/repo" "$work/home"
(
    cd "$work/repo"
    git init -q -b main .
    git config user.name budget && git config user.email budget@example.invalid
    git config commit.gpgsign false
    echo one > file.txt && git add . && git commit -qm base
    echo two >> file.txt
)

# CPU time of a process in milliseconds, from ps's [[hh:]mm:]ss.cc.
cpu_ms() {
    ps -o cputime= -p "$1" | awk -F: '{ s = 0; for (i = 1; i <= NF; i++) s = s * 60 + $i; printf "%d", s * 1000 }'
}

TINYEDITOR_HOME="$work/home" TINYEDITOR_TIMING=1 "$BIN" --trust "$work/repo" 2>"$work/log" &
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
# Clean up the isolated scratch pty-daemon started inside $work/home
for c in $daemon_children; do
    if kill -0 "$c" 2>/dev/null; then
        kill "$c" 2>/dev/null || :
    fi
done
exit "$failed"
