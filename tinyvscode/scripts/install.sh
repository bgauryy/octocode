#!/bin/sh
# Install a published tinyeditor build from GitHub Releases.
#
# macOS: Tinyeditor.app in /Applications when that directory is writable, otherwise
# ~/Applications, plus ~/.local/bin/tinyeditor.
# Linux: ~/.local/tinyeditor and ~/.local/bin/tinyeditor, plus a desktop file.
# Windows zip files are downloaded from the release page; this script does not install them.
#
# Defaults match releases cut from the octocode monorepo. Override with
# TINYEDITOR_REPO (owner/name) and TINYEDITOR_TAG_PREFIX (use "v" for a standalone repo).
# TINYEDITOR_VERSION selects the tag; the default matches workspace.package.version.
#
# scripts/install.sh --print-url   print the asset URL and exit
set -eu

VERSION_DEFAULT=0.1.0
REPO="${TINYEDITOR_REPO:-bgauryy/octocode}"
PREFIX="${TINYEDITOR_TAG_PREFIX:-tinyeditor-v}"
VERSION="${TINYEDITOR_VERSION:-$VERSION_DEFAULT}"
TAG="${PREFIX}${VERSION}"

os="${TINYEDITOR_OS:-$(uname -s)}"
arch="${TINYEDITOR_ARCH:-$(uname -m)}"
asset=""
case "$os-$arch" in
  Darwin-arm64) asset="Tinyeditor-aarch64-apple-darwin.dmg" ;;
  Darwin-x86_64) asset="Tinyeditor-x86_64-apple-darwin.dmg" ;;
  Linux-x86_64) asset="tinyeditor-x86_64-unknown-linux-gnu.tar.gz" ;;
  Linux-aarch64|Linux-arm64) asset="tinyeditor-aarch64-unknown-linux-gnu.tar.gz" ;;
  *)
    printf 'No installer for %s %s.\n' "$os" "$arch" >&2
    printf 'Windows files on the release are tinyeditor-x86_64-pc-windows-msvc.zip and tinyeditor-aarch64-pc-windows-msvc.zip.\n' >&2
    exit 1
    ;;
esac

url="https://github.com/${REPO}/releases/download/${TAG}/${asset}"
if [ "${1:-}" = "--print-url" ]; then
  printf '%s\n' "$url"
  exit 0
fi

if ! command -v curl >/dev/null 2>&1; then
  printf 'curl is required to download %s\n' "$url" >&2
  exit 1
fi

tmp=$(mktemp -d)
cleanup() { rm -rf "$tmp"; }
trap cleanup EXIT

printf 'Downloading %s\n' "$url"
curl -fL "$url" -o "$tmp/asset"

case "$os" in
  Darwin)
    hdiutil attach -quiet -nobrowse -mountpoint "$tmp/mnt" "$tmp/asset"
    if [ -w /Applications ]; then
      dest="/Applications"
    else
      dest="$HOME/Applications"
      mkdir -p "$dest"
    fi
    rm -rf "$dest/Tinyeditor.app"
    cp -R "$tmp/mnt/Tinyeditor.app" "$dest/Tinyeditor.app"
    hdiutil detach -quiet "$tmp/mnt"
    mkdir -p "$HOME/.local/bin"
    ln -sfn "$dest/Tinyeditor.app/Contents/MacOS/tinyeditor" "$HOME/.local/bin/tinyeditor"
    printf 'Installed %s/Tinyeditor.app\n' "$dest"
    printf 'Command: %s/.local/bin/tinyeditor\n' "$HOME"
    ;;
  Linux)
    mkdir -p "$HOME/.local"
    rm -rf "$HOME/.local/tinyeditor"
    tar -xzf "$tmp/asset" -C "$HOME/.local"
    mkdir -p "$HOME/.local/bin" "$HOME/.local/share/applications"
    ln -sfn "$HOME/.local/tinyeditor/bin/tinyeditor" "$HOME/.local/bin/tinyeditor"
    sed "s|^Exec=tinyeditor|Exec=$HOME/.local/tinyeditor/bin/tinyeditor|" \
      "$HOME/.local/tinyeditor/share/applications/tinyeditor.desktop" \
      > "$HOME/.local/share/applications/tinyeditor.desktop"
    printf 'Installed %s/.local/tinyeditor\n' "$HOME"
    printf 'Command: %s/.local/bin/tinyeditor\n' "$HOME"
    ;;
esac

case ":$PATH:" in
  *":$HOME/.local/bin:"*) ;;
  *) printf 'Add %s/.local/bin to PATH to run tinyeditor from a shell.\n' "$HOME" ;;
esac
