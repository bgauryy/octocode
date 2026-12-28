# Publishing the native platform packages

The private `@octocodeai/octocode-native` workspace builds eight public npm packages.
Each `@octocodeai/octocode-native-<platform>` contains one executable and declares no npm
command. The `@octocodeai/octocode-mcp` launcher pins all eight packages in
`optionalDependencies` and starts the matching executable. That binary handles CLI commands
and runs the stdio MCP server when started with `mcp` or with piped input and no arguments.
The internal Rust crates stay private.

The root Yarn workspace includes `packages/octocode-native/npm/*`. This lets a clean
`yarn install --immutable` resolve unpublished platform packages at the exact launcher
version without local resolution overrides. Consumers of the packed launcher use its
exact npm pins. Verify the packed packages outside the workspace before promotion.

## Platforms

| Suffix | Rust target |
|---|---|
| `darwin-arm64` | `aarch64-apple-darwin` |
| `darwin-x64` | `x86_64-apple-darwin` |
| `linux-arm64-gnu` | `aarch64-unknown-linux-gnu` |
| `linux-arm64-musl` | `aarch64-unknown-linux-musl` |
| `linux-x64-gnu` | `x86_64-unknown-linux-gnu` |
| `linux-x64-musl` | `x86_64-unknown-linux-musl` |
| `win32-arm64-msvc` | `aarch64-pc-windows-msvc` |
| `win32-x64-msvc` | `x86_64-pc-windows-msvc` |

`PLATFORMS` in [bin/platform.cjs](../bin/platform.cjs) owns this list. When a platform changes, run
`node scripts/platform-packages.cjs` from `packages/octocode-native`. It generates the platform
manifests, their READMEs and the launcher's exact optional dependency pins. The native script tests
run the generator with `--check`.

## Build

Run these commands at the repository root. The full matrix needs a Mac with the Apple SDK,
the eight Rust targets above, Zig with cargo-zigbuild for Linux and cargo-xwin for Windows.
Check the pinned versions with `node skills-dev/octocode-dev/scripts/dev.mjs rust:tools`.
Leave `RUSTFLAGS` and `CARGO_ENCODED_RUSTFLAGS` unset so they cannot override the release flags.

| Goal | Command |
|---|---|
| Develop on this machine | `yarn workspace @octocodeai/octocode-native build:dev` |
| Build an optimized host binary | `yarn workspace @octocodeai/octocode-native build` |
| Build one release target | `yarn workspace @octocodeai/octocode-native build:target darwin-arm64` |
| Type-check a cross target without linking or staging it | `yarn workspace @octocodeai/octocode-native check:target win32-x64-msvc` |
| Rebuild all native releases, clearing staged binaries first | `yarn workspace @octocodeai/octocode-native build:all` |

Each target uses one locked Cargo build. The script replaces `npm/<platform>/octocode-mcp`
(`.exe` on Windows) atomically and runs the host binary after staging it. A later `build:dev`
replaces the host release with a debug binary, even when `--version` stays the same.
Run all development gates **before** the final release build.

For a partial retry, pass one `--target <platform>` per target to
`node packages/octocode-native/scripts/build-native.cjs --release`. Use `--check --all` to
type-check every target. The summary lists each result and the first error for each failure.
A failed job does not cancel the others. `--jobs N` controls concurrency within the machine's
[build slots](../../../skills-dev/octocode-dev/docs/RUST_BUILDS.md). Windows jobs also share
one lock because cargo-xwin rewrites its cache. The full `--all` release build removes each
`target/platforms/<platform>/` directory after staging. Targeted builds retain it.

### Optional grammars

