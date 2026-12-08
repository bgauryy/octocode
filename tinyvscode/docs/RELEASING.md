# Release tinyeditor

GitHub Releases on [bgauryy/octocode](https://github.com/bgauryy/octocode) hold one file per desktop. The monorepo workflow is `.github/workflows/tinyeditor-release.yml`, and it runs on the tag `tinyeditor-v0.1.0`. A standalone repository uses `tinyvscode/.github/workflows/release.yml` and tags `v*`; set `TINYEDITOR_REPO` and `TINYEDITOR_TAG_PREFIX=v` in `scripts/install.sh` before that first tag.

This page is the install and publish guide. It renders on GitHub with the rest of `docs/`. Homebrew, winget, Snap, and Flatpak are later links to the same files. Source builds use [Build and run](../README.md#build-and-run).

`git` must be on `PATH`. Web, image, SVG, and PDF tabs use the system web view on macOS (WKWebView) and Windows (WebView2). The Linux build includes the editor, Git, terminals, search, language servers, plugins, and MCP.

## Release files

| Runner | File | Machine |
|---|---|---|
| `macos-15` | `Tinyeditor-aarch64-apple-darwin.dmg` | macOS Apple silicon |
| `macos-15-intel` | `Tinyeditor-x86_64-apple-darwin.dmg` | macOS Intel |
| `ubuntu-24.04` | `tinyeditor-x86_64-unknown-linux-gnu.tar.gz` | Linux x86_64 |
| `ubuntu-24.04-arm` | `tinyeditor-aarch64-unknown-linux-gnu.tar.gz` | Linux aarch64 |
| `windows-2022` | `tinyeditor-x86_64-pc-windows-msvc.zip` | Windows x86_64 |
| `windows-11-arm` | `tinyeditor-aarch64-pc-windows-msvc.zip` | Windows arm64 |

Each file includes the `MIT` license and the Hack, Inter, Codicons and LobeHub icon licenses. The fonts themselves are compiled into the binary. Those notices ship beside the binary because the font licenses require them to travel with the app.

## Install a published build

From a checkout of this repository, after the tag `tinyeditor-v0.1.0` exists:

```bash
sh scripts/install.sh
```

From anywhere, after `scripts/install.sh` is on the default branch:

```bash
curl -fsSL https://raw.githubusercontent.com/bgauryy/octocode/main/tinyvscode/scripts/install.sh | sh
```

The script selects the file from `uname`. Override the release with `TINYEDITOR_VERSION`, `TINYEDITOR_REPO` (`owner/name`), and `TINYEDITOR_TAG_PREFIX` (`tinyeditor-v` here, `v` on a standalone repository).

Print the download URL without installing:

```bash
sh scripts/install.sh --print-url
```

### macOS

The script installs `Tinyeditor.app` into `/Applications` when that directory is writable, and into `~/Applications` otherwise. It links `~/.local/bin/tinyeditor` at the binary inside the app, so `tinyeditor --mcp` uses the same build as the window.

The bundle's minimum system version is macOS 12. A Developer ID signature and notarization are applied when the macOS secrets below are set. An ad-hoc signed app opens from the Finder context menu the first time.

### Linux

The script unpacks `~/.local/tinyeditor` and links `~/.local/bin/tinyeditor`. It writes a desktop file to `~/.local/share/applications/tinyeditor.desktop`.

The binary links the system OpenGL, Wayland, and X11 libraries. When the dynamic linker names a missing library, install that package from the distribution.

### Windows

Download `tinyeditor-x86_64-pc-windows-msvc.zip` or `tinyeditor-aarch64-pc-windows-msvc.zip` from the release, extract it, and run `tinyeditor.exe`. Web tabs need the WebView2 runtime, which Windows 11 includes. An Authenticode signature is applied when `WINDOWS_CERTIFICATE_THUMBPRINT` is set for the release build.

## Publish the tag

The tag matches `[workspace.package] version` in `Cargo.toml`. For `0.1.0` the tag is `tinyeditor-v0.1.0`. `scripts/install.sh` keeps `VERSION_DEFAULT` equal to that version.

1. Run `bash scripts/check-release.sh` from `tinyvscode/`.
2. Push the tag `tinyeditor-v0.1.0` on `bgauryy/octocode`.
3. Wait until the **tinyeditor release** workflow is green.
4. Open the GitHub Release for that tag and confirm the six files in the table above are attached.

The release is ready when each file is on the release page and `sh scripts/install.sh --print-url` prints a URL under that tag.

Optional macOS secrets: `MACOS_CODESIGN_IDENTITY`, `APPLE_NOTARIZATION_KEY`, `APPLE_NOTARIZATION_KEY_ID`, `APPLE_NOTARIZATION_ISSUER_ID`.

Optional Windows secret: `WINDOWS_CERTIFICATE_THUMBPRINT`.

## Build one file locally

From `tinyvscode/`, with Rust 1.95 or newer:

```bash
scripts/bundle-mac aarch64-apple-darwin
scripts/bundle-linux x86_64-unknown-linux-gnu
pwsh scripts/bundle-windows.ps1 -Target x86_64-pc-windows-msvc
```

`scripts/bundle-mac` runs on macOS and writes `dist/Tinyeditor-<target>.dmg`. `scripts/bundle-linux` writes `dist/tinyeditor-<target>.tar.gz`. `scripts/bundle-windows.ps1` runs on Windows and writes `dist/tinyeditor-<target>.zip`. Pass a target triple from the table above to build a specific file. `TINYEDITOR_BIN` packages an existing binary and skips `cargo`.

Inside the octocode checkout, `cargo` goes through the build slot with `OCTOCODE_LANE=tinyeditor-release`. Set `CI=true` to call `cargo` directly.

Linux build machines need `pkg-config`, `libxkbcommon-dev`, `libwayland-dev`, `libx11-dev`, `libxcb1-dev`, `libegl1-mesa-dev`, and `libgl1-mesa-dev`. The workflow installs those packages before `scripts/bundle-linux`.

### What each bundle contains

- macOS: `Tinyeditor.app` with `Contents/MacOS/tinyeditor`, `Info.plist` (bundle id `dev.tinyeditor.Tinyeditor`, minimum macOS 12), the `MIT` license, and the font and icon licenses, inside a disk image that also links to `/Applications`.
- Linux: `tinyeditor/bin/tinyeditor`, `tinyeditor/share/applications/tinyeditor.desktop`, and the same licenses.
- Windows: `tinyeditor.exe` and the same licenses.
