# GitHub research benchmark

Compare coding agents answering the same multi-step GitHub and package research questions with direct `gh` CLI shell commands or Octocode over MCP (`octocode-mcp@19.1.0` and `@octocodeai/octocode-mcp@20.4.0`). Keep one conversation per side across the full question list. Researchers choose their own search strategy. Independent LLM judges compare anonymous answers (`X` and `Y` in randomized order) against primary sources without repository or tool access.

[gh CLI vs Octocode 20 guide](../../docs/GH_CLI_VS_OCTOCODE_V20.md) · [30Q Carbon & 16-tool check](results/tool-efficiency/isolation-tools.md) · [Microbenchmarks](results/tool-efficiency/README.md) · [Run the benchmark](SKILL.md) · [Headless harness](HARNESS.md#run-two-persistent-agents) · [Astra and Sol on 30 questions](results/research-recovery/README.md) · [Previous comparison](results/research-value-30/README.md) · [Earlier Astra sessions](results/persistent-30/README.md) · [20 fresh questions](results/README.md) · [Judge instructions](instructions/judge.md)

## Latest comparison: gh CLI versus Octocode 20

Across 30 persistent questions on `gemini-custom/gemini-4-carbon:low` with 60 blind judgments (`gemini-4-carbon:low` and `gemini-4-neon:low`), Octocode 20 MCP (`v20`) reduced uncached input tokens by **16.0%**, follow-up fresh tokens by **17.1%**, returned payload bytes by **14.1%**, and total session wall time by **8.0%** while matching quality and evidence depth ([summary](results/tool-efficiency/octo-carbon-summary.csv) · [pairs](results/tool-efficiency/octo-carbon-pairs.csv) · [actions](results/tool-efficiency/octo-carbon-actions.csv) · [reviews](results/tool-efficiency/octo-carbon-reviews.csv)).

| Metric (30 persistent questions, `Carbon:low`) | `gh` CLI | Octocode `v20` | Magnitude (`gh` vs `v20`) | `v20` change |
| --- | ---: | ---: | --- | ---: |
| Uncached input tokens (`input - cached`) | 747,373 | 627,930 | `████████████████` vs `█████████████░░░` | −119,443 (−16.0%) |
| Follow-up fresh tokens (`laterFresh`) | 593,012 | 491,357 | `████████████████` vs `█████████████░░░` | −101,655 (−17.1%) |
| First-request fresh tokens (`firstFresh`) | 154,361 | 136,573 | `████████████████` vs `██████████████░░` | −17,788 (−11.5%) |
| Returned tool payload | 910.1 kB | 781.4 kB | `████████████████` vs `██████████████░░` | −128.8 kB (−14.1%) |
| Median / total wall time | 66.2 s / 2,588 s | 64.9 s / 2,381 s | `████████████████` vs `███████████████░` | −1.3 s / −207 s (−8.0%) |
| Blind quality / depth (60 verdicts) | 9.88 / 4.92 | 9.87 / 4.92 | `████████████████` vs `████████████████` | Parity (−0.02 / 0.00) |
| Unanimous claim support | 28 / 30 (+2 split) | 28 / 30 (+2 split) | `███████████████░` vs `███████████████░` | 0 unsupported |
| Unanimous blind preference | 3 wins | 4 wins | `███░` vs `████` (14 ties, 9 splits) | +1 net win (`Q2` flipped) |

### Progression across iterations

Tightening startup discovery, shared batch scope, grouped `ranges`, `view:"auto"` guidance, and tree-bounded absence checks moved Octocode MCP from `+48.1%` uncached input overhead against paired `gh` CLI sessions to `−16.0%` savings:

| Benchmark series | Scope | vs `gh` CLI | Overhead / savings (`│` = parity with `gh` CLI) | Study |
| --- | --- | ---: | --- | --- |
| 1. Original baseline | 40 pairs (20Q × 2 models) | +48.1% | `░░░░░░░░░░░░░░░░│████████████████` | [previous.csv](results/first-run/previous.csv) |
| 2. Short startup guide | 40 pairs (20Q × 2 models) | +13.4% | `░░░░░░░░░░░░░░░░│█████░░░░░░░░░░░` | [first-run](results/first-run/README.md) |
| 3. Targeted discovery | 40 pairs (20Q × 2 models) | +9.3% | `░░░░░░░░░░░░░░░░│███░░░░░░░░░░░░░` | [results](results/README.md) |
| 4. Shared scope + grouped `ranges` | 60 pairs (30Q × 2 models) | +3.6% | `░░░░░░░░░░░░░░░░│█░░░░░░░░░░░░░░░` | [selection](results/tool-efficiency/selection.md) |
| 5. Octocode 20.4 (`view:"auto"` + tree absence) | 30 persistent pairs (`Carbon:low`) | −16.0% | `░░░░██████░░░░░░│░░░░░░░░░░░░░░░░` (savings) | [isolation-tools](results/tool-efficiency/isolation-tools.md#paired-30-question-carbon-check) |

### How the three flows differ

```mermaid
flowchart LR
  subgraph GH["gh CLI (shell pipelines)"]
    G1["gh api / search"] --> G2["base64 -d | nl | sed"]
    G2 --> G3["Whole slices in history"]
  end
  subgraph V19["octocode-mcp 19.1.0 (Node + YAML)"]
    N1["18,414-tok startup"] --> N2["goal + reasoning per row"]
    N2 --> N3["Verbose YAML + 98 MB RSS"]
  end
  subgraph V20["@octocodeai/octocode-mcp 20.4.0 (Rust)"]
    O1["4,700-tok startup (-74.5%)"] --> O2["artifactSearch + ghStructure tree"]
    O2 --> O3["Batch ranges + view:'auto' (27 MB RSS)"]
  end
```

### Octocode 19.1.0 versus 20.4.0

| Dimension (`v19.1.0` last unscoped release vs `v20.4.0`) | `v19.1.0` | `v20.4.0` | Magnitude (`v19` vs `v20`) | Gain |
| --- | ---: | ---: | --- | ---: |
| Startup MCP surface (`o200k_base`) | 18,414 tok (9 tools) | 4,700 tok (7 tools) | `████████████████████` vs `█████░░░░░░░░░░░░░░░` | 3.92× smaller (−74.5%) |
| Full-preset MCP surface (`o200k_base`) | 18,414 tok (9 tools) | 9,402 tok (13 tools) | `████████████████████` vs `██████████░░░░░░░░░░` | 1.96× smaller (+4 tools) |
| Peak server RSS (`ghGetFileContent`) | 98 MB | 27 MB | `████████████████████` vs `██████░░░░░░░░░░░░░░` | 3.6× less RAM |
| First-call CPU (`ghGetFileContent` / `ghStructure`) | 2,088M–2,096M | 40M–35M | `████████████████████` vs `█░░░░░░░░░░░░░░░░░░░` | 52×–60× less CPU |
| Reply characters (`ghGetHistoryItem` / `ghSearchRepo`) | 3,309 / 6,331 | 545 / 1,503 | `████████████████████` vs `████░░░░░░░░░░░░░░░░` | 4.2×–6.1× smaller |

### Representative benchmark flows

| Flow | Question | Pattern | Outcome (`v20` vs `gh`) |
| --- | --- | --- | --- |
| **Bounded absence proof** | `Q2` (`@sindresorhus/is`) | `artifactSearch` (`resolve`) → `ghStructure` (`tree` at `commitSha`) → 1 batched `ghGetFileContent` over `package.json`, `source/index.ts`, `utilities.ts`, `types.ts` | Unanimous `v20` win (10/10, −14.7 s) |
| **Cross-repo provenance** | `Q16` (`eslint` → `espree` → `acorn`) | Manifest read → `artifactSearch` (`resolve`) → monorepo path at pinned `commitSha` | Unanimous `v20` win (+1.0 depth, −129.2 s) |
| **Comment headers + large class** | `Q21` (`createAgent` + `ReactAgent.ts`) | `view:"content"` preserves `// Overload 1..13` comments; `view:"auto"` minifies 545 lines of class logic | 10/10 tie, −5,123 B, 0 reread lines |
| **Multi-span & PR patches** | `Q6`, `Q17`, `Q26` | Explicit `ghGetHistoryItem` `sections:["files","patches"]` + grouped `ranges` | −68k to −75k uncached tokens each |

## Harness and reproduction

The [headless harness](HARNESS.md#run-two-persistent-agents) runs the 30-question series or the local `G01`–`G20` bank below across Octocode RPC (`provider/model[:thinking]`), Codex (`gpt-*`), or Antigravity (`gemini-*`). Keep fresh single-question [earlier results](results/README.md) separate from persistent runs, and keep incomplete sessions separate from completed 30-question series.

```mermaid
flowchart TB
  Q["Question bank (Q1..Q30 or G01..G20)"] --> GH["agent.mjs <round> <model> gh --session"]
  Q --> V19["agent.mjs <round> <model> v19 --session"]
  Q --> V20["agent.mjs <round> <model> v20 --session"]
  BIN["round/build.json (SHA-256 pinned octocode-mcp)"] --> V20
  GH --> J["Blind judge (--no-tools, randomized X/Y)"]
  V19 --> J
  V20 --> J
  J --> LEDGER["Summary, paired deltas, actions, and blind reviews CSVs"]
```

Keep the corresponding answer keys private from researchers. The [local source checks](answers.md) apply to `G01`–`G20`. [Local repository pins](local/README.md) and [release checks](CHECKS.md) are separate.

## Questions

| Prompt | Starting point | What the answer must establish |
|---|---|---|
| [G01](questions/G01.md) | npm p-limit | Release provenance, earlier fix, issue and asynchronous behavior |
| [G02](questions/G02.md) | GitHub CLI review | Original test gap, corrective commit and merge |
| [G03](questions/G03.md) | Chalk tags | Compare the releases and isolate a coercion change |
| [G04](questions/G04.md) | Requests run | Job evidence, pinned workflow and limits of inference |
| [G05](questions/G05.md) | Prettier issue | Merged implementation and exact regression output |
| [G06](questions/G06.md) | uv comparison anomaly | Locate the change and reconstruct ordering boundaries |
| [G07](questions/G07.md) | jq short commit | Resolve parentage and explain both compiler fixtures |
| [G08](questions/G08.md) | Ambiguous Rust viewer | Identify the right upstream and trace style, skip state and both file orders |
| [G09](questions/G09.md) | JavaScript CLI example | Disambiguate upstream, trace workflow gates and predict three version branches |
| [G10](questions/G10.md) | Scoped npm release | Resolve repository and directory, follow the executable and bound an absence claim |
| [G11](questions/G11.md) | ripgrep | Release comparison, bounded fallback and multiline regression |
| [G12](questions/G12.md) | fd | Review counterexample, outdated PR description and symlink filters |
| [G13](questions/G13.md) | Fuzzy finder | Distinguish implementation from integration and compute offsets before and after a fix |
| [G14](questions/G14.md) | Zod | Release versus merged behavior, object identity and test limits |
| [G15](questions/G15.md) | ESLint | Review suggestion versus overlapping fixes across passes |
| [G16](questions/G16.md) | Biome | Published executable, platform selection, override and exit status |
| [G17](questions/G17.md) | npm CLI | Trace three CI triggers through workspace manifests and generator |
| [G18](questions/G18.md) | Queue example | Disambiguate forks and trace suspended iteration and retention across three releases |
| [G19](questions/G19.md) | Go TOML | Trace an input through two revisions of the lexer, parser and tests |
| [G20](questions/G20.md) | Click | Reconcile conflicting commits, alias identity and normalized option roles |
