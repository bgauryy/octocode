# Twenty concurrent LSP sessions across 13 repositories

Under 12 extra CPU workers the median first response fell **11%**. Kubernetes, VS Code, Prometheus and Terraform each improved by **18–27%**. Both builds delivered **75 of 80** semantic first hovers and **80 of 80** repeat hovers. All five initial misses in each build were Tokio timeouts. The slowest waits still approach 49 seconds.

Each cell reads **previous → revised**. The [per-call measurements](scale-samples.csv) include all paired runs and the preliminary rounds described below. Cold means a fresh server with populated dependencies except in the empty-cache row.

| 20 sessions | Cold matches | All matches | Cold median (s) | Cold p95 (s) | Repeat median (ms) | Repeat p95 (ms) | Round median (s) |
|---|---:|---:|---:|---:|---:|---:|---:|
| 12 CPU workers | 75/80 → 75/80 | 155/160 → 155/160 | 9.88 → 8.79 | 49.10 → 49.13 | 235 → 312 | 5539 → 2785 | 59.53 → 58.97 |
| No extra workers | 40/40 → 40/40 | 80/80 → 80/80 | 7.98 → 9.77 | 32.54 → 29.43 | 381 → 240 | 1345 → 516 | 36.75 → 33.92 |
| Empty caches | 18/20 → 18/20 | 37/40 → 38/40 | 7.64 → 8.09 | 49.18 → 49.17 | 419 → 369 | 24811 → 3928 | 98.20 → 88.08 |

| Cold median (s) | 12 CPU workers | No extra workers | Empty caches |
|---|---:|---:|---:|
| Tokio | 48.15 → 45.63 | 26.91 → 28.38 | 42.95 → 39.46 |
| Kubernetes | 29.21 → 23.03 | 29.41 → 25.12 | 28.64 → 22.52 |
| VS Code | 14.50 → 10.52 | 10.34 → 10.69 | 9.08 → 8.27 |
| Prometheus | 12.77 → 9.93 | 13.65 → 9.68 | 49.19 → 49.18 |
| Terraform | 11.36 → 9.29 | 12.95 → 10.42 | 49.18 → 49.17 |
| LangChain | 7.92 → 7.86 | 6.47 → 7.78 | 6.01 → 6.63 |
| Django | 9.22 → 9.42 | 7.65 → 9.73 | 7.64 → 8.07 |
| Next.js | 5.72 → 6.21 | 5.43 → 5.96 | 4.63 → 5.33 |
| TypeScript | 4.82 → 4.27 | 3.70 → 4.62 | 3.64 → 3.97 |
| Excalidraw | 2.70 → 2.08 | 2.18 → 2.84 | 2.11 → 2.06 |
| Redis | 3.89 → 4.01 | 3.93 → 4.27 | 3.43 → 4.37 |
| nlohmann/json | 3.49 → 3.63 | 3.57 → 3.95 | 3.38 → 3.75 |
| Lodash | 11.59 → 10.35 | 8.78 → 10.31 | 7.11 → 8.49 |

| Paired rounds | Old (s) | New (s) | Old cold matches | New cold matches |
|---|---:|---:|---:|---:|
| 1 | 44.85 | 65.67 | 20/20 | 19/20 |
| 2 | 54.64 | 49.38 | 19/20 | 20/20 |
| 3 | 64.42 | 52.27 | 19/20 | 19/20 |
| 4 | 80.03 | 67.75 | 17/20 | 17/20 |
| natural | 37.11 | 28.20 | 20/20 | 20/20 |
| natural2 | 36.40 | 39.66 | 20/20 | 20/20 |
| empty | 98.20 | 88.08 | 18/20 | 18/20 |

## What changed

On a busy Mac, the revised build lets Go and native TypeScript use more parallelism and spend less CPU collecting garbage while a memory budget is active. This can increase heap use. It also passes the selected Go build cache through to the server. See the [settings and overrides](../../../../docs/CONFIGURATION.md).

- **No extra workers.** The round and repeat p95 improved, but the cold median rose from 7.98 to 9.77 seconds. VS Code rose from 10.34 to 10.69 seconds. All 80 replies per build matched. Host load varied substantially, even without the extra workers.
- **Rust under pressure.** In each build, seven of twelve first hovers succeeded. The successful-only median went from 38.03 to 39.03 seconds. Including failed waits changes the direction of the median. Repeat p95 across all languages improved, but the repeat median rose. The revised macOS launch also skips eager Rust cache priming when load has yet to rise. The paired rounds started above the load threshold, so they cannot isolate that low-load change.
- **Empty caches.** The first calls to Prometheus and Terraform fell back to syntax on both builds. After the same-session retry the revised build returned both hovers. The previous build still timed out on Terraform. Tokio's first hover median fell from 42.95 to 39.46 seconds. The round finished 10.1 seconds sooner. Network variability limits conclusions from a single pair.
- **Agent recovery.** Check `lsp.level` and `partialReasons`. With `languageServerIndexing`, allow progress and repeat the same request on the same MCP session. Count a fallback as unverified. For grammar-specific work check the running binary's `grammarCapabilities` separately from `lsp-server status`. See [language support](../../../octocode-native/docs/engine/SUPPORTED_LANGUAGES_AND_FEATURES.md).

