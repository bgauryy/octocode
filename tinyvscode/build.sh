#!/bin/sh
# Build the tinyeditor binary (and optional macOS app bundle).
#
# Usage:
#   ./build.sh                  # Build optimized release binary (target/release/tinyeditor)
#   ./build.sh --dev            # Build incremental debug binary (target/debug/tinyeditor)
#   ./build.sh --locked         # Require Cargo.lock to remain unchanged
#   ./build.sh --if-needed      # Skip cargo if target/<profile>/tinyeditor is newer than sources
#   ./build.sh --app            # Build release binary and package dist/Tinyeditor.app + .dmg (macOS)
#   ./build.sh --print-bin      # Print output binary path and exit
set -eu

ROOT_DIR=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
PROFILE="release"
LOCKED=0
IF_NEEDED=0
BUNDLE_APP=0
PRINT_BIN=0

usage() {
    cat <<'EOF'
Usage: ./build.sh [OPTIONS]

Options:
  --dev, --debug   Build debug profile (target/debug/tinyeditor) instead of release
  --locked         Pass --locked to cargo build
  --if-needed      Skip build when target binary is newer than Cargo.toml, Cargo.lock, and crates/
  --app            Also package dist/Tinyeditor.app and DMG via scripts/bundle-mac (macOS, release)
  --print-bin      Print the target binary path for the selected profile and exit
  -h, --help       Show this help
EOF
}

while [ "$#" -gt 0 ]; do
    case "$1" in
        --dev|--debug)
            PROFILE="debug"
            shift
            ;;
        --locked)
            LOCKED=1
            shift
            ;;
        --if-needed)
            IF_NEEDED=1
            shift
            ;;
        --app)
            BUNDLE_APP=1
            shift
            ;;
        --print-bin)
            PRINT_BIN=1
            shift
            ;;
        -h|--help)
            usage
            exit 0
            ;;
        *)
            printf 'build.sh: unknown option: %s\n' "$1" >&2
            usage >&2
            exit 2
            ;;
    esac
done

if [ "$BUNDLE_APP" -eq 1 ] && [ "$PROFILE" != "release" ]; then
    printf 'build.sh: --app requires the release profile (remove --dev)\n' >&2
    exit 2
fi

BIN="$ROOT_DIR/target/$PROFILE/tinyeditor"
if [ "$PRINT_BIN" -eq 1 ]; then
    printf '%s\n' "$BIN"
    exit 0
fi

is_up_to_date() {
    [ -x "$BIN" ] || return 1
    if [ "$ROOT_DIR/Cargo.toml" -nt "$BIN" ] || [ "$ROOT_DIR/Cargo.lock" -nt "$BIN" ]; then
        return 1
    fi
    stale=$(find "$ROOT_DIR/crates" \
        \( -name '*.rs' -o -name 'Cargo.toml' -o -name '*.toml' \) \
        -newer "$BIN" -print -quit 2>/dev/null || true)
    [ -z "$stale" ]
}

if [ "$IF_NEEDED" -eq 1 ] && is_up_to_date; then
    printf 'tinyeditor: up to date (%s)\n' "$BIN" >&2
else
    printf 'tinyeditor: building (%s)...\n' "$PROFILE" >&2
    (
        cd "$ROOT_DIR"
        set -- cargo build -p tiny-app
        if [ "$PROFILE" = "release" ]; then
            set -- "$@" --release
        fi
        if [ "$LOCKED" -eq 1 ]; then
            set -- "$@" --locked
        fi
        SLOT_SCRIPT="$ROOT_DIR/../packages/octocode-native/scripts/build-slot.cjs"
        if [ -f "$SLOT_SCRIPT" ] && command -v node >/dev/null 2>&1; then
            OCTOCODE_LANE="${OCTOCODE_LANE:-tinyeditor-build}" node "$SLOT_SCRIPT" -- "$@"
        else
            "$@"
        fi
    )
    bytes=$(wc -c <"$BIN" | tr -d ' ')
    printf 'tinyeditor: built %s (%s bytes)\n' "$BIN" "$bytes" >&2
fi

if [ "$BUNDLE_APP" -eq 1 ]; then
    TINYEDITOR_BIN="$BIN" "$ROOT_DIR/scripts/bundle-mac"
fi
