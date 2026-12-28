# Octocode MCP 20.4.0 preproduction check

**Hold publication.** The development build passed the functional checks. Published Core 22.0.0 cannot reproduce the embedded contract, the shared checkout contains nine local dependency overrides, and npm did not serve any of the eight pinned native packages at check time.

Checked 28 December 2026 on macOS arm64 with Node 26.4.0. The tested workspace includes changes beyond `79f2146db`. The build identifies itself as `20.4.0+7b217d33`. The host binary SHA-256 is `43a275a0a8c0c28884f663684cd6cda0c814b328a944eb169c85a171eada7065`. This matches the executable in the [final 64-client comparison](../lsp-latency/fleet.md#final-gate-build).

## Verification results

| Area | Result | Evidence |
|---|---|---|
| Release gates | [18/18 passed](gates.csv) | 11,886 Rust tests plus 632 process-isolated tests. Core, config, launcher, graph, docs, skills, lint and both cross-target checks passed. |
| Local end to end | 29 cases, 451 calls, 949 checks | Zero failed or unverified checks. These cases also run in the full suite. |
| Full suite with live providers | 61 cases, 658 calls, 1,383 checks | [Case inventory and timing](cases.csv). All checks passed. Both MCP shutdown and warm server cleanup completed. |
| GitHub | 7 tools, 18 GitHub cases, 162 calls, 321 checks | Search, file reconstruction, histories, workflow logs, alerts and sparse clone. Access refusal cases check that the tool explains denied scope. They cannot establish access to private alerts. |
| Package and security data | Passed | npm resolution and search, seven registry releases compared with upstream Git, OSV verdicts and deps.dev Scorecard checks. Missing scores stayed unscored. |
| Discovery | 14 main tools in the full preset | All 14 returned the same output reference as the CLI and rejected empty batches. Each exposed an input schema. None advertised a formal MCP `outputSchema`. |
| Syntax and LSP | Passed on the host build | 17 structural grammars, 42 structural extensions, graph-only Vue, Svelte and SQL, compact CSS and SCSS, and an unsupported extension. All 12 LSP operations exercised. |
| Dependencies | Passed on this lockfile | No further Yarn deduplication candidates or reported Yarn advisories. Rust advisory, source, licensing and unused-dependency gates passed. |
| Launcher | Repacked and installed on macOS arm64 | 852 files, 1,770,169 bytes compressed and 5,716,471 unpacked including the [benchmark report](../../../../docs/GH_CLI_VS_OCTOCODE_V20.md). Native packages and optional TypeScript tooling are separate. |

The [local v20 comparison](../../../../docs/GH_CLI_VS_OCTOCODE_V20.md#workflow-results) repeated the 16 tool checks and compared 11 workflows with v19. The first launcher smoke test used an older staged read planner. Staging the current skills and documentation before packing corrected the package figures above. A clean install listed 24 skills and seven MCP tools with no credentials or opt-in settings. The installed executable, launcher entry point and planner matched the benchmark inputs.

## Tool coverage

The [end-to-end runner](../../../../skills-dev/octocode-dev/scripts/e2e.mjs) used live providers alongside deterministic fixtures for pagination and errors. The table groups calls by the tool actually invoked, including calls from other tools' cases. There were 426 paired CLI and MCP comparisons, 93 CLI-only calls, 93 MCP-only calls and 46 graph CLI calls. All 426 comparisons passed. For 371 pairs the CLI exited zero and MCP reported no tool error. The other 55 include expected errors and mixed batches. The totals include 169 cursor calls. A dash means the ledger did not record an explicit selector.

| Tool | Calls | Paired | Successful pairs | Cursor calls | Operations | Views |
|---|---:|---:|---:|---:|---|---|
| clasify | 29 | 9 | 9 | 1 | evaluate, models, sections | details, summary |
| ghSearchRepo | 12 | 10 | 9 | 4 | get, list, search | — |
| ghSearchCode | 19 | 17 | 15 | 9 | — | — |
| ghStructure | 15 | 13 | 12 | 4 | languages, refs, tree | — |
| ghGetFileContent | 55 | 53 | 46 | 28 | — | auto, compact, content, symbols |
| ghSearchHistory | 31 | 29 | 21 | 12 | codeScanningAlert, commit, dependabotAlert, diff, issue, pullRequest, workflowRun | — |
| ghGetHistoryItem | 39 | 37 | 36 | 20 | commit, compare, issue, pullRequest, workflowRun | — |
| artifactSearch | 26 | 24 | 24 | 4 | resolve, search | details, summary |
| ghCloneRepo | 4 | 2 | 1 | 0 | — | — |
| localSearch | 56 | 30 | 24 | 8 | — | — |
| structureSearch | 109 | 39 | 31 | 6 | files, match, symbols, syntaxTree, tree | content, countMatches, details, paths |
| localFetch | 124 | 98 | 86 | 55 | — | auto, compact, content, symbols |
| lspSearch | 72 | 46 | 39 | 8 | callees, callers, definition, diagnostic, documentSymbols, hover, implementation, references, subtypes, supertypes, typeDefinition, workspaceSymbol | content, files |
| securityCheck | 21 | 19 | 18 | 6 | advisory, commit, package, repository, url | details, summary |
| graphBuild | 8 | CLI | — | 0 | — | — |
| graphQuery | 38 | CLI | — | 4 | callees, callers, candidates, cochange, cycles, dependents, deps, diagnostics, drift, find, hubs, impact, issues, map, node, path, stale, stats, symbols, unresolved, walk, witnesses | details, files, modules, summary |

The CLI listed 14 tools in this workspace. The configured MCP session listed nine. The full MCP preset enabled the four local tools and cloning, bringing the two inventories into agreement. The [availability rules](../../../../docs/CONFIGURATION.md#tool-availability-cli-and-mcp) explain prerequisites and preset behavior. The graph commands run through the companion graph package. These checks do not cover every saved-graph server command, browser integration or editor UI.

The suite checked Core's supplied CLI query schemas and MCP listing schemas against their respective runtime representations. The listed schema omits some rarely sent fields. Read output definitions with `schema <tool> --view output` or the MCP resource `octocode://contract/output/<tool>`. The suite also exercised disabled tools, malformed envelopes, redaction, Unicode pagination, stale cursors and recovery.

### Classification

Live model discovery returned two models. A two-excerpt text preview planned one request. Text evaluation used a local provider. A separate image check sent the repository icon to a loopback fixture and verified the encoded image and the returned answer mapping. Memory-only storage correctly refused persistent image capture. No evidence went to a paid classifier. This verifies request construction and response handling. Model accuracy, remote inference latency and billing remain unmeasured.

### Concurrent language servers

The [existing performance data](../lsp-latency/gate-samples.csv) applies to the same binary. This check did not repeat those timings. All 768 shared first and repeat calls matched the serial reference. Median round time changed from 17.03 to 17.91 seconds under normal load and from 27.27 to 26.50 seconds with 16 CPU workers. The lone isolated pair went from 50 to 51 first matches and 57 to 63 repeats out of 64. Peak sampled RSS increased from 19.21 to 24.03 GiB. Five Rust first calls reported Cargo package-cache waits. All four Kubernetes first calls were still loading packages.

Use a shared workspace server for compatible trusted sessions. Preserve isolation across trust boundaries. The performance target remains open for isolated memory, cold hovers and normal round time. The measurements used populated toolchain caches and scripted MCP clients.

## Release owner checklist

1. Publish the Core changes under a new version, update the config pin, regenerate the contract and rebuild consumers. The current published check reports a stale tool contract. The local parser enum also includes Bash, PHP, Kotlin and PowerShell.
2. Use a clean release checkout. Remove the local Core override and eight platform portals there. The shared checkout was left intact. Preflight passed on a temporary copy of the manifests after removing those overrides. That check alone does not verify platform availability.
3. Rerun the [release preflight](../../../octocode-native/docs/PUBLISHING.md#preflight), including verification against published Core. Build and smoke-test the actual release packages on their platforms. The offline launcher smoke test used `npm pack --ignore-scripts`, a clean home and a separately supplied development binary. It verified executable resolution, discovery and a real local search through both interfaces. Cross-target type checks do not run those binaries.
4. Resolve or explicitly accept the outstanding performance findings before promotion. Recheck the release binary under [the same workload](../lsp-latency/fleet.md#how-to-reproduce) if its inputs change.
5. Follow [canary and promotion](../../../octocode-native/docs/PUBLISHING.md#canary-and-promotion). Confirm every platform version is served before the launcher. Test a clean registry install and keep the previous working version available. No package was published in this check.

## Reproduce the development checks

From the repository root with the [development prerequisites](../../../../AGENTS.md#work-locally), the intended Core build and authorized GitHub access, use a fresh directory for the binary. Only one session owns the gates at a time.

```sh
set -e
export OCTOCODE_LANE=preproduction
dev() { node skills-dev/octocode-dev/scripts/dev.mjs "$@"; }
OCTOCODE_TEST_BINARIES=2 dev gates
mkdir -p "$PWD/.octocode/tmp"
run_dir=$(mktemp -d "$PWD/.octocode/tmp/preproduction.XXXXXXXX")
dev pin --dir "$run_dir/bin" > "$run_dir/pin.json"
bin=$(node -p 'require(process.argv[1]).path' "$run_dir/pin.json")
"$bin" config --json
"$bin" schema --view full --json
node packages/octocode-benchmark/results/lsp-latency/grammars.mjs "$bin"
dev e2e --tier all --live --bin "$bin"
dev check-outputs
yarn dedupe --check --mode=skip-build
yarn npm audit -A -R --json
```

Run each release blocker check independently. Both must pass on the release checkout.

```sh
dev prepublish --package @octocodeai/octocode-mcp
yarn workspace @octocodeai/config check:core-contract-sync:published
```
