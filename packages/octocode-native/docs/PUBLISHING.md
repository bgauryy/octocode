# Publishing the native platform packages

`@octocodeai/octocode-native` is a private workspace: it publishes one package per platform in `bin/platform.cjs` (`PLATFORMS`), `@octocodeai/octocode-native-<platform>`, each holding the native binary (file `octocode-mcp`, `octocode-mcp.exe` on Windows) and no npm bin. The binary runs the CLI commands (`octocode-mcp <command>`) and the stdio MCP server (bare on a pipe, or `octocode-mcp mcp`); the `octocode-mcp` launcher pins every platform package in `optionalDependencies` and starts it.

The internal Rust crates compile into that binary; none is published to a Cargo registry.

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

`PLATFORMS` is the one list. To add or remove a platform, edit it and run `node scripts/platform-packages.cjs`: it writes each `npm/<platform>/package.json` (`os`, `cpu`, `libc`, `files`, `preferUnplugged`) and `README.md`, and the `octocode-mcp` launcher's `optionalDependencies`. `test:scripts` runs it with `--check`.

## Build

```sh
yarn workspace @octocodeai/octocode-native build:dev                  # host, dev profile
yarn workspace @octocodeai/octocode-native build                      # host, release profile
yarn workspace @octocodeai/octocode-native build:target darwin-arm64  # one platform, release
yarn workspace @octocodeai/octocode-native build:all                  # every platform, concurrently (--jobs N)
yarn workspace @octocodeai/octocode-native check:target win32-x64-msvc  # one platform, type-check only
```

`check:target <platform>` (or `node scripts/build-native.cjs --check --all`) type-checks the same selection through the same cross tool, C build scripts included, and neither links nor stages. Use it while editing platform-specific code (`cfg(windows)`, `cfg(target_os = "linux")`): after a runtime edit it takes about 10s, a release target build about 40s (Apple Silicon host, warm `target/platforms/<platform>/`). darwin targets need a macOS host (Apple SDK). With `--target` or `--all`, a failed platform never stops another: every job runs to its end, then one table lists each platform's result, seconds and first error line (with the location under it), and the exit is 1 when any failed. A job first checks its cross tool and Rust target and, when one is missing, fails naming the install command (`cargo install --locked cargo-xwin`, `cargo install --locked cargo-zigbuild`, `pip3 install ziglang`, `rustup target add <triple>`). `dev gates` runs this check for `win32-x64-msvc` and `linux-x64-gnu` as `check:cross`.

Every script runs `scripts/build-native.cjs`, which builds the `octocode-mcp` binary in one Cargo invocation with the committed lockfile, then stages it atomically into `npm/<platform>/`. Staging replaces the file's inode instead of overwriting it in place, so a running MCP server does not crash. Target builds use `target/platforms/<platform>/`; `build:all` deletes each one once its binary is staged (the next release builds cold), while `target/` keeps the host's dev, test and lint builds; Linux targets cross-link with cargo-zigbuild and zig, Windows with cargo-xwin. cargo-xwin rewrites one shared cache on every run (its `clang-cl` symlink included), so each cargo-xwin job holds the machine-wide `xwin` lock (`build-slot.cjs`) before its build slot: Windows targets build one at a time while other platforms build beside them. Cross-linked gnu targets link against glibc 2.28, Node 24's own floor (`GLIBC_FLOOR` in the script), so the binary runs wherever Node does. Check the floor with `llvm-readelf -V npm/<platform>/octocode-mcp`: no `GLIBC_` version above 2.28. A native Linux build links the host's glibc instead. musl targets link statically. Every target allocates through mimalloc (`crates/cli/src/main.rs`), Tree-sitter's C allocations included: musl's own allocator serializes threads, and glibc's per-thread arenas keep freed memory in a long-lived server. Windows targets link the MSVC runtime statically (`+crt-static` in `.cargo/config.toml`), so `octocode-mcp.exe` needs no Visual C++ Redistributable. Release builds set `MACOSX_DEPLOYMENT_TARGET` to `MACOS_FLOOR` (11.0) for darwin targets and remap the home, Cargo home and repository paths (`--remap-path-prefix` for Rust, `-ffile-prefix-map` for C outside Windows), so no build-machine path ships. A `RUSTFLAGS` or `CARGO_ENCODED_RUSTFLAGS` variable replaces all configured Rust flags, these included: leave both unset for release builds. When the target is the host, staging runs the binary in a subprocess.

A cross-built artifact is not runtime proof, and no CI runs the binaries: before publishing, run each one on its platform's own OS and CPU, each musl binary in Alpine (`node:24-alpine`) and each gnu binary also in a glibc 2.28 image (`almalinux:8`): `--version` (`octocode-mcp <version>`, optionally `+<hex>`, the contract fingerprint), `config --manage` accepting the expected contract fingerprint, `schema`, and one `localSearch` call. `pack-release.cjs` checks each binary's identity (format, CPU, libc with no `GLIBC_` above `GLIBC_FLOOR`, embedded version and fingerprint, release profile) before packing. `build:dev` stages the host's debug build over a release binary with a warning, since the launcher runs the staged file; `pack-release.cjs` and `$DEV check-outputs --all` refuse a debug build (one compiled with debug assertions: `--version` reads the same in both).

## Version