### Separate post-build burst

After the full gate run, the final binary (`dd3543787597f6e61b109a0ad0693f2da210557a5068c9a9cc63f7661f6821e3`) started 20 sessions below the scheduling threshold with no extra workers. All 40 replies in `final-burst` matched exactly. The three Tokio first hovers took 27.66, 26.54 and 27.66 seconds. The initial `ref` run on the previous binary timed out on all three. Starting load differed (5.08 vs 11.62), and the later run benefited from prior cache use. Treat this as a separate check of the burst launch path. It is excluded from the paired estimates.

### Preliminary rounds

Only `old-*` and `new-*` contribute to the tables. The CSV also retains the initial burst (`ref`, three timeouts), a successful control (`baseline`), a first empty-cache control (`base-empty`) and the launch experiments. The first proposal (`candidate`, `after-a/b` paired with `before-a/b`) set Rayon's worker count to three. Its loaded cold p95 worsened from 42.58 to 49.14 seconds. We dropped that change. `tryempty` tested separate Go subprocess settings. `gctry` and `defray` tested garbage collection settings with one and default Rayon workers respectively. These probes used explicit server settings.

## Method

The [20 declaration anchors](repositories.mjs) cover 13 [pinned repositories](../../local/README.md) with 172,014 tracked entries. We added Lodash and a second declaration in Django, Redis and nlohmann/json to the [16-session workload](repositories.md#what-was-measured). Same host and tools, 27 December 2026. Each scripted agent has a separate native MCP process, Octocode home, memory store and real language server. Agents use the same exported snapshot when they target the same project. Timing excludes model inference and MCP initialization. Prewarm is off.

All agents ask for hover simultaneously. After the slowest first reply, they repeat the same calls together. Round time covers both barriers. The 12 CPU workers run throughout both stages. Each row records the host's starting one-minute load. Other builds and tests were running on the shared Mac. We extended the first two loaded pairs and the first natural pair with their reverse orders to check variability. All four loaded pairs and both natural pairs count in the tables. Alternating order cannot eliminate host noise.

The [comparator](compare.mjs) validates the reference against each expected symbol and line. It compares the full hover including markup and coordinates. An error, a partial answer, fallback, anchor diagnostic or different hover fails. The CSV also records whether the entire reply matched, including diagnostics. Diagnostics away from a declaration may differ. This measures agreement only at the anchors. Median and nearest-rank p95 include time spent waiting for failures.

| Frozen development binary | SHA-256 |
|---|---|
| Previous 16-session build | `0caf028891f8c4ee0fe76fb349a25b5f7f26536d41e948095afb86a8748c2669` |
| Revised launch policy | `1bd44b92fc48af510d9dde07b73fda076701a0053c18906fdf8983d678821dfa` |

The subsequent CLI change to serialize `schema --view flow --json` does not run on the MCP hover path.

## Reproduce

Follow the [snapshot setup](repositories.md#reproduce), adding `javascript` to the export loop. Supply frozen executables in `BEFORE` and `AFTER`. Start with populated dependencies and inspect the reference before comparison. Each empty round needs its own new directories, network access and several GiB of disk space. These rounds isolate Cargo home and the Go module cache. The Go build cache, repository files, installed toolchains and OS cache remain shared.

```sh
run_scale_round() {
  node "$suite/run.mjs" "$1" --scale "$2" "$out/repos" > "$out/$3.json"
}
run_empty_round() {
  mkdir "$out/$2-cargo" "$out/$2-gomod"
  CARGO_HOME="$out/$2-cargo" GOMODCACHE="$out/$2-gomod" run_scale_round "$1" 0 "$2"
}
run_scale_round "$BEFORE" 0 baseline
run_scale_round "$AFTER" 12 new-1
run_scale_round "$BEFORE" 12 old-1
run_scale_round "$BEFORE" 12 old-2
run_scale_round "$AFTER" 12 new-2
run_scale_round "$BEFORE" 0 old-natural
run_scale_round "$AFTER" 0 new-natural
run_empty_round "$AFTER" new-empty
run_empty_round "$BEFORE" old-empty
run_scale_round "$BEFORE" 12 old-3
run_scale_round "$AFTER" 12 new-3
run_scale_round "$AFTER" 12 new-4
run_scale_round "$BEFORE" 12 old-4
run_scale_round "$AFTER" 0 new-natural2
run_scale_round "$BEFORE" 0 old-natural2
node "$suite/compare.mjs" "$out/baseline.json" \
  "$out"/{new-1,old-1,old-2,new-2,old-natural,new-natural,new-empty,old-empty,old-3,new-3,new-4,old-4,new-natural2,old-natural2}.json > "$out/results.csv"
node "$suite/grammars.mjs" "$AFTER"
```
