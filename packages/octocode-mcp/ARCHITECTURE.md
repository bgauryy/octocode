# Octocode MCP architecture

`octocode-mcp` is the one npm package for the native binary (`octocode-mcp`,
`@octocodeai/octocode-native`): the MCP server and the CLI. It owns process
startup only. It does not parse flags, select commands, frame the protocol,
list, select, sanitize or execute tools, in TypeScript or anywhere else outside
the binary.

```mermaid
flowchart LR
  client[MCP client] -- "stdio, no arguments" --> bin
  user[person or script] -- "octocode-mcp <command>" --> bin
  bin["bin: the native binary after postinstall, else the Node launcher"] -- "argv and stdio unchanged" --> native["octocode-mcp (native binary)"]
  native --> runtime["ToolRuntime (in process)"]
  native -. "read-only tools, persistent storage" .-> serve["octocode-mcp serve (warm server)"]
```

## Runtime boundary

- The binary applies the entry rule: no arguments with stdin not a terminal is
  the MCP server, no arguments on a terminal prints help, `mcp` is the server,
  anything else is a CLI command. The rule lives in the binary, so the Node
  launcher, the postinstall fast path, Homebrew and a native MCP entry
  (`"command": "octocode-mcp"`) behave the same.
- `src/index.ts` forwards `process.argv.slice(2)` unchanged.
  `src/cli/native-delegate.ts` resolves the platform binary through the native
  package's shared resolver and runs it with inherited stdin, stdout, stderr,
  environment and working directory; the shared `bin/launch-native.cjs`
  forwards SIGINT and SIGTERM and returns the child's exit status. Once the
  binary starts, its stdout, stderr and exit status pass through unchanged.
- `OCTOCODE_NATIVE_BIN` points the launcher at a candidate binary; the bundled
  build honors it only with `NODE_ENV=development` or `test` (the shared rule in
  `@octocodeai/config`). A bin that postinstall made native never reads it: run
  `node <package>/dist/index.js` to use one.
- When the binary never started (platform package missing, binary not
  executable), `src/startup-failure.ts` reports why. For arguments that start
  the server (`servesMcp`: none on a pipe, or `mcp`), the launcher answers the
  client's first JSON-RPC request with the reason as a `-32603` error, then
  exits 1, so the client shows why instead of a closed connection. For a CLI
  command it prints the reason on stderr and exits 5.
- The package's one export, `@octocodeai/octocode-mcp/native` (`src/native.ts`), resolves
  the platform binary and delegates arguments and signals. The separate graph
  package uses it for its MCP server and CLI. `exports` maps nothing else, so
  no internal file (`dist/install.js`, the bundled skills) is an import path.
- The native binary owns protocol framing for both eras (2025-11-25
  `initialize`, 2026-07-28 `server/discover`), the tool list, descriptions and
  instructions (the contract embedded at build time), configuration, policy,
  validation, execution, response shaping, pagination, cancellation and
  shutdown, plus help, version, skills, interactive installation and the
  browser configuration editor. Its design: `packages/octocode-native/ARCHITECTURE.md`
  (`crates/cli/src/cli/mcp_server/`); behavior and tool catalog: `docs/OCTOCODE_MCP.md`
  and `docs/OCTOCODE_CLI.md`.

Under persistent storage (macOS and Linux) the binary runs the read-only tools on
the workspace's warm server, `octocode-mcp serve`, and keeps the protocol itself:
stdio, listing, the relay of progress as `notifications/progress` and of
`notifications/cancelled` as a cancel on the server. The server keeps one
language-server pool for every MCP session and CLI call in the workspace and
outlives the session; a tool that writes the workspace, memory storage, Windows
and a call no server answers run in process
(`crates/cli/src/cli/mcp_server/warm.rs`; keys and limits:
`packages/octocode-native/README.md#warm-tool-server`).

There is no TypeScript tool fallback and no addon.

## The installed bin

```text
octocode-mcp (bin) → native binary → Rust ToolRuntime                       after postinstall
octocode-mcp (bin) → dist/index.js → native binary → Rust ToolRuntime       otherwise
```