The platform packages, the `octocode-mcp` launcher and the Rust workspace (`workspace.package.version` in `Cargo.toml`) share one version. After a version bump, `node scripts/platform-packages.cjs` rewrites the platform manifests and the launcher's exact pins, so a mismatch fails to install instead of selecting another binary. Bump before you build: a binary built before the bump reports the old version.

## Preflight

From the repository root:

```sh
node skills-dev/octocode-dev/scripts/prepublish.mjs
yarn workspace @octocodeai/octocode-native verify
```

Once each binary has passed those runs on its own platform, `node scripts/pack-release.cjs --out release-packages` packs one tarball per `PLATFORMS` entry holding exactly its manifest's files (the binary executable), plus the `octocode-mcp` launcher, into `release-packages/` with `SHA256SUMS`. Platform packages have no `prepublishOnly` hook. The generated contract carries its own format version and fingerprint; there is no separate package-version provenance gate. Run the published-core sync gate and follow the owner commit requirements in the release guide.

Smoke-test the packed bytes on each machine you have: `node scripts/smoke-release.mjs --packages release-packages`. It verifies `SHA256SUMS` (every listed hash, no unlisted tarball) before anything runs, then unpacks each platform tarball under `<repo>/.octocode/tmp/smoke-release/` and removes it at the end. Each binary this machine runs gets `--version` (the tarball's version), `schema`, `config --json` (its home is the run's private `HOME`) and one `localSearch` call; a warm server a step starts is stopped by its PID. Every other platform reads `not runnable here: <reason>`: a binary for another OS is not started, and one for this OS and another CPU or libc is started, so the OS's refusal is the reason (an x64 macOS binary without Rosetta 2: `EBADARCH`). It exits 1 when a platform has no tarball or fails a step, never for one not runnable here; run it on every OS and CPU you release for.

Then run the upgrade-path check on those tarballs from both published lines: `node scripts/upgrade-path.mjs --packages release-packages --from octocode-mcp@19.1.0 --json <out.json>`, and again with `--from @octocodeai/octocode-mcp@<latest 20.x>`. `--from` is the npm spec of the release to upgrade from, kept as given: every install of the old release and the rollback use it, so a name npm cannot resolve fails at `cli.old.install`. Without `--from` the check starts from npm's `latest` of the release's launcher. It refuses a `TMPDIR` inside a package tree, this repository's `.octocode/tmp` included: Node would resolve the run's missing packages from that tree's `node_modules`. Keep the system temp dir or point `TMPDIR` outside the repository. From v19 the launcher is another package that installs the same `octocode-mcp` command: `global.upgrade` runs `npm uninstall -g octocode-mcp` first, and `global.over-renamed` records what a user who skips that gets (npm refuses with `EEXIST` and leaves v19 in place). 19.1.0 ships no native CLI, so `cli.old.*`, `state.old.*` and `rollback.cli.state` report SKIP (`ships no native CLI`) and `state.new.graph` SKIP (`no old graph`): those steps were not run, not passed (v19 left no native state to carry over), and SKIP does not fail the run; the run from a v20 release runs them.

## Canary and promotion

Publish a prerelease under a dist-tag first, from `release-packages/` (check `SHA256SUMS` first): the platform packages, then `octocode-mcp` at the same version.

```sh
for f in release-packages/octocodeai-octocode-native-*-<v>.tgz; do
  npm publish "$f" --access public --tag next
done
npm publish release-packages/octocodeai-octocode-mcp-<v>.tgz --tag next
```

On every platform, install from the registry, not the workspace, and check:

```sh
npx -y @octocodeai/octocode-mcp@next --version
npx -y @octocodeai/octocode-mcp@next schema
```

Also run a real stdio MCP call through `npx -y @octocodeai/octocode-mcp@next`. Then promote the platform packages, then `octocode-mcp`.

## After promotion

Promotion moves npm only. From the repository root, ask every other public channel what it serves:

```sh
node skills-dev/octocode-dev/scripts/dev.mjs channels
```

The release is npm's `latest` of the launcher. The table compares it with the Homebrew tap, the MCP Registry and GitHub Releases, and compares the VS Code Marketplace, Open VSX and the other npm packages (the marketplace plugins included) with their manifests. It also lists the old npm names that still install without a deprecation. Exit 1 means users of some channel get an old, missing or uninstallable Octocode; exit 2 means a channel did not answer, so its state is unknown. The task changes nothing: it prints the owner's commands in order, those that need an unpublished launcher version last. Repeat it until it exits 0.

- **Old npm names:** `npm deprecate <name> '<message>'` marks every published version. Installs still work and print the message. When you rename or retire a package, add its old name to `SUPERSEDED` in `release-channels.mjs`.
- **Homebrew tap:** copy the rendered formula, delete the retired one and map its name in `formula_renames.json`, so `brew upgrade` moves existing installs. In the same commit update the tap's README and delete its `scripts/update-formula.sh`: both serve the old package.
- **MCP Registry:** `mcp-publisher publish` checks `mcpName` in the published npm package, so publish the launcher at `server.json`'s version first.
- **Marketplace plugins:** each pins the launcher's version. Publish both before their catalogs reach the default branch; a catalog that names an unpublished version breaks the documented install.

## Rollback

npm artifacts are immutable. Record the dist-tags before promotion. If a canary fails, leave `latest` unchanged and publish a corrected prerelease. If a promoted release fails, restore the `octocode-mcp` dist-tags first, then the platform tags where the exact pins allow. Keep failed artifacts for reproduction.
