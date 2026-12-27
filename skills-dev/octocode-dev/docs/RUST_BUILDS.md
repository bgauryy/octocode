# Rust builds and dev tools

`NAT`=`packages/octocode-native`.

## Cargo builds
- Benchmark only on `build`/`--profile profiling` (`build:dev`: opt-level 0, secret scanner 2).
- Local linker/sccache: `NAT/.cargo/config.local.example.toml`->`config.local.toml` (gitignored).
- Slots: `os.tmpdir()/octocode-build-slots/` (shared). Held by `build:dev`,`build`,`test:rust`,`coverage:rust`,`test:dev`,`lint:rust`(`check`),`lint:own`,`check:features`,`mutants`,`fuzz`,`miri`,`llvm-lines`; dead reclaim, nested reuse, `OCTOCODE_BUILD_SLOTS` overrides.
- JS/TS tests (`<repo>/scripts/test-tmp.mjs`): `TMPDIR`+`MAC_CHROMIUM_TMPDIR`->`.octocode/tmp/t/<package>-<pid>/` (rm on exit; a root too deep for sockets is exposed through a short `<home>/.octocode/tmp/t/` symlink, then `/tmp/octo-t-*`, else refused). `agents-communication` keeps its own root (`temp-data`).
- `test:rust`/`coverage:rust`/`test:dev`: per-bin `TMPDIR` from the same `scripts/test-tmp.mjs` (`NAT/scripts/test-tmpdir.cjs` delegates with `outsideRepo: true`: `<home>/.octocode/tmp/t/rust<n>-<pid>` outside `<repo>/.git`, nothing in the OS temp dir); warm-server tests own/stop their socket dir (`persistent_cli`: inside `TMPDIR` when a serve socket fits, `/tmp` only under bare `cargo test`).
- Wrappers log `target/.keep/`, print `deps: N entries` (rising=stray). `dev prune:rust` cleans unkept `deps/`,`.fingerprint/`,`build/`,`incremental/`,`target/rust-lint/{debug,tmp}`, copied bins (keeps `npm/<platform>/octocode-mcp`). `dev clean:cache`/`dev clean`: coordinate first.
- Rm benchmark `build/` snapshots when final. Post-`rust-toolchain.toml` bump: `cargo sweep --toolchains <new-toolchain> .` (incl. `target/platforms/`).
- Cross: `yarn workspace @octocodeai/octocode-native check:target <platform>` ([PUBLISHING.md](../../../packages/octocode-native/docs/PUBLISHING.md#build)); `build:all` (`dev build:publish`)=release only.

## Rust dev tools
Pins: `NAT/dev-tools.json`; `dev rust:tools` prints install cmds. Via `yarn workspace @octocodeai/octocode-native <script>`; `scripts/`=`NAT/scripts/`.
- `test:rust`: 1 `cargo test --no-run`, parallel libtest (`scripts/test-binaries.cjs`; `scripts/test-watchdog.cjs` fails 10m post slow-test)+nextest `PROCESS_TESTS` (`scripts/rust-tests.cjs`; synced w/ `bacon.toml`/`cargo dev-test`).
- `test:dev --crate <name>`: 1 crate w/ full features (octocode-cli keeps own test target).
- `shear` (unused deps/files; lib `doctest = false`) & `deny` (`deny.toml`) in `verify`/CI.
- `coverage:rust [--html | --lcov --output-path lcov.info | --summary-only]`; rm `target/llvm-cov-target`.
- `check:features` (cargo-hack) post `[features]`/`#[cfg(feature)]`.
- `dev mutants --in-diff <diff>`/`-f <file>` (`.cargo/mutants.toml`): manual, copies/builds tree.
- `dev fuzz:smoke` (60s/target), `dev fuzz` (600s); `fuzz/`=own ws, commit `fuzz/seeds/<target>` only; crashes->crate tests.
- `dev miri`: `dev-tools.json` (`unsupported` excluded); shorten loops via `cfg!(miri)`.
- `dev llvm-lines [package] [--timings]`; rm `target/llvm-lines`.

## Development environment variables
Ignored in `.octocoderc` (`<repo>/docs/CONFIGURATION.md`).
|Var|Read by|Effect|
|---|---|---|
|`OCTOCODE_NATIVE_BIN`|`octocode-mcp` launcher|Abs native bin replacing platform pkg (`NODE_ENV`=`development`/`test`).|
|`XDG_CONFIG_HOME`|native `octocode-mcp install` (Linux)|IDE config dir (default `~/.config`); doesn't move Octocode home.|