The bin, `out/octocode-mcp`, is a stub (`src/bin.mjs`) that imports the
launcher. The postinstall step (`scripts/postinstall.mjs` → `dist/install.js`,
source `src/cli/native-install.ts`) replaces it with the platform package's
binary, hard-linked (copied where a link is refused), once that file reports
`octocode-mcp <pinned version>`: staged beside the bin and renamed over it, so
the bin is always the stub or a verified binary. Every install, upgrade
included, repeats it; a workspace source checkout (a package directory outside
any `node_modules`) is never swapped. The stub stays when scripts do not run
(`--ignore-scripts`, pnpm and Bun until the package is approved), on Windows
(its `.cmd`/`.ps1` shims start Node), under Yarn 2+ (it runs bins through Node),
in a pnpm global install (pnpm does not rewrite the global bin's `node` shim
after a script approval), and when the platform package is missing or its
binary fails the check. Postinstall says why on stderr only when the stub stays
unexpectedly (a missing platform package, a failed check), and never fails the
install. `scripts/postinstall.mjs` does nothing in a checkout not yet built.

## Build and distribution

- `build.mjs` bundles `src/index.ts` to `dist/index.js`, `src/native.ts` to
  `dist/native.js` (the `./native` export) and `src/install.ts` to
  `dist/install.js`, copies the bin stub to `out/octocode-mcp`, and stages the
  public skills into `skills/` with `scripts/stage-skills.mjs`. The build
  rejects undeclared external runtime imports.
- The resolver, the registry fallback and the signal-forwarding launcher from
  `packages/octocode-native/bin/` are bundled at build time. Every call
  evaluates only the resolver and the launcher: the registry fallback loads
  when the platform package is missing, and `@octocodeai/config` (a private
  workspace package, bundled) only when `OCTOCODE_NATIVE_BIN` is set.
- `optionalDependencies` pin every `@octocodeai/octocode-native-<platform>`
  package in `PLATFORMS` at the release version (written by
  `packages/octocode-native/scripts/platform-packages.cjs`), so npm installs
  the one binary for the machine. When npm skipped it, the bundled launcher
  fetches it once at the pinned version (`__OCTOCODE_NATIVE_VERSION__`) into
  `~/.octocode/native/` (`OCTOCODE_HOME`), verifying the registry's sha512 and
  the binary's `--version`. Unbundled source runs never download.
- The bundle targets Node 24 (`engines.node` `>=24.15.0`, the floor of every
  package in the repository). `@typescript/native-preview` supplies the
  packaged `tsgo` language server used by native `lspSearch`.
- The package ships the launcher bundles, the bin stub, the postinstall, the
  repository `docs/` as `dist/docs/`, the public skills as `skills/`,
  `manifest.json` (desktop extension), `server.json` (MCP registry) and the
  logo. Prepack runs `scripts/check-entrypoints.mjs` (every entry the manifests
  name is built) and stages the skills and docs (`package-build.mjs stage dist`),
  so a pack after any build carries both. The native binary embeds the same
  publishable skill directories.
- `scripts/build-plugin.mjs` is the build both host plugins share; it stages the
  skills with the same `stageSkills`.

Publish the native platform packages before `octocode-mcp`. Publishing order and
checks: [AGENTS.md "Release and environment"](../../AGENTS.md#release-and-environment).

## Checks

- `tests/launcher/*` and `tests/cli/*` (vitest): binary resolution, argv,
  stdio and exit-code forwarding, the startup-failure reply, the postinstall
  swap and the registry fallback;
- an agent's behavioral checks of the built CLI and MCP server
  ([tool checks](../octocode-benchmark/CHECKS.md)): admission, page walks,
  cursors, leads, CLI = MCP parity and which tools each setting publishes, judged by reading;
- native Rust tests under `packages/octocode-native`: `crates/cli/tests/mcp_server/entry.rs`
  for the entry rule, and `crates/cli/tests/mcp_server.rs` and
  `crates/cli/src/cli/mcp_server/listing/tests.rs` for protocol eras, listing
  and shutdown.

## Invariants

- CLI and server behavior and presentation belong in native; Node owns process
  startup only.
- Keep arguments, stdio, environment, working directory, signals and exit status
  intact across the launcher boundary.
- Verify the direct native binary and the built npm entry points against the
  same command cases.
