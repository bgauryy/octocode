# Octocode MCP 20.4.0 preproduction check

**All eight targets built. All 18 release gates and full workspace verification passed.** Nothing was published. Native runtime checks remain open for Intel macOS, Linux x64 and Windows on both architectures.

## Release candidate checks · 28 December 2026

| Check | Result |
|---|---|
| [Release gates](candidate-gates.csv) | 18/18 passed together, including 11,890 Rust tests and 632 process-isolated tests. Workspace verification also passed all 22 research examples against live schemas. |
| Dependencies | `yarn install --immutable`, the npm audit and preflight passed. Eight platform workspaces satisfy the launcher's exact versions. No local dependency overrides remain. Published Core 22.1.0 matched the generated JSON and Rust headers. |
| [End-to-end checks](candidate-e2e.csv) | The full offline run passed 62 cases, 688 calls and 1,448 checks. The live provider run passed 33 cases, 235 calls and 478 checks. Both had zero failed or unverified checks. |
| [Tool behavior](candidate-tools.csv) | 16/16 passed, including the two graph commands. All 48 additional malformed calls were rejected. |
| [Contract](candidate-contract.json) | 101 examples, 93 selectors, 636 valid inputs and 465 replies with results. All 456 paired CLI and MCP comparisons matched. |
| [Package checksums](candidate-packages.csv) | Eight native archives and one launcher passed output, content and checksum checks. The launcher includes 24 skills and 20 documentation files, including the benchmark and all four charts. |
| [Upgrades and rollbacks](candidate-upgrades.csv) | macOS ARM64 passed 26 checks from 19.1.0 and 32 from 20.3.2. Neither run had failures or warnings. The 10 skips cover Homebrew, features absent in v19 and an inapplicable package rename. |
| Registry | At preflight all nine packages served 20.3.2 as latest. None served 20.4.0. |

The release build produced Apple Silicon executable `a88ec80346e0`. Its full CLI schema matched the benchmark executable `e9d981b1d2e2` apart from the executable path. The [timings and research sessions](../../../../docs/GH_CLI_VS_OCTOCODE_V20.md) apply to the benchmark executable.

### Runtime coverage

| Target | Result on the packed binary |
|---|---|
| macOS ARM64 | Passed the smoke test, clean installation, contract fingerprint check, CLI and stdio MCP calls, upgrades and rollbacks. |
| Linux ARM64, glibc and musl | Passed smoke tests in Debian Bookworm and Alpine guests. AlmaLinux 8 passed version and full schema checks with glibc 2.28. |
| Linux x64, glibc and musl | Passed CLI checks under QEMU in Debian and Alpine guests, plus version and schema checks with AlmaLinux 8 libraries. Native x64 and warm server operation remain unverified. |
| Intel macOS | Static checks passed. This Apple Silicon host lacks Rosetta. No Intel runtime result. |
| Windows ARM64 and x64 | Static checks passed for both packages. No Windows runner was available. |

### Issues found during preflight

- The first gate run exposed a missing schema during a concurrent configuration rebuild. The build now prepares the replacement before swapping files. Removing an obsolete lint exception cleared the next failure.
- One offline Dependabot walk mixed a first page recorded on 12 December with continuations from 28 December. We preserved the old recordings and refreshed that listing together. Both the offline and live walks passed the original order and uniqueness checks.
- The smoke test mistook the graph-only Vue and Svelte provider for an unknown parser. It now verifies that provider separately and requires all nine structural parsers. The unchanged package passed the corrected check. All 135 native script tests passed.

## Benchmark build · 28 December 2026

The installed native executable matched the host output for `20.4.0+9bcd0599` ([SHA-256 `e9d981b1d2e2`](../tool-efficiency/local-build/run.json)). The build used the sibling Core package. The initial published pin, 22.0.0, failed the contract check. The updated pin, 22.1.0, reproduced every generated JSON file and Rust header.

| Check | Result |
|---|---|
| [Behavior suite](../tool-efficiency/local-build/tools.csv) | 16 tools passed. All 48 additional malformed calls were rejected. |
| [Full offline suite and live subset](../tool-efficiency/local-build/run.json) | 62 offline cases, 682 calls and 1,440 checks. The live subset passed 33 cases, 235 calls and 478 checks. |
| [Contract comparison](../tool-efficiency/local-build/contract-checks.json) | 101 examples, 93 selectors, 630 valid inputs and 459 replies containing results. All 450 paired checks matched. |

