#!/bin/sh
# Build (if missing or out of date) and launch tinyeditor.
#
# Usage:
#   ./start.sh                          # Open current folder (or Welcome if launched from Finder)
#   ./start.sh --welcome                # Open the Welcome Home screen
#   ./start.sh [PATH]                   # Open a folder, file, or .code-workspace
#   ./start.sh --trust [FOLDER]         # Open and trust FOLDER (enables tasks, LSP & git hooks)
#   ./start.sh -r [PATH]                # Reuse the most recently active tinyeditor window
#   ./start.sh --dev [ARGS...]          # Build & run debug profile (fast incremental compile)
#   ./start.sh --rebuild [ARGS...]      # Force a fresh build before launching
#   ./start.sh --no-build [ARGS...]     # Skip source staleness check and run existing binary
#   ./start.sh -d | --detach [ARGS...]  # Detach GUI window in the background and return prompt
set -eu

ROOT_DIR=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
PROFILE="release"
FORCE_BUILD=0
SKIP_BUILD=0
DETACH=0

# Parse wrapper-only flags before forwarding all remaining flags/paths to tinyeditor.
pass_args=""
while [ "$#" -gt 0 ]; do
    case "$1" in
        --dev|--debug)
            PROFILE="debug"
            shift
            ;;
        --rebuild|--build)
            FORCE_BUILD=1
            shift
            ;;
        --no-build)
            SKIP_BUILD=1
            shift
            ;;
        -d|--detach|--bg)
            DETACH=1
            shift
            ;;
        --)
            shift
            break
            ;;
        *)
            break
            ;;
    esac
done
unset pass_args

BIN="$ROOT_DIR/target/$PROFILE/tinyeditor"

needs_build() {
    [ "$FORCE_BUILD" -eq 1 ] && return 0
    [ ! -x "$BIN" ] && return 0
    [ "$SKIP_BUILD" -eq 1 ] && return 1
    if [ "$ROOT_DIR/Cargo.toml" -nt "$BIN" ] || [ "$ROOT_DIR/Cargo.lock" -nt "$BIN" ]; then
        return 0
    fi
    stale=$(find "$ROOT_DIR/crates" \
        \( -name '*.rs' -o -name 'Cargo.toml' -o -name '*.toml' \) \
        -newer "$BIN" -print -quit 2>/dev/null || true)
    [ -n "$stale" ]
}

build_editor() {
    echo "tinyeditor: building ($PROFILE)..." >&2
    (
        cd "$ROOT_DIR"
        SLOT_SCRIPT="$ROOT_DIR/../packages/octocode-native/scripts/build-slot.cjs"
        if [ "$PROFILE" = "release" ]; then
            set -- cargo build --release -p tiny-app
        else
            set -- cargo build -p tiny-app
        fi
        if [ -f "$SLOT_SCRIPT" ] && command -v node >/dev/null 2>&1; then
            OCTOCODE_LANE="${OCTOCODE_LANE:-start}" node "$SLOT_SCRIPT" -- "$@"
        else
            "$@"
        fi
    )
}

if needs_build; then
    build_editor
fi

if [ "$DETACH" -eq 1 ]; then
    nohup "$BIN" "$@" >/dev/null 2>&1 &
    exit 0
fi

exec "$BIN" "$@"