The [standard build](engine/SUPPORTED_LANGUAGES_AND_FEATURES.md#grammar-features) includes TypeScript, TSX, JavaScript, Python, Go, Rust, Java, C and Assembly, plus CSS and SCSS for compact views. C++, C#, CUDA, Scala, Bash, PHP, Kotlin, PowerShell and the SQL graph provider are opt-in. To restore the earlier standard set, add C++ and C#. For the complete inventory, use `--all-grammars`.

Run these examples separately at the repository root. Each stages a custom executable for the host.

```sh
# Add two parsers to the standard set.
node packages/octocode-native/scripts/build-native.cjs --release --grammar cpp --grammar c-sharp
# Include every grammar.
node packages/octocode-native/scripts/build-native.cjs --release --all-grammars
# Choose exactly Rust and Python.
node packages/octocode-native/scripts/build-native.cjs --release --no-default-grammars --grammar rust --grammar python
# Omit every Tree-sitter language. The shared runtime and text tools remain.
node packages/octocode-native/scripts/build-native.cjs --release --no-default-grammars
```

Repeat `--grammar NAME` for each language. Accepted names are `typescript`, `tsx`, `javascript`, `python`, `go`, `rust`, `java`, `c`, `asm`, `css`, `scss`, `cpp`, `c-sharp`, `cuda`, `scala`, `bash`, `php`, `kotlin`, `powershell` and `sql`. The names map to the CLI crate’s `tree-sitter-<name>` [Cargo features](https://doc.rust-lang.org/cargo/reference/features.html). The CLI starts with its defaults disabled when the wrapper passes `--no-default-features`. The all-grammars option is exclusive. Selection works with explicit targets and PGO. Development and test builds enable all parsers.

Use `schema --view full --json` on the staged executable to check `grammarCapabilities`. TSX reports `typescriptreact`, C# reports `csharp`, and compact-only CSS and SCSS are outside this list. The standard inventory also includes one graph-only provider for Vue and Svelte scripts. Its `languageId` is null, and it provides neither structural search nor syntax trees. Selection happens at build time. Installing an LSP server cannot add structural matching to the executable.

Custom builds replace the staged executable in `npm/<platform>`. Keep them separate from public tarballs. Rebuild the standard set in the release checkout before packing. Verify the exact search grammar inventory on each runnable target and exercise compact CSS and SCSS reads separately.

### Compatibility requirements

| Target | What to verify |
|---|---|
| macOS | Release deployment target 11.0 (`MACOS_FLOOR`). Test on Apple Silicon and Intel. |
| Linux glibc | Cross-linked binaries require at most glibc 2.28 (`GLIBC_FLOOR`). Check with `llvm-readelf -V` and run on AlmaLinux 8 as well as the target distribution. Native Linux builds use the host glibc. |
| Linux musl | Static linking. Test each architecture in `node:24-alpine`. |
| Windows | Static MSVC runtime (`+crt-static`). Test on each CPU without a separate Visual C++ Redistributable. |

All targets use mimalloc, including Tree-sitter's C allocations. Release flags remap the home,
Cargo home and repository paths in Rust, and in C and C++ on macOS, Linux and cargo-xwin builds.
Check the final executables for local paths in both narrow and wide strings.

## Version

The Rust workspace, platform manifests and launcher must share one version. Bump before building,
run the platform generator and confirm the launcher pins each native package exactly. The
`+<hex>` suffix in `--version` identifies the tool contract. It does not identify a Git commit
or prove a release profile.

## Preflight

Use a release checkout with the intended sources and no concurrent edits. At the repository root,
run each command only after the preceding one succeeds.

```sh
dev() { node skills-dev/octocode-dev/scripts/dev.mjs "$@"; }
dev prepublish --package @octocodeai/octocode-mcp
dev gates
dev verify
dev build:publish
dev check-outputs --all
host=$(node -p 'require("./packages/octocode-native/bin/platform.cjs").getPlatformSuffix()')
dev e2e --tier all --bin "$PWD/packages/octocode-native/npm/$host/octocode-mcp"
```

If preflight finds local resolutions, inspect `dev prepublish --dry-run`. In the release checkout, use
`dev prepublish --fix` to remove the reported overrides, review the change and rerun preflight.
Keep the shared development checkout intact. Check npm availability for every platform version
separately. The launcher's workspace dependency check alone cannot establish it.

`dev build:publish` checks local resolutions and compares the generated contracts with published
core before building every native target and the launcher. The output check rejects stale or
debug binaries. Neither step establishes that a foreign binary runs on its OS.

### Check the packages

From `packages/octocode-native`, use a fresh output directory for each candidate. Keep its
tarballs and checksum file together. The examples below use `release-packages`.

```sh
node scripts/pack-release.cjs --out release-packages
node scripts/smoke-release.mjs --packages release-packages
```

Packing checks the platform, CPU, libc, glibc floor where applicable, embedded version, contract
fingerprint, release profile, launcher pins and package contents. The fingerprint must occur in exactly two embedded JSON fields, one in the tool contract and one in the CLI presentation. Expect eight native tarballs,
one launcher tarball and `SHA256SUMS`. The smoke test verifies every hash and rejects extra or
missing tarballs. It runs `--version`, `schema`, `config --json`, a real `localSearch` and compact CSS and SCSS reads in an
isolated home for each executable the machine can start. It stops its warm servers and removes
its temporary files.

**A skipped target still needs a test.** Run the smoke check on every OS and CPU in the table
with the same tarballs. Record the matching target's result from each machine. The script can
exit successfully with foreign targets marked `not runnable here`. Confirm that `config --manage`
accepts the expected contract fingerprint and exercise the installed launcher through both
the CLI and a real stdio MCP tool call.

### Check upgrades and rollback

Run both upgrade paths against the same packages. Set `TMPDIR` outside any package tree so
Node cannot load missing dependencies from the workspace. The repository's own
`.octocode/tmp` is inside a package tree. On macOS or Linux a short, private directory under
the user's home works if no ancestor contains `node_modules`.

```sh
export TMPDIR="$HOME/.octocode/tmp/upgrade"
mkdir -p "$TMPDIR"
previous=$(npm view @octocodeai/octocode-mcp@latest version)
node scripts/upgrade-path.mjs --packages release-packages --from octocode-mcp@19.1.0 --json "$TMPDIR/from-19.json"
node scripts/upgrade-path.mjs --packages release-packages --from "@octocodeai/octocode-mcp@$previous" --json "$TMPDIR/from-current.json"
```

The v19 package owns the same command under a different npm name. The global upgrade removes
it first. Installing over it directly can produce `EEXIST` and leave v19 in place. Version
19.1.0 has no native CLI or graph state, so the corresponding migration and rollback checks
report `SKIP`. Review those checks on the v20 path. Record all failures and skips before the
owner decides whether to publish.

## Canary and promotion

Only the release owner publishes. Keep npm two-factor authentication enabled. If using [npm staged publishing](https://docs.npmjs.com/staged-publishing/), the owner reviews the exact tarball, access level and tag before approving each package. Keep the same platform-first order for approvals. Record the current npm dist-tags for rollback. Verify
`SHA256SUMS` again in the chosen candidate directory. Publish the eight verified platform
tarballs with `--access public --tag next` first. Confirm all eight exact versions resolve
on npm before publishing the launcher tarball under the same tag.

On each platform, install from npm in a clean directory and check the version and schema.

```sh
npx -y @octocodeai/octocode-mcp@next --version
npx -y @octocodeai/octocode-mcp@next schema
```

Start a fresh stdio session through `npx -y @octocodeai/octocode-mcp@next`. Initialize it,
list tools and call `localSearch` on a known fixture. Check the returned path and line.
After all platforms pass, promote the platform packages first and the launcher last.

## After promotion

Promotion updates npm only. Run this read-only check from the repository root.

```sh
node skills-dev/octocode-dev/scripts/dev.mjs channels
```

The check compares Homebrew, the MCP Registry and GitHub Releases with the launcher's npm
`latest`. It checks extension stores and other npm packages against their own manifests.
Exit 1 means a channel is stale, missing, superseded or broken. Exit 2 means a channel did
not answer. Review the suggested owner commands and repeat the check after updates.

| Channel | Owner action |
|---|---|
| Retired npm packages | Add the old name to `SUPERSEDED` in `release-channels.mjs`. Use `npm deprecate <name> '<message>'` to show migration guidance on install. |
| Homebrew | Replace the old formula and map its name in `formula_renames.json` so existing installs upgrade. Update the tap README and remove the obsolete `scripts/update-formula.sh` in the same change. |
| MCP Registry | Publish the launcher version listed in `server.json` first. The registry checks `mcpName` in that npm package. |
| Marketplace plugins | Publish both plugins after the pinned launcher is available and before their catalogs reach the default branch. |

## Rollback

npm artifacts are immutable. If a canary fails, leave `latest` unchanged and publish a
corrected prerelease under a new version. If a promoted release fails, restore the launcher's
recorded dist-tags first, then the platform tags where the exact pins allow. Keep the failed
artifacts for reproduction.
