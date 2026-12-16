Load when measuring a tool call's instructions, memory or heap.

# Profiling

## Profiling a tool flow

```bash
node scripts/build-slot.cjs -- cargo build --locked --profile profiling -p octocode-cli   # in packages/octocode-native
dev profile localSearch '{"queries":[{"rgCommand":"rg -w fn crates"}]}' --cwd packages/octocode-native --phase repeat
samply load .octocode/octocode-dev/profile/<run>/profile.json.gz
```

`--phase` is `first` (a fresh MCP server's first call), `repeat`, `page:N` or `one` (a whole one-shot CLI process). The run prints min-of-3 retired instructions and peak footprint without a sampler, then samples a server looping that phase and writes `top.md` and `counters.json` under `.octocode/octocode-dev/profile/`. Trust instructions, not wall time. `--heap` adds what the server still holds afterwards (`malloc_history` on macOS, `heaptrack` on Linux).

A plain CLI call is a thin client of the shared warm `octocode-mcp serve` process (`crates/cli/src/cli/serve.rs`), so `time -l` on it measures nothing useful. `OCTOCODE_STORAGE_MODE=memory` runs in-process but refuses any answer that needs a continuation, so it cannot measure large answers. For a graph cursor, put the snapshot in the target workspace's graph store, use that workspace as `--cwd`, request `--phase page:2`, and check the counters' error list before comparing.

## Quiet-machine release-build baseline (`2026-12-08`)

Measured on Apple Silicon (`darwin-arm64`, `0` build-slot contenders) with the `--release` binary (`octocode-mcp 20.3.2+8cb37349`, `profile: "release"`), isolated `OCTOCODE_HOME` and `OCTOCODE_GRAPH_HOME`, `OCTOCODE_TOOLS_PRESET=full` (`initialize` + `tools/list` over stdio MCP: **`73.6 ms`**). All nine persistent disk caches share one `2 GiB` ceiling (`octocode_runtime_base::cache::TOTAL_DISK_BYTES`, verified by `persistent_store_budgets_sum_to_total_disk_bytes`).

| Tool | Surface | First call | Warm repeat | Reply bytes | Process RSS | Representative workload |
|---|---|---:|---:|---:|---:|---|
| `localSearch` | MCP stdio | `15.0 ms` | `5.4 ms` | `653 B` | `26.7 MB` | Text match across `crates/tools-shared/src` |
| `localFetch` | MCP stdio | `8.0 ms` | `1.6 ms` | `871 B` | `26.8 MB` | `matchString + block` declaration read |
| `structureSearch` | MCP stdio | `47.2 ms` | `35.1 ms` | `2,519 B` | `26.8 MB` | 2-level crate directory tree |
| `structureSearch` symbols | MCP stdio | `4.3 ms` | `2.2 ms` | `1,320 B` | `26.8 MB` | Rust AST symbol outline |
| `lspSearch` | MCP stdio | `10.2 ms` | `4.6 ms` | `1,234 B` | `26.8 MB` | TypeScript `documentSymbols` (`tsgo`) |
| `clasify` | MCP stdio | `2.1 ms` | `0.6 ms` | `723 B` | `26.8 MB` | Zero-egress `preview: true` budget preflight |
| `ghSearchRepo` | MCP stdio | `440.1 ms` | `0.6 ms` | `278 B` | `26.8 MB` | Repository metadata lookup (`expressjs/express`) |
| `ghStructure` | MCP stdio | `499.1 ms` | `3.7 ms` | `381 B` | `26.8 MB` | Tag ref listing (`expressjs/express`) |
| `ghSearchCode` | MCP stdio | `1,610.7 ms` | `1.4 ms` | `379 B` | `26.8 MB` | Code search (`createApplication` in `lib/`) |
| `ghGetFileContent` | MCP stdio | `535.6 ms` | `1.0 ms` | `550 B` | `21.7 MB` | Cold vs cached matched file read (`lib/application.js`) |
| `ghSearchHistory` | MCP stdio | `944.1 ms` | `3.2 ms` | `961 B` | `20.1 MB` | Recent commit listing (`limit: 5`) |
| `ghGetHistoryItem` | MCP stdio | `1,010.5 ms` | `9.6 ms` | `532 B` | `20.1 MB` | Release tag compare (`axios` `v1.6.0...v1.6.2`) |
| `artifactSearch` | MCP stdio | `155.0 ms` | `69.6 ms` | `309 B` | `20.1 MB` | npm package metadata + repository link (`zod`) |
| `securityCheck` | MCP stdio | `2,004.9 ms` | `66.5 ms` | `593 B` | `20.1 MB` | OSV + GitHub advisory check (`zod@3.24.2`) |
| `ghCloneRepo` | MCP stdio | `1,962.1 ms` | `59.8 ms` | `374 B` | `39.5 MB` | Shallow checkout (`pillarjs/encodeurl`) |
| `graphBuild` | Graph CLI (`serve`) | `286.5 ms` | `107.7 ms` | `884 B` | `53.6 MB` | Snapshot build (`packages/octocode-mcp`) |
| `graphQuery` | Graph CLI (`serve`) | `70.3 ms` | `66.0 ms` | `4,964 B` | `61.6 MB` | PageRank repository `map` on cached snapshot |
