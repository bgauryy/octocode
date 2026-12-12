# Execution benchmark: v20 vs v19

This benchmark measures how fast each server starts and answers, and what it costs the machine. Every number covers the
server's whole process tree: the server and every process it starts. Answer quality and tokens are in [COMPARISON.md](COMPARISON.md).

**Setup:**
- `octocode-mcp@19.1.0` against `@octocodeai/octocode-mcp@20.4.0` (`+49f2e3c1`).
- One machine: Apple M2 Pro, 12 cores, macOS 26.5.2, Node `v26.4.0`.
- Runs alternate v19 and v20. Each cell is the median of 10 startups, or of 3 runs per tool call.

## Server

| | v19 | **v20, as installed** | v20, engine alone |
|---|---:|---:|---:|
| Startup: spawn to tool list | 599 ms | **106 ms** | 35 ms |
| CPU time to start, helpers included | 502 ms | **136 ms** | 80 ms |
| Memory at rest | 80.1 MB | **26.5 MB** | 11.0 MB |
| Processes at rest | 1 | 2 | 1 |
| Threads at rest | 20 | 14 | 7 |
| Short-lived helper processes at startup | 6 | 3 | 3 |
| CPU while idle | 0.02 ms/s | 0.22 ms/s | 0.22 ms/s |

- **As installed:** `npx @octocodeai/octocode-mcp` runs a Node launcher, which starts the native engine and stays beside it.
  - The launcher adds 1 process, 15.5 MB, 7 threads and about 70 ms of startup.
  - "Engine alone" is a client that runs the platform binary directly.
- **Helpers:** these exit by themselves.
  - v19 starts `gh`, `security` and two `node` processes.
  - v20 starts `gh`, `security` and `rustup`. They finish about 0.8 s after spawn, after the tool list is already served.

## Tool calls

The first call on a fresh server, after one warm-up read. Memory is the high-water mark of every process in the tree
after the call. For v20 it includes the 15.5 MB launcher.

| Call | Time, v19 → v20 | CPU time, v19 → v20 | Memory, v19 → v20 | Processes, v19 → v20 |
|---|---:|---:|---:|---:|
| `structureSearch` tree | 174 → **9 ms** | 171 → **19 ms** | 97 → **43 MB** | 1 → 2 |
| `localSearch` text in one crate | 739 → **21 ms** | 790 → **83 ms** | 104 → **56 MB** | 1 → 2 |
| `astSearch` pattern | 353 → **57 ms** | 1,563 → **244 ms** | 105 → **89 MB** | 1 → 2 |
| `localFetch` 120 lines | 34 → **2 ms** | 39 → **2 ms** | 83 → **39 MB** | 1 → 2 |
| `lspSearch` references, TypeScript | 1,620 → **624 ms** | 3,588 → **1,164 ms** | 737 → **206 MB** | **5 → 3** |
| `ghGetFileContent` 120 lines | 937 → **477 ms** | 245 → **21 ms** | 100 → **43 MB** | 1 → 2 |
| `ghSearchCode` in one repository | **799** → 1,646 ms | 223 → **45 ms** | 100 → **48 MB** | 1 → 2 |
| `artifactSearch` resolve on npm | 440 → **417 ms** | 229 → **26 ms** | 101 → **43 MB** | 1 → 2 |

The same call again, on the same server:

| Call | Time, v19 → v20 | CPU time, v19 → v20 |
|---|---:|---:|
| `structureSearch` tree | 15 → **3 ms** | 16 → **3 ms** |
| `localSearch` text in one crate | 573 → **12 ms** | 631 → **21 ms** |
| `astSearch` pattern | 202 → **17 ms** | 1,350 → **55 ms** |
| `localFetch` 120 lines | 47 → **3 ms** | 48 → **2 ms** |
| `lspSearch` references, TypeScript | 161 → **17 ms** | 372 → **29 ms** |
| `ghGetFileContent` 120 lines | 16 → **2 ms** | 17 → **2 ms** |
| `ghSearchCode` in one repository | 11 → **4 ms** | 14 → **3 ms** |
| `artifactSearch` resolve on npm | 12 → **2 ms** | 16 → **2 ms** |

- **Language servers:**
  - v19 runs `typescript-language-server` with `tsserver` through shell wrappers: 5 processes.
  - v20 runs `tsgo`: 3 processes, including the launcher.
- **GitHub and npm time is mostly network.** CPU shows the server's own work: 5–12× less on v20.

## Where v20 does not win

- **First `ghSearchCode`:** 1.6 s against 0.8 s, with 5× less CPU. The time is network, and the requests behind it are not yet identified.
- **The launcher:** installed through npm, v20 runs 2 processes where v19 runs 1. Even with the launcher, it uses 3× less memory at rest.
- **Idle CPU:** 0.22 ms per second against 0.02. Both are under 0.03% of one core.
- **Startup helpers:** the engine runs `rustup` at every start, even when no Rust language server is asked for.

## How it was measured

- **Clients:** a stdio MCP client spawns each server with a fresh home, in-memory storage and no user token. GitHub calls use a token from `gh auth token`.
- **Startup:** from spawn to the `tools/list` reply. CPU counts until the tree is quiet: the same processes for 0.5 s, and under 2 ms of CPU per 200 ms.
- **At rest:** measured after that, over 5 s of idle.
- **Counters:** macOS `proc_pid_rusage` and `proc_pidinfo` on every process in the tree.
  - CPU is user plus system time, including children reaped during the measurement.
  - Memory is each process's lifetime peak physical footprint, summed.
  - Processes and threads are the most alive at once, sampled every 5 ms.
- **Tool calls:** the same queries, paths and 8,000-character page as the per-call CPU table in [V20.md](../../../../../docs/V20.md#cost-per-tool-call). That table counts retired instructions for 19 flows.
- **Errors:** every call was checked, and none returned an error.
