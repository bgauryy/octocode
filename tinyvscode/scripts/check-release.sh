#!/usr/bin/env bash
# Check that the release scripts, docs, and workflows name the same six assets
# and the same workspace version.
#
# scripts/check-release.sh           static checks
# scripts/check-release.sh --smoke   also package stand-in binaries on macOS
set -euo pipefail

ROOT=$(CDPATH= cd -- "$(dirname "$0")/.." && pwd)
# shellcheck source=release-lib.sh
source "$ROOT/scripts/release-lib.sh"
cd "$ROOT"

fail=0
say() { printf 'check-release: %s\n' "$1" >&2; }

version=$(release_version "$ROOT")
if [ -z "$version" ]; then
  say "Cargo.toml has no workspace.package.version"
  fail=1
else
  install_version=$(awk -F= '/^VERSION_DEFAULT=/{ print $2; exit }' scripts/install.sh)
  if [ "$install_version" != "$version" ]; then
    say "scripts/install.sh VERSION_DEFAULT=$install_version, Cargo.toml version=$version"
    fail=1
  fi
fi

[ -f LICENSE ] || { say "LICENSE is missing"; fail=1; }
for license in LICENSE-Hack.txt LICENSE-Inter.txt LICENSE-codicons.txt LICENSE-providers.txt; do
  [ -f "crates/tiny-app/assets/fonts/$license" ] || { say "missing font license $license"; fail=1; }
done

grep -q 'CFBundleInfoDictionaryVersion' scripts/macos/Info.plist || {
  say "Info.plist lost CFBundleInfoDictionaryVersion"
  fail=1
}
grep -q '@VERSION@' scripts/macos/Info.plist || {
  say "Info.plist is missing the @VERSION@ placeholder"
  fail=1
}

needles=(
  scripts/install.sh
  scripts/release-lib.sh
  docs/RELEASING.md
)
if [ -d "$ROOT/../packages/octocode-native" ]; then
  needles+=("../.github/workflows/tinyeditor-release.yml")
else
  needles+=(".github/workflows/release.yml")
fi
while IFS= read -r target; do
  name=$(release_artifact_name "$target")
  for file in "${needles[@]}"; do
    if [ ! -f "$file" ] || ! grep -q -F -- "$name" "$file"; then
      say "$file does not name $name"
      fail=1
    fi
  done
  case "$name" in
    *.zip)
      if ! grep -q -F -- "$name" scripts/bundle-windows.ps1; then
        say "scripts/bundle-windows.ps1 does not name $name"
        fail=1
      fi
      ;;
  esac
done < <(release_targets)

url=$(TINYEDITOR_OS=Darwin TINYEDITOR_ARCH=arm64 sh scripts/install.sh --print-url)
expected="https://github.com/bgauryy/octocode/releases/download/tinyeditor-v${version}/Tinyeditor-aarch64-apple-darwin.dmg"
if [ "$url" != "$expected" ]; then
  say "install.sh printed $url"
  fail=1
fi

for script in scripts/release-lib.sh scripts/bundle-mac scripts/bundle-linux scripts/install.sh scripts/check-release.sh; do
  bash -n "$script" || { say "bash -n failed for $script"; fail=1; }
done

if [ "${1:-}" = "--smoke" ]; then
  if [ "$(uname -s)" != "Darwin" ]; then
    say "--smoke runs on macOS"
    fail=1
  else
    smoke="$ROOT/../.octocode/tmp/tinyeditor-release-smoke"
    rm -rf "$smoke"
    mkdir -p "$smoke"
    mount="$smoke/mnt"
    mkdir -p "$mount"
    trap 'if [ -d "$mount" ]; then hdiutil detach -quiet "$mount" 2>/dev/null || true; fi; rm -rf "$smoke"' EXIT
    TINYEDITOR_BIN=/usr/bin/true TINYEDITOR_DIST="$smoke/mac" scripts/bundle-mac aarch64-apple-darwin >/dev/null
    TINYEDITOR_BIN=/usr/bin/true TINYEDITOR_DIST="$smoke/linux" scripts/bundle-linux x86_64-unknown-linux-gnu >/dev/null
    dmg="$smoke/mac/Tinyeditor-aarch64-apple-darwin.dmg"
    archive="$smoke/linux/tinyeditor-x86_64-unknown-linux-gnu.tar.gz"
    [ -f "$dmg" ] || { say "smoke DMG missing"; fail=1; }
    [ -f "$archive" ] || { say "smoke tar.gz missing"; fail=1; }
    listing=$(tar -tzf "$archive")
    for entry in \
      tinyeditor/bin/tinyeditor \
      tinyeditor/share/applications/tinyeditor.desktop \
      tinyeditor/share/licenses/tinyeditor/LICENSE \
      tinyeditor/share/licenses/tinyeditor/fonts/LICENSE-Hack.txt \
      tinyeditor/share/licenses/tinyeditor/fonts/LICENSE-Inter.txt \
      tinyeditor/share/licenses/tinyeditor/fonts/LICENSE-codicons.txt \
      tinyeditor/share/licenses/tinyeditor/fonts/LICENSE-providers.txt
    do
      printf '%s\n' "$listing" | grep -q -F -- "$entry" || { say "tar missing $entry"; fail=1; }
    done
    hdiutil attach -quiet -nobrowse -mountpoint "$mount" "$dmg"
    for entry in \
      Tinyeditor.app/Contents/MacOS/tinyeditor \
      Tinyeditor.app/Contents/Info.plist \
      Tinyeditor.app/Contents/Resources/LICENSE \
      Tinyeditor.app/Contents/Resources/fonts/LICENSE-Inter.txt \
      Tinyeditor.app/Contents/Resources/fonts/LICENSE-providers.txt
    do
      [ -e "$mount/$entry" ] || { say "dmg missing $entry"; fail=1; }
    done
    grep -q "<key>CFBundleInfoDictionaryVersion</key>" "$mount/Tinyeditor.app/Contents/Info.plist"
    grep -q "CFBundleShortVersionString" "$mount/Tinyeditor.app/Contents/Info.plist"
    grep -q "<string>$version</string>" "$mount/Tinyeditor.app/Contents/Info.plist" || {
      say "Info.plist version is not $version"
      fail=1
    }
    hdiutil detach -quiet "$mount"
  fi
fi

if [ "$fail" -ne 0 ]; then
  exit 1
fi
printf 'check-release: version %s, six assets, scripts parse\n' "$version"
