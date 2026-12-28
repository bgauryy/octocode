# Profiling

## Profiling a tool flow
```bash
node scripts/build-slot.cjs -- cargo build --locked --profile profiling -p octocode-cli # in packages/octocode-native
dev profile localSearch '{"queries":[{"rgCommand":"rg -w fn crates"}]}' --cwd packages/octocode-native --phase repeat
samply load .octocode/octocode-dev/profile/<run>/profile.json.gz
```
`--phase`: `first`(fresh MCP)|`repeat`|`page:N`|`one`(one-shot CLI). Prints min-of-3 retired instructions+peak footprint unsampled, samples->`.octocode/octocode-dev/profile/{top.md,counters.json}`. Trust instructions>wall time. `--heap`: retained heap (`malloc_history` macOS, `heaptrack` Linux).
Plain CLI hits warm `octocode-mcp serve` (`crates/cli/src/cli/serve.rs`; `time -l` useless). `OCTOCODE_STORAGE_MODE=memory` runs in-process but refuses continuations. Graph cursors: snapshot in ws graph store, `--cwd`, `--phase page:2`, check `counters.json` errors.

## Quiet-machine release-build baseline (`2026-12-08`)
`darwin-arm64`(0 contenders), `--release`(`octocode-mcp 20.3.2+8cb37349`), isolated `OCTOCODE_HOME`+`OCTOCODE_GRAPH_HOME`, `OCTOCODE_TOOLS_PRESET=full` (`initialize`+`tools/list`: **73.6 ms**). 9 caches share `2 GiB` (`octocode_runtime_base::cache::TOTAL_DISK_BYTES`, `persistent_store_budgets_sum_to_total_disk_bytes`).

|Tool|Surface|First call|Warm repeat|Reply bytes|Process RSS|Representative workload|
|---|---|---:|---:|---:|---:|---|
|`localSearch`|MCP stdio|15.0 ms|5.4 ms|653 B|26.7 MB|`crates/tools-shared/src`|
|`localFetch`|MCP stdio|8.0 ms|1.6 ms|871 B|26.8 MB|`matchString+block` decl|
|`structureSearch`|MCP stdio|47.2 ms|35.1 ms|2,519 B|26.8 MB|2-level crate tree|
|`structureSearch` symbols|MCP stdio|4.3 ms|2.2 ms|1,320 B|26.8 MB|Rust AST symbols|
|`lspSearch`|MCP stdio|10.2 ms|4.6 ms|1,234 B|26.8 MB|TS `documentSymbols`(`tsgo`)|
|`clasify`|MCP stdio|2.1 ms|0.6 ms|723 B|26.8 MB|`preview:true` preflight|
|`ghSearchRepo`|MCP stdio|440.1 ms|0.6 ms|278 B|26.8 MB|`expressjs/express` meta|
|`ghStructure`|MCP stdio|499.1 ms|3.7 ms|381 B|26.8 MB|`expressjs/express` tags|
|`ghSearchCode`|MCP stdio|1,610.7 ms|1.4 ms|379 B|26.8 MB|`createApplication` `lib/`|
|`ghGetFileContent`|MCP stdio|535.6 ms|1.0 ms|550 B|21.7 MB|`lib/application.js`|
|`ghSearchHistory`|MCP stdio|944.1 ms|3.2 ms|961 B|20.1 MB|Commits (`limit:5`)|
|`ghGetHistoryItem`|MCP stdio|1,010.5 ms|9.6 ms|532 B|20.1 MB|`axios` `v1.6.0...v1.6.2`|
|`artifactSearch`|MCP stdio|155.0 ms|69.6 ms|309 B|20.1 MB|npm `zod` meta+repo|
|`securityCheck`|MCP stdio|2,004.9 ms|66.5 ms|593 B|20.1 MB|OSV+GH `zod@3.24.2`|
|`ghCloneRepo`|MCP stdio|1,962.1 ms|59.8 ms|374 B|39.5 MB|`pillarjs/encodeurl`|
|`graphBuild`|Graph CLI (`serve`)|286.5 ms|107.7 ms|884 B|53.6 MB|`packages/octocode-mcp`|
|`graphQuery`|Graph CLI (`serve`)|70.3 ms|66.0 ms|4,964 B|61.6 MB|PageRank `map` (cached)|