The [benchmark](../../../../docs/GH_CLI_VS_OCTOCODE_V20.md) covers this host build. Only the research quality target passed. Uncached input, session time and tool calls exceeded their budgets. For two GitHub reads, startup met its target while CPU and peak memory exceeded theirs. The earlier gate and fleet measurements below describe a different executable.

## Earlier development build

Checked 28 December 2026 on macOS arm64 with Node 26.4.0. The tested workspace includes changes beyond `79f2146db`. The build identifies itself as `20.4.0+7b217d33`. The host binary SHA-256 is `43a275a0a8c0c28884f663684cd6cda0c814b328a944eb169c85a171eada7065`. This matches the executable in the [final 64-client comparison](../lsp-latency/fleet.md#final-gate-build).

## Verification results

| Area | Result | Evidence |
|---|---|---|
| Release gates | [18/18 passed](gates.csv) | 11,886 Rust tests plus 632 process-isolated tests. Core, configuration, launcher, graph, docs, skills, lint and both cross-target checks passed. |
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
| lspSearch | 72 | 46 | 39 | 8 | callees, callers, definition, diagnostic, documentSymbols, `hover`, implementation, references, subtypes, supertypes, typeDefinition, workspaceSymbol | content, files |
| securityCheck | 21 | 19 | 18 | 6 | advisory, commit, package, repository, url | details, summary |
| graphBuild | 8 | CLI | — | 0 | — | — |
| graphQuery | 38 | CLI | — | 4 | callees, callers, candidates, cochange, cycles, dependents, deps, diagnostics, drift, find, hubs, impact, issues, map, node, path, stale, stats, symbols, unresolved, walk, witnesses | details, files, modules, summary |

The CLI listed 14 tools in this workspace. The configured MCP session listed nine. The full MCP preset enabled the four local tools and cloning, bringing the two inventories into agreement. The [availability rules](../../../../docs/CONFIGURATION.md#tool-availability-cli-and-mcp) explain prerequisites and preset behavior. The graph commands run through the companion graph package. These checks do not cover every saved-graph server command, browser integration or editor UI.

The suite checked Core's supplied CLI query schemas and MCP listing schemas against their respective runtime representations. The listed schema omits some rarely sent fields. Read output definitions with `schema <tool> --view output` or the MCP resource `octocode://contract/output/<tool>`. The suite also exercised disabled tools, malformed envelopes, redaction, Unicode pagination, stale cursors and recovery.

### Classification

Live model discovery returned two models. A two-excerpt text preview planned one request. Text evaluation used a local provider. A separate image check sent the repository icon to a loopback fixture and verified the encoded image and the returned answer mapping. Memory-only storage correctly refused persistent image capture. No evidence went to a paid classifier. This verifies request construction and response handling. Model accuracy, remote inference latency and billing remain unmeasured.

### Concurrent language servers

The [existing performance data](../lsp-latency/gate-samples.csv) applies to the same binary. This check did not repeat those timings. All 768 shared first and repeat calls matched the serial reference. Median round time changed from 17.0 to 17.9 seconds under normal load and from 27.3 to 26.5 seconds with 16 CPU workers. The lone isolated pair went from 50 to 51 first matches and 57 to 63 repeats out of 64. Peak sampled RSS increased from 19.2 to 24.0 GiB. Five Rust first calls reported Cargo package-cache waits. All four Kubernetes first calls were still loading packages.

Use a shared workspace server for compatible trusted sessions. Preserve isolation across trust boundaries. The performance target remains open for isolated memory, cold hovers and normal round time. The measurements used populated toolchain caches and scripted MCP clients.

## Release owner checklist

1. Run the [same package smoke checks](../../../octocode-native/docs/PUBLISHING.md#check-the-packages) on Intel macOS, Windows ARM64 and x64, and native Linux x64 with both glibc and musl. Match the [archive checksums](candidate-packages.csv).
2. Review the missed performance goals in the [benchmark](../../../../docs/GH_CLI_VS_OCTOCODE_V20.md#latest-paid-comparison) and the [language-server results](../lsp-latency/fleet.md#how-to-reproduce). Repeat affected checks if release inputs change.
3. When the owner authorizes publication, follow [canary and promotion](../../../octocode-native/docs/PUBLISHING.md#canary-and-promotion). Verify all eight platform versions on npm before publishing the launcher. Test a clean registry install and retain the previous version for rollback.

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
