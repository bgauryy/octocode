#!/usr/bin/env bash
# Shared layout for tinyeditor release bundles. Sourced by the bundle scripts.
set -euo pipefail

# workspace.package.version from the tinyeditor Cargo.toml.
release_version() {
  local manifest="$1/Cargo.toml"
  awk '
    $0 == "[workspace.package]" { in_pkg = 1; next }
    in_pkg && /^\[/ { exit }
    in_pkg && $1 == "version" {
      gsub(/"/, "", $3)
      print $3
      exit
    }
  ' "$manifest"
}

# Every target the release workflow builds, one per line.
release_targets() {
  printf '%s\n' \
    aarch64-apple-darwin \
    x86_64-apple-darwin \
    x86_64-unknown-linux-gnu \
    aarch64-unknown-linux-gnu \
    x86_64-pc-windows-msvc \
    aarch64-pc-windows-msvc
}

# Published file name for a rustc target triple.
release_artifact_name() {
  case "$1" in
    aarch64-apple-darwin) printf '%s\n' "Tinyeditor-aarch64-apple-darwin.dmg" ;;
    x86_64-apple-darwin) printf '%s\n' "Tinyeditor-x86_64-apple-darwin.dmg" ;;
    x86_64-unknown-linux-gnu) printf '%s\n' "tinyeditor-x86_64-unknown-linux-gnu.tar.gz" ;;
    aarch64-unknown-linux-gnu) printf '%s\n' "tinyeditor-aarch64-unknown-linux-gnu.tar.gz" ;;
    x86_64-pc-windows-msvc) printf '%s\n' "tinyeditor-x86_64-pc-windows-msvc.zip" ;;
    aarch64-pc-windows-msvc) printf '%s\n' "tinyeditor-aarch64-pc-windows-msvc.zip" ;;
    *)
      printf 'Unknown release target: %s\n' "$1" >&2
      return 1
      ;;
  esac
}

# cargo build --release for target, unless TINYEDITOR_BIN is already a file.
# Inside the octocode monorepo the build goes through the shared build slot.
release_build() {
  local root="$1" target="$2"
  if [ -n "${TINYEDITOR_BIN:-}" ]; then
    [ -f "$TINYEDITOR_BIN" ] || {
      printf 'TINYEDITOR_BIN is not a file: %s\n' "$TINYEDITOR_BIN" >&2
      return 1
    }
    return 0
  fi
  local wrapper="$root/../packages/octocode-native/scripts/build-slot.cjs"
  (
    cd "$root"
    if [ -z "${CI:-}" ] && [ -f "$wrapper" ]; then
      OCTOCODE_LANE="${OCTOCODE_LANE:-tinyeditor-release}" \
        node "$wrapper" -- cargo build --release --locked -p tiny-app --target "$target"
    else
      cargo build --release --locked -p tiny-app --target "$target"
    fi
  )
}

# Path of the binary release_build produced, or TINYEDITOR_BIN when set.
release_built_bin() {
  local root="$1" target="$2"
  if [ -n "${TINYEDITOR_BIN:-}" ]; then
    printf '%s\n' "$TINYEDITOR_BIN"
    return 0
  fi
  local name="tinyeditor"
  case "$target" in
    *windows*) name="tinyeditor.exe" ;;
  esac
  printf '%s\n' "$root/target/$target/release/$name"
}

# Copy the MIT license and the embedded-font licenses next to a shipped binary.
release_stage_licenses() {
  local dest="$1" root="$2"
  mkdir -p "$dest/fonts"
  cp "$root/LICENSE" "$dest/LICENSE"
  cp "$root/crates/tiny-app/assets/fonts/LICENSE-Hack.txt" "$dest/fonts/LICENSE-Hack.txt"
  cp "$root/crates/tiny-app/assets/fonts/LICENSE-Inter.txt" "$dest/fonts/LICENSE-Inter.txt"
  cp "$root/crates/tiny-app/assets/fonts/LICENSE-codicons.txt" "$dest/fonts/LICENSE-codicons.txt"
  cp "$root/crates/tiny-app/assets/fonts/LICENSE-providers.txt" "$dest/fonts/LICENSE-providers.txt"
}
