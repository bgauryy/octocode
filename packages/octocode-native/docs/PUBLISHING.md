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

`check:target <platform>` (or `node scripts/build-native.cjs --check --all`) type-checks the same selection through the same cross tool, C build scripts included, and neither links nor stages. Use it while editing platform-specific code (`cfg(windows)`, `cfg(target_os = "linux")`): after a runtime edit it takes about 10s, a release target build about 40s (Apple Silicon host, warm `target/platforms/<platform>/`). darwin targets need a macOS host (Apple SDK).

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

Then run the upgrade-path check on those tarballs, `node scripts/upgrade-path.mjs --packages release-packages --from octocode-mcp@19.1.0 --json <out.json>`: without `--from` it upgrades from npm's `latest`, which moves once v20 is promoted, so pass it explicitly for the first v20 release. 19.1.0 ships no native CLI, so `cli.old.*`, `state.old.*` and `rollback.cli.state` report SKIP (`ships no native CLI`) and `state.new.graph` SKIP (`no old graph`): those steps were not run, not passed (v19 left no native state to carry over), and SKIP does not fail the run. To run them, repeat the check with `--from` set to a published v20 prerelease.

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

## Rollback

npm artifacts are immutable. Record the dist-tags before promotion. If a canary fails, leave `latest` unchanged and publish a corrected prerelease. If a promoted release fails, restore the `octocode-mcp` dist-tags first, then the platform tags where the exact pins allow. Keep failed artifacts for reproduction.
