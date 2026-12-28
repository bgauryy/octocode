# LSP lifecycle and provisioning

How the engine finds, starts, pools, and bounds language servers. The public query contract and user-facing routing are in [`lspSearch`](../../../../docs/OCTOCODE_TOOLS.md#lspsearch); the LSP settings are in [CONFIGURATION.md](../../../../docs/CONFIGURATION.md); grammar coverage is in [Supported languages and features](SUPPORTED_LANGUAGES_AND_FEATURES.md).

## Semantic boundary and adaptive routing

`lspSearch` uses an adaptive router (`OCTOCODE_LSP_ROUTER=adaptive`, the default; set `OCTOCODE_LSP_ROUTER=legacy` to restore the fixed `IDE → Server → Syntax → Text` ladder). Before launching any server or contacting any IDE bridge, the router inspects non-blocking pool readiness (`PoolReadiness::WarmReady | Indexing | Cold | BackedOff`), server source, and continuation state to choose a `RoutePlan`:

1. **Pinned continuation (`PinnedProvider`)**: Page 2+ stays on Page 1's exact provider rung (`Server { key }`, `Ide`, or `Syntax`) persisted under `lsp-selected-answers-v3`, preventing `staleSnapshot` even if a language server finishes warming between pages.
2. **Fetched / untrusted code (`fetched_code_roots`)**: Answers directly from tree-sitter `Syntax` with zero server spawns and zero IDE calls (files without a grammar still receive the `Policy` refusal).
3. **Custom server (`ServerSource::User | ServerSource::Project`)**: Bypasses the IDE bridge and runs the configured server first, hedged with `Syntax` on failure.
4. **Cold `documentSymbols` (`locals: false`)**: Checks `SavedSymbols` first; on miss, answers immediately from `Syntax` (`lsp.level: "syntax"`, `isPartial: true`, `partialReasons: ["languageServerIndexing"]`) and schedules async `prewarm` (`Cause::Asked`) under long-lived serving hosts (zero cold spawn under one-shot CLI calls). Passing `locals: true` routes through the IDE / server rungs.
5. **Warm ready server (`PoolReadiness::WarmReady` & `admits(op)`)**: Bypasses the IDE bridge directly.
6. **Cold / Indexing / BackedOff built-in server**: Tries the bounded clean IDE bridge (`250 ms` connect timeout, `3 s` call cap, automatic `fellBackFrom: ide` failover when the target editor buffer reports `dirty: true` or content hash mismatch) plus async background prewarm on hit, then falls through to the built-in server hedged with `Syntax`, then `Text`.

When a server cannot be found, fails to start, lacks a capability (`capabilityUnavailable`), lacks a compile database (`missingConfiguration`), crashes, or times out / is still indexing, a supported file and anchor can yield syntax candidates from Tree-sitter and a text scan. These rows report `lsp.level: "syntax"`, partial coverage with their cause-specific `partialReasons` (`languageServerIndexing`, `noCompileDatabase`, `deadline`, or `serverUnanswered`), and `lsp.fellBackFrom`. Cancellation, invalid input, and path-policy denials never fall back to syntax. Without a usable syntax answer, the error row offers text-search or read leads. Check the evidence level before using results to establish symbol identity. [Result levels and examples](../../../../docs/OCTOCODE_TOOLS.md#lspsearch)

Use `localFetch` with `view:"symbols"` for syntax outlines and Markdown headings. Markdown needs a custom route for language-server navigation.

Public positions, input and output, are one-based, and servers communicate in UTF-16. A server selecting an unsupported encoding fails startup.

## Resolution

The Rust engine owns command discovery and launch configuration. Discovery finds nothing for a file or workspace root that resolves inside `fetched_code_roots`, or a workspace root holding a non-empty one (see [fetched code](../../../../docs/OCTOCODE_TOOLS.md#fetched-code)), before any step below runs, so `lspSearch`, its fallback, prewarm, leads and `lsp-server status --live` share one gate. The runtime fills the list from the directories it keeps fetched code in, and empties it under `lsp.trustFetchedCode`. For a known extension it resolves, in priority order:

1. `<workspace>/.octocode/lsp-servers.json` only when `lsp.trustProjectConfig` (`OCTOCODE_TRUST_PROJECT_LSP_CONFIG=true`) is set;
2. `<octocode home>/lsp-servers.json`;
3. the built-in route: a native `tsgo` for TypeScript, an installed pyright-family server for Python, a rustup toolchain component (Rust: when `rust-analyzer` on `PATH` is a rustup proxy and `rustup which rust-analyzer`, run in the workspace root with `RUSTUP_AUTO_INSTALL=0`, names a binary, so rustup alone picks the toolchain; `config/invocation/rustup.rs`), a managed install, or the known command on `PATH` (for `typescript-language-server`, also a `node_modules` tree; see below). A rustup proxy whose selected toolchain lacks the component does not count as available.

Project configuration is untrusted by default because it controls executable startup; a trusted project configuration can launch any executable it names. Generic interpreter eval forms such as `node -e` or `python -c` and shell wrappers are rejected as a guard against mistakes, not as a boundary. Absolute commands must exist and be regular executable files; a relative command with a path separator resolves against the workspace root when the process directory has none.

The built-in routing table includes:

| Files | Command |
|---|---|
| TypeScript | Octocode's optional `tsgo --lsp -stdio` (a trusted workspace's own TypeScript 7 native binary `@typescript/native-<platform>`, `tsc --lsp`, or `node_modules/.bin/tsgo` first), else `typescript-language-server --stdio` |
| JavaScript | `typescript-language-server --stdio` |
| Python | `basedpyright-langserver --stdio`, else `pyright-langserver --stdio`, else `pylsp` |
| Rust | `rust-analyzer` |
| Go | `gopls serve` |
| Java | `jdtls` |
| C / C++ | `clangd` |
| C# | `csharp-ls` |
| Scala (`scala`, `sc`, `sbt`) | `metals` |

A `lsp-servers.json` entry for an extension replaces its built-in server, for example `{"languageServers":{".ts":{"command":"tsgo","args":["--lsp","-stdio"],"languageId":"typescript"}}}`.

Python picks the first installed server in that order. Pyright-family servers are looked up on `PATH` and in the user's Python executable directories (`~/.local/bin` and `~/Library/Python/*/bin`), so a checkout cannot swap in a server it ships in `node_modules/.bin`; add an `lsp-servers.json` entry to use a workspace-local server. `pylsp` is the fallback. basedpyright and pyright implement call hierarchy, `workspace/symbol`, and implementation, and pylsp implements none of them. Custom configuration still wins over this order.

rust-analyzer starts headless: whenever the resolved server is rust-analyzer, `initializationOptions` default to `cargo.buildScripts.enable:false`, `procMacro.enable:false`, `checkOnSave:false`, and a `cargo.targetDir` under `<octocode home>/lsp-workspaces/rust-analyzer/` (`true`, its own folder in the repository's `target/`, only when there is no Octocode home), so it runs no `build.rs`, proc-macro, or `cargo check` from the repository. Prewarm keeps rust-analyzer’s default cache priming. On macOS, foreground launches defer priming and use one main request worker. The independent Rayon pool retains the server’s own settings. See the [startup settings](../../../../docs/CONFIGURATION.md) for overrides. User-supplied options merge on top and win key by key; no query changes them. Options that enable `procMacro.enable` without `cargo.buildScripts.enable` are refused, because rust-analyzer builds procedural macros through Cargo. A user who enables both also consents to graph builds running `rust-analyzer scip` for precise Rust call edges ([opt-in SCIP tier](CODE_GRAPH.md#opt-in-scip-tier-rust)).

Server startup clears the inherited environment and forwards the OS path/home variables plus `RUSTUP_HOME`, `CARGO_HOME`, `CARGO_NET_OFFLINE`, and `RUSTUP_TOOLCHAIN`. Rust discovery and startup therefore use the same toolchain even with a custom home. Every server also runs with `RUSTUP_AUTO_INSTALL=0`: a rustup proxy, whether rust-analyzer itself or the `cargo` it runs in the workspace, fails instead of downloading the toolchain a workspace pins. Explicit server `env` entries override these values, this one included; credential variables are not inherited. Changing a forwarded toolchain setting such as `CARGO_NET_OFFLINE` selects a separate runtime and language server within the same warm service.

clangd, gopls, basedpyright/pyright, jdtls, and Metals also start headless, on every launch path, with user arguments and options winning:

- **clangd** gets `--clang-tidy=false`, `--log=error`, `--pch-storage=disk`, and a bounded `-j=<n>` worker count (`1..=4`, derived from host CPU share). A flag the user already passes, by name, is not added again.
  With a `compile_commands.json` (and `storage.mode: persistent`), it also gets a background index that stays out of the repository. clangd writes its index beside the database it reads, with no setting to move it, so Octocode copies the database to `<octocode home>/lsp-workspaces/clangd/<digest>/` at each server start, rewrites relative `directory` values, and passes `--compile-commands-dir` to that copy with `--background-index`. clangd then answers `references`, `callers`, `implementation` and `subtypes` from its own index: macros, aliases, operators and deeper callers included. A `.cache/clangd/` appears only in the copy's folder, and `lsp-server clean` removes it. An entry for a file outside the project or under a hidden name, with a path that spells a secret, or with a flag that reads outside the project (`--config` and `@file` always; a forced include, `-include` or `-imacros`, unless it names a file the project holds, since clang finds a relative one it lacks along the search paths and system headers; any other flag value naming a path unless it stays inside), is left out of the copy, so a repository's database cannot name those files directly. A secret in a kept flag becomes its marker, and the copy keeps only the fields clang reads. A source's own `#include`, `-I` paths and a repository's `.clangd` flags still reach the index as they reach a plain open, and symbol names and doc comments from what they read stay in the shards under the Octocode home. Passing `--background-index` or `--background-index=false` yourself turns this off. If the copy cannot be written, the server does not start, because clangd would otherwise write its index into the repository; `storage.mode: memory` runs without one.
  A finished index speaks only for what it holds. Before asking, Octocode opens the files that spell the name and that the database does not list or that changed since the server started, and the listed files that changed, so a new file, a monorepo's other project, a stale database or an edit all reach the answer. Any file that spells the name in code and is not in the answer makes the row partial (`serverUnanswered`) and counts in `coverage.textOnlyFiles`: it may hold another symbol or disabled code, or a use the index missed (a failed parse, a missing generated header, a dependent call), and nothing here can tell them apart. Not seen: a brand-new unlisted file that does not spell the queried name, such as a new caller of a caller at `depth:2`.
  Without a finished index (still indexing, no database or none it could index, `Index: Background: Skip`, memory storage, or the index turned off) clangd knows only opened files, so those four operations first open the files that spell the name and wait for their diagnostics, which clangd publishes just after adding a file to its index. Text chooses the files, so every such row is partial (`languageServerIndexing`, `noCompileDatabase` or `serverUnanswered`), and `references` and `callers` page the rest through `next.nextPage`. A walk begun on text stays on text after the index finishes. A site is a use when the anchor's `references` list it; `definition` cannot prove one (it toggles to the declaration and guesses from the word where the AST has nothing).
  For CUDA files (`.cu`, `.cuh`) it also gets `initializationOptions.fallbackFlags` `["-xcuda","--cuda-host-only"]`. Without a compile command clangd invents `clang <file>`, which takes `.cuh` for a CUDA header and plans no compile job (`invalid AST`); host-only plans one job on any machine and, when a CUDA SDK is installed, clang still finds it and force-includes its headers. The flags apply only when no compile command applies (a `compile_commands.json` or `compile_flags.txt` entry overrides them), a user's own `fallbackFlags` replace them, and the pool key includes the language, so C and C++ files keep their own clangd without them. Without an SDK, clang reports the missing installation and `__global__` and `blockIdx` stay unresolved; a compile database is the fix.
- **gopls** gets `GOMEMLIMIT`, `staticcheck: false`, `vulncheck: "Off"`, and `directoryFilters` pruning `node_modules`, `vendor` and `.git`.
- **basedpyright / pyright** gets `python.analysis.diagnosticMode: "openFilesOnly"`, `autoImportCompletions: false`, `autoSearchPaths: true`, and `NODE_OPTIONS=--max-old-space-size=<heap target>` when unset.
- **jdtls** gets `--jvm-arg=-Djava.import.generatesMetadataFilesAtProjectRoot=false`, which is what keeps `.project`, `.classpath` and `.settings/` out of the project root, and `-data <octocode home>/lsp-workspaces/jdtls/<sha256(workspace)[..16]>`, so its workspace data never lands in the repository, unless the user passes `-data`. Its `initializationOptions.settings` default to `java.autobuild.enabled:false`, `java.import.generatesMetadataFilesAtProjectRoot:false` and `java.symbols.includeSourceMethodDeclarations:true` (methods listed by `workspaceSymbol`).
  Importing a Maven or Gradle project still runs that build tool, as in any editor: it can write build output (such as `target/`) and `.gradle/` into the repository, and a Gradle daemon it starts outlives the language server until Gradle's own idle timeout stops it. Octocode does not stop processes it did not start.
- **Metals** gets `initializationOptions` `isHttpEnabled:false` and `statusBarProvider:"off"`. Metals may still create `.metals/`, `.bloop/` and `.scala-build/` in the workspace; that is its documented project layout.

The Go runtimes (gopls and native TypeScript), tsserver and Pyright use the same heap budget when a memory cap applies. They reserve 512 MiB for other allocations at caps of at least 1536 MiB. Below that they reserve one third, rounded up, with a minimum heap target of 1 MiB. Explicit settings win. A heap target is not a bound on total process memory or on all servers together.

TypeScript and JavaScript routing is documented once, in [TypeScript backends](../../../../docs/OCTOCODE_TOOLS.md#typescript-backends). Engine specifics:

- The install tree that supplies the optional `tsgo` (`@typescript/native-preview` or TypeScript 7 GA `@typescript/native-<platform>` / `typescript` `tsc --lsp`) and any `typescript-language-server` installed there (it is not a runtime dependency, so installs usually take it from `PATH`) is found from the running native executable (`lsp/module_path.rs`, `current_exe()`) for both CLI and MCP.
- A workspace's own native TypeScript LSP (`@typescript/native-<platform>`, `typescript` >= 7 `tsc --lsp` excluding the `@typescript/typescript6` shim, or `tsgo`) is used only with `lsp.trustProjectConfig`. Its `typescript-language-server` is also used when the workspace is the directory Octocode started in, or inside it; a start directory that is `/` or the home directory trusts nothing under it. An untrusted checkout (a clone, say) never supplies either.
- When the chosen `tsgo` / native `tsc --lsp` fails to start, the request falls back to `typescript-language-server` and the answer says so; an `lsp-servers.json` entry gets no substitute.
- Concurrent read servers (`tsgo`, `tsc --lsp`, `rust-analyzer`, `gopls`, `clangd`, `basedpyright-langserver`, `pyright-langserver`) answer independent read requests in parallel (importer verification and hierarchy BFS levels fan out concurrently); single-threaded servers (`typescript-language-server`, `pylsp`, etc.) serialize requests. Each LSP client synchronizes up to 256 open documents (`MAX_OPEN_DOCUMENTS`, LRU-evicted), tracks document checks in a 16-slot ring buffer, guards `close_all_documents()` behind an exclusive document-set lock so concurrent sibling requests never lose open buffers, and rolls back interrupted `didOpen`/`didChange` writes via an RAII enqueue-boundary guard. `SavedSymbols` reuses cached outlines, definitions, and `workspaceSymbol` results across unchanged workspaces via a `PageMemo`-cached fingerprint with an incremental `< 2 s` fresh-file fast path, and defers post-reply saves off the warm-reply critical path.
- Prewarm is 2-tiered: ambient `Cause::Lead` signals (file reads, searches, workspace/manifest walks) never prewarm heavy Tier-2 servers (`rust-analyzer`, `jdtls`, `metals`, `csharp-ls`), while explicit `Cause::Asked` signals (cold `lspSearch`, saved-symbol hits, `warmLanguageServers`) continue warming them under long-lived serving hosts (`HostLifetime::Serving`).
- `typescript-language-server` runs as `node <lib/cli.mjs>`, so the file needs no execute bit (package managers often install it mode 644). When it cannot start, the error names where the engine looked.

Octocode bundles no other language server. A known route does not mean the server is installed: install it in the workspace or toolchain, put it on `PATH`, add an `lsp-servers.json` entry, or use managed provisioning where supported.

`subtypes` and `implementation` on a type race the server against a syntax scan of the files that name it, with a 20 s grace for the server after the scan ends; behavior and labels are in [the tools reference](../../../../docs/OCTOCODE_TOOLS.md#subtypes-and-implementations-without-an-answer-in-time).

## Managed provisioning

The native CLI owns a pinned managed manifest for `rust-analyzer` and `clangd`:

```bash
npx @octocodeai/octocode-mcp lsp-server list
npx @octocodeai/octocode-mcp lsp-server status path/to/file.ts
npx @octocodeai/octocode-mcp lsp-server install rust-analyzer clangd   # --all for every server
npx @octocodeai/octocode-mcp lsp-server uninstall clangd
npx @octocodeai/octocode-mcp lsp-server clean --yes                     # without --yes: a dry run
```

Installation is explicit: `lspSearch` never downloads an executable. `lsp.autoInstall` decides whether an install command may download without asking (`install --force` skips that policy for one run; an installed server is never re-downloaded: `uninstall` it first). Installs live in `<octocode home>/lsp`.

Provisioning permits only allowed HTTPS hosts, follows the same restriction across redirects, supports bounded `gz` and `zip` extraction, uses per-target locks, and atomically publishes a completion-marked executable. Unsupported platforms fail with an installation hint. No digest is typed by hand: `engine/src/lsp/managed.lock.json` is generated (`dev.mjs lsp:lock`, `skills-dev/octocode-dev/scripts/lsp-lock.mjs`) from the `digest`, size and `immutable` flag GitHub reports for each asset `managed.rs` names. An install (`cli/src/cli/lsp_provision.rs`) checks three things that must agree: the lock, GitHub's live digest for the asset, and the size and SHA-256 of the downloaded bytes. A live digest that differs from the lock is refused as changed upstream. When the GitHub API cannot be reached, the install proceeds on the lock and the bytes alone and says so in its verification line. For a release the lock records as immutable, `gh release verify` must also list the asset's digest: a verified attestation that omits it refuses the install, while a `gh` that cannot verify (missing, too old, unauthenticated, offline, no attestation) is reported as not checked. The GitHub token authenticates only the API request, never a download.

## Custom configuration

A configuration maps file extensions to launch specs:

```json
{
  "languageServers": {
    ".php": {
      "command": "intelephense",
      "args": ["--stdio"],
      "languageId": "php"
    }
  }
}
```

`command` and `languageId` are required. `args` defaults to an empty array and `initializationOptions` is passed to `initialize`. `fetchedInitializationOptions` merges over `initializationOptions` when the server's workspace root lies in code Octocode fetched (clones, materialized trees, URL captures; reached only with `lsp.trustFetchedCode`): the server's light first load, as the built-in rust-analyzer gets `cargo.noDeps:true` there. Every answer from a light-loaded server warns that names defined in other packages may have no location. The example adds a route for a language with no built-in route; it does not add a grammar. A custom entry overrides built-in routing for that extension and the language's other spellings (`.c` also routes `.h` and `.cpp`, `.py` also `.pyi`, `.scala` also `.sc` and `.sbt`, within TypeScript and within JavaScript), but does not bypass executable validation. A wrong entry costs only itself: `npx @octocodeai/octocode-mcp lsp-server status` lists each problem (invalid JSON, an unknown field, a rejected launch, a command that does not resolve, a `--compile-commands-dir` that holds no database, a project file nothing trusts) and exits 1, and `lspSearch` repeats those that change a route as row warnings. `--live` starts a server with its effective arguments and completes `initialize`, which proves the flags and options start that installed version; with no file it does so for every route that resolves, in an empty directory.

## Pool ownership

`packages/octocode-native/crates/lsp/src/pool/` owns the complete pool lifecycle. One key identifies the server command, arguments, workspace, initialization options, and effective environment.

- Concurrent starts and health checks deduplicate.
- Active requests prevent idle shutdown.
- Successful use renews idle expiry and drives least-recently-used eviction.
- Clearing a key invalidates pending starts and waiters; late completions cannot publish stale clients.
- The sampled memory of all pooled servers together has a budget (`LspPoolOptions::max_resident_bytes`: half the host's memory, never under one server's default cap and never over `max_entries` such caps). While the total is over it, the pool stops idle least-recently-used servers; it never stops the server being acquired or a busy one, and overflows instead.
- Failed health checks evict the client so the next acquisition starts a replacement.
- clangd reads a file's compile command (`compile_commands.json`, `build/compile_commands.json`, `compile_flags.txt`, `.clangd`) once, when the document is opened, ignores `workspace/didChangeWatchedFiles` for them, and registers no watchers. The client therefore records those files in the directory of every document it syncs and in each ancestor; when one is created, changed, or deleted, the pool stops that server on the next acquisition **if it is idle** (a busy one keeps serving and is replaced on a later idle acquisition) and starts a fresh one. Other servers declare no such files and are never replaced this way.
- The readiness wait (the project load) runs on the installed client, after the start: a caller cancelled during it leaves a started, indexing server in the pool. A wait that ends in `timeout` keeps the client pooled; the next acquisition waits again, up to 15 s, so neither the stored `timeout` nor a language's whole budget costs every later call. `lspSearch` then waits the load out for as long as the server shows work (CPU, a new `$/progress` notice, any message), within the caller's deadline and its cancel; a load that shows no work for a whole readiness budget, or the deadline, ends the wait with a `languageServerIndexing` row that states how long the call waited and offers the same query again, which reaches the same server, still loading. An empty answer is judged the same way (below).
- A server that registers for `workspace/didChangeWatchedFiles` (`client/registerCapability`) gets file events without a watcher: before each request the client walks the scope (family and project files, ignored files included, bounded) and sends the created, changed and deleted files since the previous request of the same process; the first request records the snapshot only. rust-analyzer uses these client snapshots by default (`files.watcher: "client"`). Open documents are re-synced from disk before every request.
- Runtime shutdown stops every client and joins owned work.

Long-lived MCP sessions reuse warm servers. The CLI shares them through the [warm tool server](../../README.md#warm-tool-server) (`octocode-mcp serve`): one server per workspace and configuration, whose runtimes (one per working directory and environment) share one pool, so later calls reach servers already loaded.

## Resource containment

Language-server frames, writes, notifications, stderr, cancellation, and process teardown are bounded. Spawned servers run under a child-memory cap: by default a quarter of the memory the process may use, between 4 and 8 GiB, and never over half of it (a host or container under 8 GiB gets half its memory). That memory is the host's RAM or, on Linux, the tightest limit of the process's cgroup and its visible ancestors (from `/proc/self/cgroup` and `/proc/self/mountinfo`). The pool's aggregate target for all servers is half that memory, between one default cap and one per pool entry; busy servers are never stopped for it. A `maxMemoryMb` entry in `lsp-servers.json` overrides it per server; `0` disables it. No tool input reaches it. The cap bounds memory the server tree uses, not address space it only reserves. On macOS and Linux a memory watchdog samples the memory the server and all its descendants hold every 2 s: the physical footprint on macOS, resident plus swapped-out memory on Linux, so pages the kernel compressed or swapped out under memory pressure still count. On Linux it finds the descendants through each process's `/proc/<pid>/task/<tid>/children` files when the kernel provides them, instead of scanning every process; a child that starts during a read is counted at the next sample, and a kernel without those files falls back to the whole process table. Over the cap it fails the connection with a typed `ResourceExhausted` error (`language server exceeded memory cap (… MiB in use > … MiB)`) and SIGKILLs the whole tree. The pool then replaces the server on the next acquisition. `lspSearch` reports it as a final `serverCrashed` row (not retryable) that leads to an unverified text search of the symbol. Windows keeps a Job Object with `JOB_OBJECT_LIMIT_JOB_MEMORY` (committed memory) and kill-on-close behavior. Other Unix targets have no watchdog and apply `RLIMIT_AS` before `exec` as their only bound.

`RLIMIT_AS` is not used on macOS or Linux. It limits reserved virtual address space, and servers reserve far more than they touch: a JVM (jdtls) reserves its maximum heap (a quarter of host RAM by default) plus class space and code cache, V8 reserves WebAssembly memory cages, and Go and glibc reserve arenas. A 4 GiB address-space cap stops such servers from starting on large hosts while they use a fraction of it. On macOS it cannot be lowered at all (Darwin processes inherit virtual mappings that exceed the cap before `exec`, so `pre_exec` fails every spawn with `EINVAL`).

Teardown sweeps the server's process group while the leader is still unreaped: `stop` waits for the leader's exit with `waitid(WNOWAIT)`, signals the group, and reaps the leader last. The unreaped leader keeps its pid, which is also the group id, reserved, so the sweep can never reach an unrelated process that received a recycled pid.

Availability probes (for example `rust-analyzer --version`, which a rustup proxy may turn into a toolchain install) are bounded at 3 s. On timeout the probe's process group **and** every descendant found through parent links are frozen and SIGKILLed, so a child that called `setsid` does not escape.

### Verifying Linux-only paths

The `/proc` parsing and tree walk in `crates/engine/src/process.rs` are platform-independent and unit-tested on every host against a synthetic `/proc` directory (hostile `comm` fields, vanished and zombie pids, cycles, deep and oversized trees); only the `/proc` path and `sysconf` call are Linux-gated. The Linux `cfg` code itself (the `/proc` readers, the watchdog, their tests) can be compile- and lint-checked from macOS with [`cargo-zigbuild`](https://github.com/rust-cross/cargo-zigbuild) and zig, no extra C flags needed:

```sh
rustup target add aarch64-unknown-linux-gnu
cargo-zigbuild clippy -p octocode-engine --all-targets --all-features --target aarch64-unknown-linux-gnu -- -D warnings
cargo-zigbuild test -p octocode-engine --all-features --target aarch64-unknown-linux-gnu --lib --no-run
cargo-zigbuild clippy -p octocode-native --no-default-features --all-targets --target aarch64-unknown-linux-gnu -- -D warnings
```

Running the Linux tests (kernel `/proc`, address-space reservations past the cap, the memory watchdog, SIGSTOP/SIGKILL of a `setsid` grandchild) still needs a real Linux kernel; run `cargo test -p octocode-engine --all-features` on a Linux host (CI's `native` job runs it on `ubuntu-latest`).

`start` and `stop` take the client's locks in one order (`child` → `connection` → `stderr_task`) and hold `child` throughout, so a `stop` that overlaps a `start` waits for it and then shuts down the server it published.

## Readiness and diagnostics

- For C-family files, clangd with an explicitly disabled background index skips the silent startup wait. Any announced work still drains and the first document open retains its readiness check. A missing or conflicting flag keeps the normal startup wait.
- A server can register file watchers while several queries are reading. Each late registration checks again for a baseline under the synchronization lock. Only the first needs to capture it. Each pre-read sync still verifies freshness. Requests already waiting for the same client and identical walk inputs can share one capture. The queue closes under the watch lock before the first filesystem check. A later reader needs a new capture. Waiters receive a result only after successful notification and snapshot commit. If the leader stops before sending an update, another waiter can retry. If the initial snapshot fails or the writer accepts a file event but the client cannot commit its matching snapshot, the connection is retired. The next session reindexes the disk. See the [48-client profile](../../../octocode-benchmark/results/lsp-latency/profile.md).
- An offline gopls prewarm and a normal lookup share a pool key. When an explicit module cache is empty, missing or unsafe to inspect, the pool defers an optional launch before acquiring the key. This lets the requested launch honor its own proxy policy. There is no scan for missing dependencies in a populated cache. Explicit offline and implicit cache settings retain their behavior.

A cold `documentSymbols` request can use an advertised outline provider as soon as the server completes initialization. An empty outline for a nonblank file pays the pending readiness wait before retrying. A subsequent semantic operation acquires a lease on the same process and waits for project readiness. Concurrent semantic requests share the readiness probe.

Traces contain phase labels, durations and counts only—not file paths, method
arguments, source text, environment values, or credentials. The collector has a
fixed set of phase keys and is isolated per query; tracing is not a request log.
The timing and race regression tests use in-memory servers and an injected
clock. The transport, the client and the pool read and wait on an `LspClock`
(`lsp/clock.rs`): tokio's clock in every build. A test passes the clock of
`test_support::clock::paused`, whose time stands still while any task can
run or any `spawn_blocking` work is under way, and otherwise jumps to the next
deadline. Its runtime has no timer driver, so code that arms a tokio timer
instead of the clock fails the test. No build turns on tokio's `test-util`.

Timed-out and dropped requests send `$/cancelRequest` when possible. A request has a 30 s base wait. A live server can extend it in 7.5 s steps. Each check uses the actual elapsed interval since the previous sample, even when scheduling delays a poll. Either a new server message or CPU growth of at least 1% of that interval counts as activity. An unchanged progress token alone does not. The CPU clock covers the process tree on macOS and Linux and the server process on Windows. Elsewhere the client relies on messages.

Content-modified retries share the caller’s deadline, with 1 s reserved for the failure row. With no deadline, progress can extend a wait until cancellation, even if the server is spinning. Background prewarm has a 60 s ceiling. Callers waiting on a pooled start each retain their own deadline. A timeout reports the elapsed wait and whether activity stopped or time ran out.

One timed-out request leaves the server available. Two consecutive unanswered requests or a failed cancel write retire the connection. The Rust client claims the first range hint and attempts to enqueue it under one lock. The lock covers no asynchronous wait. If the queue is full or the caller's budget has expired, the hint is skipped. Only the real request has a response timer. The reader matches the optional reply by ID, and ending the parent request cancels the hint only if still outstanding.

Progress-aware servers must reach a full quiet interval before readiness is confirmed. New progress restarts that interval. Servers without progress use a bounded settle state (2 s at startup), which does not prove indexing completion. A first `didOpen` waits a short settle (400 ms) for a project load the open starts; it is skipped when the startup wait already confirmed the project load (`progressIdle`), and only progress already under way is drained. Empty results with unconfirmed readiness remain partial.

An answer with no use in it (empty, or only the declaration) stands only once the server shows it has finished loading: the call waits while an open load keeps working or the process tree uses CPU, within the caller's deadline (none: until a cancel), and asks again after the load. A token left open with no sign of work for the language's readiness budget is a stalled load: the wait ends there, and the row is `languageServerIndexing`, never an absence.

Every wait of a call (the server start, the project load, the request) ends at the caller's deadline: the MCP reply budget, none on the CLI. A call that reaches it while the server still starts or loads returns `languageServerIndexing` with a warning naming the server's open `$/progress` work (title, percentage, message; at most three, the rest counted) and the seconds so far; the start or load goes on in the pool, so the retry reuses the same server.

Only eligible outlines, workspace symbols and definitions check server readiness for saved answers or collect a reply for that store. Hovers bypass this extra check. Server readiness for the actual lookup still applies. Workspace fingerprints hash the ordered path and stamp directly, preserving the existing digest format and change checks.

While the target's server is not ready (not started, its startup load unfinished, or work open before it waited out the load of the request's file), a `documentSymbols` of an unchanged file, a `definition` in an unchanged workspace or a `workspaceSymbol` of an unchanged workspace answers from `cache/lsp-symbols` in the home (persistent storage only; entries unused for 7 days expire; `cache clear` removes them), with a warning that the language server is still loading, and the server warms in the background. A server that waited out the load of the request's file answers live, whatever work it began since, so a repeated call does not flip between the two with the server's later work. The key names the server's resolved binary (path, size, modification time), its arguments and initialization options, the workspace root, and the file's SHA-256 or, for workspace symbols, the query and a fingerprint of (path, size, modification time) over the files with the server's extensions, walked with the default excludes and ignore rules and bounded at 20,000 files and 500 ms (past the bound nothing is read or saved, and the call runs live). Only a first page reads or saves. A complete live first page of the target's own server replaces the entry; a dependency or build-output file, or a workspace answer naming a file the fingerprint does not cover, is never saved. A host that serves later calls (the MCP server, the warm server) writes a new entry after its reply; a one-shot CLI call writes it before answering, since its process ends with the call. A write a closing process abandons is a later miss, never a torn entry.

Push diagnostics are waited for the same way: while the server works, ending after a quiet window with no sign of work (1.5 s by default, 10 s for the clangd importer proof, which waits for every opened candidate at once and then checks each without waiting) or at the caller's deadline.

Pull-capable servers use `textDocument/diagnostic`. Push diagnostics are retained in a bounded per-document cache; content updates clear stale entries, versions reject older publications, and notifications for another document cannot satisfy a waiter.

Anchored navigation records available diagnostic health in `lsp.analysisContext`.
An empty answer waits for diagnostics while the server works, ending after a quiet second (a pull request: one second). From a
server that reported its load over and reports nothing running, it waits one second at most, however busy the server is; a nonempty answer uses
already published diagnostics without adding a pull request. Errors anywhere in
the document can degrade semantic coverage, including errors outside the queried
line. `noErrorsReported` describes the received report, not compilation success;
`unavailable` and an incomplete diagnostic report remain distinct. A diagnostic
follow-up preserves the query's workspace and Rust context.

C-family rows also list configuration candidates found in ancestor locations.
`configuration:"found"` records file presence; `command:"unverified"` explicitly
leaves the effective compiler command and indexed scope unverified. Missing
configuration and reported errors supply separate coverage warnings.

Semantic results are sorted and deduplicated before pagination. Continuations bind to the query, server identity, workspace/configuration fingerprints, and result snapshot. A changed result set produces a restart rather than combining pages from different semantic states.

## Rust context

rust-analyzer analyzes the one feature set and target its configuration names. Files that use a name only under another cfg are not analyzed: the row is partial (`cfgGatedFiles`) and its related localSearch reads them. Build scripts and procedural macros run only when the server's own configuration enables them; Octocode does not sandbox that execution.
