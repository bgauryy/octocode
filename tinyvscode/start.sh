#!/bin/sh
# Launch an already-built tinyeditor binary (run ./build.sh first to compile).
#
# Usage:
#   ./start.sh                          # Open current folder (or Welcome if launched from Finder)
#   ./start.sh --welcome                # Open the Welcome Home screen
#   ./start.sh [PATH]                   # Open a folder, file, or .code-workspace
#   ./start.sh --trust [FOLDER]         # Open and trust FOLDER (enables tasks, LSP & git hooks)
#   ./start.sh -r [PATH]                # Reuse the most recently active tinyeditor window
#   ./start.sh --dev [ARGS...]          # Launch target/debug/tinyeditor instead of release
#   ./start.sh --build [ARGS...]        # Run ./build.sh first, then launch
#   ./start.sh -d | --detach [ARGS...]  # Detach GUI window in the background and return prompt
set -eu

ROOT_DIR=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
PROFILE="release"
RUN_BUILD=0
DETACH=0

usage() {
    cat <<'EOF'
Usage: ./start.sh [WRAPPER_OPTIONS] [--] [TINYEDITOR_ARGS...]

Wrapper options (must precede tinyeditor arguments):
  --dev, --debug       Launch debug binary (target/debug/tinyeditor) instead of release
  --build, --rebuild   Run ./build.sh for the selected profile before launching
  -d, --detach, --bg   Start detached in the background and return the shell prompt
  --help-start         Show this wrapper help

Common tinyeditor arguments:
  [FOLDER|FILE]        Open folder, file, or .code-workspace
  --trust [FOLDER]     Open and trust folder (shells, tasks, language servers)
  --welcome            Open Welcome screen
  -r [PATH]            Open in active tinyeditor window
  --headless [FOLDER]  Run headless MCP workspace server (no GUI)
  --mcp [FOLDER]       Run stdio MCP server for coding agents
EOF
}

while [ "$#" -gt 0 ]; do
    case "$1" in
        --dev|--debug)
            PROFILE="debug"
            shift
            ;;
        --build|--rebuild)
            RUN_BUILD=1
            shift
            ;;
        -d|--detach|--bg)
            DETACH=1
            shift
            ;;
        --help-start)
            usage
            exit 0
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

if [ "$RUN_BUILD" -eq 1 ]; then
    if [ "$PROFILE" = "debug" ]; then
        "$ROOT_DIR/build.sh" --dev
    else
        "$ROOT_DIR/build.sh"
    fi
fi

BIN="$ROOT_DIR/target/$PROFILE/tinyeditor"
if [ ! -x "$BIN" ]; then
    if [ "$PROFILE" = "debug" ]; then
        printf 'tinyeditor: %s is not built. Run ./build.sh --dev first (or ./start.sh --dev --build).\n' "$BIN" >&2
    else
        printf 'tinyeditor: %s is not built. Run ./build.sh first (or ./start.sh --build).\n' "$BIN" >&2
    fi
    exit 1
fi

if [ "$DETACH" -eq 1 ]; then
    nohup "$BIN" "$@" >/dev/null 2>&1 &
    exit 0
fi

exec "$BIN" "$@"
