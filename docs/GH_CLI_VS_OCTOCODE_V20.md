# GitHub CLI versus Octocode 20

Octocode 20 (`@octocodeai/octocode-mcp` 20.4.0) answers multi-step GitHub and package research questions with fewer uncached input tokens, smaller tool payloads, and lower turn time than direct `gh` CLI shell sessions, at equal answer quality and evidence depth.

| Audience | Start here |
| --- | --- |
| **Users** connecting an agent to GitHub and registries | [Headline results](#headline-results) · [Octocode 19.1.0 versus 20.4.0](#octocode-1910-versus-2040) · [Why the flows differ](#why-the-flows-differ) · [Benchmark flows side by side](#benchmark-flows-side-by-side) · [Query patterns to keep](#query-patterns-to-keep) |
| **Developers** changing contracts, native tools, or the harness | [Optimization progression](#optimization-progression) · [Harness architecture](#harness-architecture) · [Run and reproduce](#run-and-reproduce) · [Benchmark reference map](#benchmark-reference-map) |

## Headline results

On the full 30-question persistent GitHub benchmark (`gemini-custom/gemini-4-carbon:low`, one continuous 30-turn conversation per arm, 60 blind judgments split across `gemini-4-carbon:low` and `gemini-4-neon:low`), Octocode 20 MCP (`v20`) outperformed `gh` CLI on input cost, payload volume, and speed while matching quality and evidence depth. Raw ledgers live under [`packages/octocode-benchmark/results/tool-efficiency/`](../packages/octocode-benchmark/results/tool-efficiency/isolation-tools.md#paired-30-question-carbon-check): [summary](../packages/octocode-benchmark/results/tool-efficiency/octo-carbon-summary.csv), [paired deltas](../packages/octocode-benchmark/results/tool-efficiency/octo-carbon-pairs.csv), [per-call actions](../packages/octocode-benchmark/results/tool-efficiency/octo-carbon-actions.csv), and [blind reviews](../packages/octocode-benchmark/results/tool-efficiency/octo-carbon-reviews.csv).

| Metric (30 paired questions) | `gh` CLI | Octocode `v20` MCP | Magnitude (`gh` vs `v20`) | Change (`v20` vs `gh`) |
| --- | ---: | ---: | --- | ---: |
| Uncached input tokens | 747,373 | 627,930 | `████████████████` vs `█████████████░░░` | −119,443 (−16.0%) |
| Follow-up fresh tokens (`laterFresh`) | 593,012 | 491,357 | `████████████████` vs `█████████████░░░` | −101,655 (−17.1%) |
| First-request fresh tokens (`firstFresh`) | 154,361 | 136,573 | `████████████████` vs `██████████████░░` | −17,788 (−11.5%) |
| Returned tool payload | 910.1 kB | 781.4 kB | `████████████████` vs `██████████████░░` | −128.8 kB (−14.1%) |
| Median turn time | 66.23 s | 64.93 s | `████████████████` vs `████████████████` | −1.30 s (−2.0%) |
| Total session wall time | 2,588 s | 2,381 s | `████████████████` vs `███████████████░` | −207 s (−8.0%) |
| Blind answer quality (`/ 10`) | 9.88 | 9.87 | `████████████████` vs `████████████████` | −0.02 |
| Blind evidence depth (`/ 5`) | 4.92 | 4.92 | `████████████████` vs `████████████████` | 0.00 |
| Unanimous claim support (both judges) | 28 / 30 (+2 split) | 28 / 30 (+2 split) | `███████████████░` vs `███████████████░` | 0 (0 unsupported) |
| Unanimous blind preference | 3 wins | 4 wins | `███░` vs `████` (14 ties, 9 splits) | +1 net win |
| Genuine tool errors | 2 / 119 (`exit != 0`) | 2 / 133 (`invalidInput`) | `██` vs `██` | 0 |

### File-read view mix across 187 `ghGetFileContent` queries

| Selected `view` | Queries | Share | Distribution | When the agent chose it |
| --- | ---: | ---: | --- | --- |
| `content` (exact lines & comments) | 126 | 67.4% | `███████████░░░░░` | Manifests, short windows, and comment-bearing declarations (`// Overload 1..13`) |
| `auto` (minified on 5+ line logic) | 48 | 25.7% | `████░░░░░░░░░░░░` | Multi-method classes and implementation bodies (`45` minified on wire) |
| `symbols` (declaration outline) | 13 | 7.0% | `█░░░░░░░░░░░░░░░` | Scouting large type or module layouts before targeted `ranges` reads |

### Optimization progression

Earlier MCP builds spent fewer tokens on turn openings than `gh` CLI, then gave back the savings on verbose startup prose, ungrouped single-span reads, and full-file rereads. Tightening the contract across five iterations moved MCP from `+48.1%` uncached input overhead to `−16.0%` savings.

| Benchmark series | Scope | `gh` CLI | Octocode `v20` | vs `gh` CLI | Overhead / savings (`│` = parity) | Ledger |
| --- | --- | ---: | ---: | ---: | --- | --- |
| 1. Original baseline | 40 pairs (20Q × 2 models) | 381,231 | 564,500 | +48.1% | `░░░░░░░░░░░░░░░░│████████████████` | [`previous.csv`](../packages/octocode-benchmark/results/first-run/previous.csv) |
| 2. Short startup guide | 40 pairs (20Q × 2 models) | 405,787 | 460,214 | +13.4% | `░░░░░░░░░░░░░░░░│█████░░░░░░░░░░░` | [`first-run`](../packages/octocode-benchmark/results/first-run/README.md) |
| 3. Targeted discovery | 40 pairs (20Q × 2 models) | 359,072 | 392,439 | +9.3% | `░░░░░░░░░░░░░░░░│███░░░░░░░░░░░░░` | [`results`](../packages/octocode-benchmark/results/README.md) |
| 4. Shared scope + grouped `ranges` | 60 pairs (30Q × 2 models) | 197,219 | 204,260 | +3.6% | `░░░░░░░░░░░░░░░░│█░░░░░░░░░░░░░░░` | [`selection.md`](../packages/octocode-benchmark/results/tool-efficiency/selection.md) |
| 5. `view:"auto"` + tree absence | 30 persistent pairs (`Carbon:low`) | 747,373 | 627,930 | −16.0% | `░░░░██████░░░░░░│░░░░░░░░░░░░░░░░` | [`isolation-tools.md`](../packages/octocode-benchmark/results/tool-efficiency/isolation-tools.md#paired-30-question-carbon-check) |

Different question counts and models have different absolute token baselines; compare each row against its paired `gh` CLI control from the same run.

---

## Octocode 19.1.0 versus 20.4.0

Compared with the last published TypeScript release (`octocode-mcp@19.1.0`), `@octocodeai/octocode-mcp@20.4.0` replaces the Node/TypeScript runtime and YAML replies with one Rust binary, preset-scoped MCP tool catalogs, and compact JSON + line-numbered source views ([upgrade guide](V20.md#one-rust-engine)).

### Startup MCP surface (`initialize` + `tools/list`)

`octocode-mcp@19.1.0` shipped 9 tools (mixing local, LSP, graph, and GitHub schemas) totaling **18,414 `o200k_base` tokens** (`84,367` B) on every session handshake, plus required `goal` and `reasoning` strings on every query item. Octocode 20.4.0 cuts the default GitHub preset to **4,700 tokens** (`18,886` B, **3.92× smaller**) and fits all 13 `full`-preset tools in **9,402 tokens** (`38,065` B, **1.96× smaller** despite 4 additional tools).

| Server build & preset | Exposed tools | `initialize` | `tools/list` | Total startup surface | Magnitude (`o200k_base` tokens) |
| --- | ---: | ---: | ---: | ---: | --- |
| `octocode-mcp@19.1.0` (last v19 default) | 9 | 323 tok | 18,091 tok | 18,414 tok (`84.4 kB`) | `████████████████████` |
| `@octocodeai/octocode-mcp@20.4.0` (`full` preset) | 13 | 125 tok | 9,277 tok | 9,402 tok (`38.1 kB`) | `██████████░░░░░░░░░░` (−48.9%) |
| `@octocodeai/octocode-mcp@20.4.0` (GitHub preset) | 7 | 105 tok | 4,595 tok | 4,700 tok (`18.9 kB`) | `█████░░░░░░░░░░░░░░░` (−74.5%) |

### Per-call memory, reply size, and CPU (`v19.1.0` → `v20.4.0`)

Across matched calls on the same machine ([full table](V20.md#cost-per-tool-call)), the Rust engine cuts server peak RSS by **3×–4×** and shrinks reply characters across GitHub, package, and local readers.

| Tool call (`v20` · *`v19`*) | First-call CPU (`v19 → v20`) | Peak RSS (`v19 → v20`) | RSS magnitude | Reply chars (`v19 → v20`) |
| --- | ---: | ---: | --- | ---: |
| `ghGetFileContent` lines 1–120 · *`ghGetFileContent`* | 2,088M → 40M (**52× less**) | 98 → 27 MB | `████████████████` → `████░░░░` | 3,421 → 3,278 |
| `ghStructure` tree · *`ghSearch` tree* | 2,096M → 35M (**60× less**) | 97 → 27 MB | `████████████████` → `████░░░░` | 1,030 → 299 (**3.4× smaller**) |
| `ghGetHistoryItem` PR · *`ghGetHistoryItem` pullRequest* | 2,074M → 59M (**35× less**) | 99 → 28 MB | `████████████████` → `█████░░░` | 3,309 → 545 (**6.1× smaller**) |
| `artifactSearch` resolve · *`npmSearch` packageName* | 2,085M → 55M (**38× less**) | 99 → 27 MB | `████████████████` → `████░░░░` | 781 → 222 (**3.5× smaller**) |
| `ghSearchRepo` top 10 · *`ghSearch` repositories* | 2,162M → 68M (**32× less**) | 99 → 28 MB | `████████████████` → `█████░░░` | 6,331 → 1,503 (**4.2× smaller**) |
| `localFetch` lines 1–120 · *`localGetFileContent`* | 369M → 7.9M (**47× less**) | 79 → 24 MB | `█████████████░░░` → `████░░░░` | 5,215 → 4,497 |

---

## Why the flows differ

In a `gh` CLI session, an agent writes shell pipelines (`gh api`, `jq`, `base64 -d`, `nl -ba`, `sed`, `rg`), discovers REST pagination or GraphQL field shapes by trial, and carries raw JSON or whole-file slices in conversation history. In `v19.1.0`, every call carried an 18.4k-token catalog, per-row `goal`/`reasoning` text, and verbose YAML output. In Octocode `v20`, one Rust binary validates the query, resolves package-to-commit identity, deduplicates shared batch headers, numbers lines, strips non-doc comments on `view:"auto"`, and returns executable `next` cursors.

```mermaid
flowchart LR
  subgraph GH["gh CLI (shell pipelines)"]
    G1["gh search / gh api"] --> G2["base64 -d | nl -ba | sed"]
    G2 --> G3["Whole slices in history"]
  end
  subgraph V19["octocode-mcp 19.1.0 (Node + YAML)"]
    N1["18,414-tok startup"] --> N2["goal + reasoning per row"]
    N2 --> N3["Verbose YAML + 98 MB RSS"]
  end
  subgraph OC["@octocodeai/octocode-mcp 20.4.0 (Rust)"]
    O1["artifactSearch + ghStructure tree"] --> O2["ghGetFileContent batch: ranges + view:'auto'"]
    O2 --> O3["Executable next cursor (unread gaps only)"]
  end
```

```mermaid
flowchart TB
  Q["Research question"] --> ART["artifactSearch (resolve) -> owner, repo, commitSha, dir"]
  Q --> CODE["ghSearchCode -> candidate paths + matchedLines"]
  Q --> HIST["ghGetHistoryItem -> explicit sections (files, patches, reviews)"]
  ART --> TREE["ghStructure (tree @ commitSha) -> bounds directory / proves absence"]
  TREE --> READ["ghGetFileContent (up to 5 queries, shared ref, ranges + view:'auto')"]
  CODE --> READ
  HIST --> READ
  READ --> ANS["Pinned answer (commitSha + path:start-end + exhausted next.input)"]
  HIST --> ANS
```

| Research step | `gh` CLI | Octocode `v20` MCP | Effect in 30Q run |
| --- | --- | --- | --- |
| **Package to source commit** | `npm view` + `gh api repos/.../tags` + commit lookup | `artifactSearch` (`operation:"resolve"`) returns `owner`, `repo`, `commitSha`, `repositoryDirectory`, and `verification` in one call | `Q16` finished 129.2 s faster and won unanimously |
| **Multi-file reads at one revision** | Separate `gh api .../contents/<path>?ref=<sha>` pipelines per file | One `ghGetFileContent` call hoists `owner`, `repo`, and `ref` across up to 5 `queries[]` with `ranges` | 187 file queries fit into 76 MCP calls (2.46 queries/call) |
| **Large implementation bodies** | Full source with blank lines, indentation, and inline comments | `view:"auto"` keeps line numbers, signatures, literals, and docstrings while stripping blank lines, indent, and prose comments | 48 / 187 reads used `auto` (45 minified on wire) |
| **Negative / absence claims** | Code search alone (misses unindexed files and ref drift) or ad hoc tree walks | `ghStructure` (`operation:"tree"`) at `commitSha` bounds the directory before literal `matchString` scans | `Q2` moved from an earlier loss to a unanimous 10/10 win |
| **Pull-request diffs and reviews** | Separate PR metadata, files, patch, and review endpoints | `ghGetHistoryItem` projects `sections:["files","patches","reviewComments"]` with `include` / `reviewPath` | `Q6`, `Q17`, and `Q26` saved 68k–75k uncached tokens each |

---

## Benchmark flows side by side

Each case below comes from the 30-question paired run ([`octo-carbon-pairs.csv`](../packages/octocode-benchmark/results/tool-efficiency/octo-carbon-pairs.csv)).

### Flow 1: Proving an export does not exist (`Q2`, unanimous `v20` win, −14.7 s)

**Task:** Prove whether `@sindresorhus/is` exports `isQuantumSuperposition` at its current head revision, without relying on default-branch search indexing alone.

- **`gh` CLI path:** Resolved repository metadata, ran `gh api` against tree and file contents through shell filters, and manually verified `package.json` and `source/index.ts`.
- **Octocode `v20` path:**
  1. `artifactSearch` (`resolve`) + `ghStructure` (`operation:"tree"`, `ref: commitSha`) listed the exact repository layout (`source/` contains only `index.ts`, `types.ts`, and `utilities.ts`).
  2. One batched `ghGetFileContent` call read `package.json` (`view:"content"`, confirming zero runtime `dependencies` and `./distribution/index.js` export), scanned `source/index.ts` with `matchString:["Quantum","Superposition"]` (`caseMode:"insensitive"`, `regexEngine:"literal"`), read `source/utilities.ts` (`3` lines), and outlined `source/types.ts` (`view:"symbols"`).
  3. Both blind judges preferred `v20` (`10/10` quality, `5/5` depth), citing the closed bounding chain (`package.json` runtime dependencies + `tsconfig.json` `rootDir` + exhaustive `source/` scan at `e9c026c6...`).

### Flow 2: Cross-repository dependency chain (`Q16`, unanimous `v20` win, −129.2 s)

**Task:** Trace ESLint's default JavaScript parser from `eslint/eslint` into its upstream monorepo package and lower-level parser dependency.

- **`gh` CLI path:** Combined `gh api` raw manifest fetches with `npm view` and code searches across `eslint/eslint` and `eslint/js` (`190.4 s` wall time).
- **Octocode `v20` path:** Chained `ghGetFileContent` on `eslint/eslint` `package.json` + `lib/languages/js/index.js` → `artifactSearch` (`resolve` on `espree`) → `ghGetFileContent` on `eslint/js` `packages/espree/package.json` and `packages/espree/lib/espree.js` at pinned `commitSha` (`61.2 s` wall time, `+1.0` depth lead).

### Flow 3: Comment-bearing overloads plus large class logic (`Q21`, tie at 10/10, −5,123 B)

**Task:** Inspect all 13 `createAgent` TypeScript overloads in `libs/langchain/src/agents/index.ts` (delimited by `// Overload 1` … `// Overload 13` comments) and trace state graph assembly across `ReactAgent.ts` (~730 lines).

- **Why earlier prompt defaults failed:** Turning server-wide minification on by default strips single-line `// Overload N` comments needed to cite overload boundaries, while describing `content` as required for all quotes caused agents to avoid `view:"auto"` (`0 / 194` calls).
- **Octocode `v20` contract split:** `ghGetFileContent` states `5+ code lines: view:"auto" (content: comments)` and `Bodies: ... + view:"auto" logic (content: quotes of comments)`. On `Q21`, the agent kept `view:"content"` on `index.ts` (preserving `// Overload 1..13`) and switched to `view:"auto"` on `ReactAgent.ts` (`ranges: 185–350, 390–730`), saving 5,123 payload bytes and 1,235 uncached input tokens with zero reread overlap.

### Flow 4: Heavy history and multi-span investigations (`Q6`, `Q17`, `Q26`)

| Question | Workload | Uncached token delta (`v20 - gh`) | Wall time delta (`v20 - gh`) | Payload delta |
| --- | --- | ---: | ---: | ---: |
| `Q6` | Multi-file history and source verification | −72,555 | −27.0 s | −5,093 B |
| `Q17` | Release comparison and commit narrowing | −68,269 | −270.6 s | −5,980 B |
| `Q26` | Scoped pull-request patch and test inspection | −75,278 | +35.1 s | −10,049 B |

### Flows where `gh` CLI edged ahead (`Q5`, `Q9`, `Q30`)

- On `Q5`, `Q9`, and `Q30`, `v20` still reduced payload bytes on two of the three turns (`−10,185 B` on `Q5`, `−17,244 B` on `Q30`), while judges gave `gh` CLI a `0.5`-point edge on a secondary citation detail (`9.5` vs `10.0` on `Q5` and `Q30`, `4.5` vs `5.0` depth on `Q9`).
- Two of 133 `v20` calls (`Q4` and `Q8`, `1.5%`) hit `invalidInput` on first-attempt selector combinations (`view:"symbols"` combined with `matchString`) and self-corrected on the next call using the returned validation message.

---

## Query patterns to keep

1. **Share scope and group intervals in one call:** Place `owner`, `repo`, and `ref` at the top level of `ghGetFileContent` when reading up to 5 files at the same commit, and group multiple spans of one file under `ranges:[{"startLine":10,"endLine":40},{"startLine":90,"endLine":130}]` ([measured token comparison](../packages/octocode-benchmark/results/tool-efficiency/README.md#choosing-the-request)).
2. **Use `view:"auto"` on 5+ line code logic; keep `view:"content"` for comment or indentation quotes:** `view:"auto"` preserves line numbers, declarations, string literals, and docstrings while shrinking code bodies; `view:"symbols"` outlines declarations alone (never combine `view:"symbols"` with `matchString`).
3. **Bound absence with `ghStructure` at a pinned `commitSha`:** `ghSearchCode` indexes default-branch files under 384 KiB and cannot prove repository-wide absence on its own. List the directory tree at `ref: commitSha`, then scan candidate files with literal `matchString`.
4. **Select explicit `sections` on `ghGetHistoryItem`:** Omitting `sections` returns a compact metadata summary row without the issue or PR body. Request `sections:["body","comments"]` for issues, `sections:["files"]` for changed paths, or `sections:["patches"]` with `include` / `matchString` for diff lines.
5. **Follow top-level `next.input` to exhaustion on totals or `"every"` claims:** Top-level `next` continues an unfinished page; row-level `related[]` is optional follow-up navigation ([continuation contract](TOOL_DATA_CONTRACT.md#executable-continuations)).

---

## Harness architecture

Developers can run the benchmark across Codex (`gpt-*`), Antigravity (`gemini-*`), or Octocode CLI RPC (`provider/model[:thinking]`) through [`packages/octocode-benchmark/scripts/agent.mjs`](../packages/octocode-benchmark/scripts/agent.mjs). Every lane runs in a private home, private tool cache, and hash-verified native binary copy so concurrent `dev e2e` or user sessions never share warm worker memory or sockets.

```mermaid
flowchart TB
  Q["Question bank (Q1..Q30 or G01..G20)"] --> GH["agent.mjs <round> <model> gh --session"]
  Q --> V19["agent.mjs <round> <model> v19 --session"]
  Q --> V20["agent.mjs <round> <model> v20 --session"]
  BIN["round/build.json (pinned octocode-mcp + SHA-256)"] --> V20
  GH --> GOUT["gh/session/{Q*.md, Q*.json, events.jsonl, metrics.json}"]
  V19 --> V19OUT["v19/session/{Q*.md, Q*.json, events.jsonl, metrics.json}"]
  V20 --> VOUT["v20/session/{Q*.md, Q*.json, events.jsonl, metrics.json}"]
  V20 -. "session end" .-> DRAIN["workers.mjs drainServer (private socket only)"]
  GOUT --> J["agent.mjs <round> <judge-model> judge <id> <X.md> <Y.md>"]
  V19OUT --> J
  VOUT --> J
  KEY["Private answer key (withheld from researchers)"] --> J
  J --> CSV["octo-carbon-{summary,pairs,actions,reviews}.csv"]
```

- **Isolation invariants ([`HARNESS.md`](../packages/octocode-benchmark/HARNESS.md)):**
  - `gh` lanes get shell access to `gh` CLI with MCP disabled (`OCTOCODE_MCP=0`, `--tools bash`).
  - `v19` (`octocode-mcp@19.1.0`) and `v20` (`@octocodeai/octocode-mcp@20.4.0`) lanes disable shell tools (`--no-builtin-tools`, `exposure:"direct"`) and run in private `HOME`/`TMPDIR` caches; `v20` copies and SHA-256-verifies `cache/octocode-mcp` against `round/build.json`.
  - Blind `judge` runs run with `--no-tools` in a clean temp directory containing only the question, private answer key (when supplied), and anonymized `X` / `Y` answers in randomized order.
  - Incomplete sessions stay separate from completed 30-question series; missing turns are never backfilled with a different model.
- **Exact telemetry ([`metrics.mjs`](../packages/octocode-benchmark/scripts/metrics.mjs), [`overlap.mjs`](../packages/octocode-benchmark/scripts/overlap.mjs), [`diagnostics.mjs`](../packages/octocode-benchmark/scripts/diagnostics.mjs)):**
  - Reconciles per-request `input`, `cached`, `uncached` (`firstFresh` + `laterFresh`), and `output` tokens.
  - Tracks `defaultView`, `contentView`, `autoView`, `compactView`, `symbolsView`, `minified` wire responses, unique source coordinates (`owner/repo@commitSha:path:line`), `overlappingLines`, and `patchOverlap`.
  - Audits `invalidInput`, `notFound`, `empty`, `partialReasons`, and followed `cursor` continuations without leaking repository text or secrets into CSVs.

## Run and reproduce

```bash
dev() { node skills-dev/octocode-dev/scripts/dev.mjs "$@"; }

# 1. Build the host binary and verify all 16 tools offline and live (CLI + stdio MCP)
OCTOCODE_LANE=bench dev build:dev
OCTOCODE_LANE=bench dev e2e --tier all --offline
OCTOCODE_LANE=bench dev e2e --tier all

# 2. Run the focused benchmark harness and worker-isolation tests (71 checks)
node --test skills-dev/octocode-dev/scripts/{github-bench-agent,github-bench-metrics,e2e-workers}.test.mjs

# 3. Pin the built binary into a fresh round under .octocode/tmp/<round>/
OCTOCODE_LANE=bench dev pin

# 4. Run persistent paired research sessions (gh CLI, Octocode v19.1.0, or Octocode v20)
node packages/octocode-benchmark/scripts/agent.mjs .octocode/tmp/bench-round \
  gemini-custom/gemini-4-carbon:low gh --session packages/octocode-benchmark/questions/G{01..20}.md
node packages/octocode-benchmark/scripts/agent.mjs .octocode/tmp/bench-round \
  gemini-custom/gemini-4-carbon:low v20 --session packages/octocode-benchmark/questions/G{01..20}.md

# 5. Run a blind judge on randomized answer pairs (no tools, no repo access)
node packages/octocode-benchmark/scripts/agent.mjs .octocode/tmp/bench-round \
  gemini-custom/gemini-4-neon:low judge G01 \
  .octocode/tmp/bench-round/gemini-custom__gemini-4-carbon-low/gh/session/G01.md \
  .octocode/tmp/bench-round/gemini-custom__gemini-4-carbon-low/v20/session/G01.md
```

## Benchmark reference map

| Resource | Path | Purpose |
| --- | --- | --- |
| Benchmark overview & `G01`–`G20` prompts | [`packages/octocode-benchmark/README.md`](../packages/octocode-benchmark/README.md) | Question bank, local source checks, and study index |
| Headless runner specification | [`packages/octocode-benchmark/HARNESS.md`](../packages/octocode-benchmark/HARNESS.md) | Binary pinning, lane isolation, persistent vs single-question rules |
| Interactive benchmark skill | [`packages/octocode-benchmark/SKILL.md`](../packages/octocode-benchmark/SKILL.md) | Orchestrating paired research and blind evaluation runs |
| Tool, security, and skill checks | [`packages/octocode-benchmark/CHECKS.md`](../packages/octocode-benchmark/CHECKS.md) | Behavioral gates beyond automated unit tests |
| Agent & RPC launchers | [`packages/octocode-benchmark/scripts/agent.mjs`](../packages/octocode-benchmark/scripts/agent.mjs) · [`octocode.mjs`](../packages/octocode-benchmark/scripts/octocode.mjs) · [`workers.mjs`](../packages/octocode-benchmark/scripts/workers.mjs) | Isolated Codex, Antigravity, and Octocode `--mode rpc` execution + private socket drain |
| Telemetry & overlap analyzers | [`packages/octocode-benchmark/scripts/metrics.mjs`](../packages/octocode-benchmark/scripts/metrics.mjs) · [`overlap.mjs`](../packages/octocode-benchmark/scripts/overlap.mjs) · [`diagnostics.mjs`](../packages/octocode-benchmark/scripts/diagnostics.mjs) | Token split (`firstFresh`/`laterFresh`), `view:"auto"` / line-overlap tracking, and error classification |
| Batch, view, and `matchString` microbenchmarks | [`packages/octocode-benchmark/results/tool-efficiency/README.md`](../packages/octocode-benchmark/results/tool-efficiency/README.md) | Token cost of grouped `ranges`, `view:"auto"`, and `matchString` arrays |
| Worker isolation, 16-tool audit, & 30Q Carbon check | [`packages/octocode-benchmark/results/tool-efficiency/isolation-tools.md`](../packages/octocode-benchmark/results/tool-efficiency/isolation-tools.md) | Warm-worker isolation proof, all-16-tool failure table, and 30Q paired Carbon results |
| Earlier 20Q & 30Q Codex studies | [`results/README.md`](../packages/octocode-benchmark/results/README.md) · [`final-research.md`](../packages/octocode-benchmark/results/tool-efficiency/final-research.md) · [`selection.md`](../packages/octocode-benchmark/results/tool-efficiency/selection.md) | Historical Astra and Sol progression from `+48.1%` to `+3.57%` |
| End-to-end tool verification runner | [`skills-dev/octocode-dev/scripts/e2e.mjs`](../skills-dev/octocode-dev/scripts/e2e.mjs) | 61 CLI + stdio MCP cases (1,298 checks) across all 16 tools and 8 package registries |
