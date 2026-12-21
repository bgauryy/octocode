# GitHub research benchmark

Compare coding agents answering the same multi-step GitHub and package research questions with direct `gh` CLI shell commands, `octocode-mcp@19.1.0` (`v19`), or `@octocodeai/octocode-mcp@20.4.0` (`v20`) over MCP (`30` persistent questions/arm on `octocode --mode rpc` · `gemini-custom/gemini-4-carbon:low` · `120` `--no-tools` blind reviews).

![Octocode v20.4.0 Benchmark](../../assets/benchmark-v20.svg)

[Full benchmark, v20 upgrades & models](../../docs/GH_CLI_VS_OCTOCODE_V20.md) · [Models & references](../../docs/GH_CLI_VS_OCTOCODE_V20.md#models-used-setup--benchmark-references) · [30Q Carbon & 16-tool check](results/tool-efficiency/isolation-tools.md) · [Microbenchmarks](results/tool-efficiency/README.md) · [Run the benchmark](SKILL.md) · [Headless harness](HARNESS.md#run-two-persistent-agents) · [Astra and Sol on 30 questions](results/research-recovery/README.md) · [Previous comparison](results/research-value-30/README.md) · [Earlier Astra sessions](results/persistent-30/README.md) · [20 fresh questions](results/README.md) · [Judge instructions](instructions/judge.md)

## 30-question 3-way summary

Raw ledgers: [`octo-carbon-3way-summary.csv`](results/tool-efficiency/octo-carbon-3way-summary.csv) · [`octo-carbon-3way-questions.csv`](results/tool-efficiency/octo-carbon-3way-questions.csv) · [`octo-carbon-reviews.csv`](results/tool-efficiency/octo-carbon-reviews.csv) · [`octo-carbon-v19-reviews.csv`](results/tool-efficiency/octo-carbon-v19-reviews.csv).

| Category | Metric | `gh` CLI | `v19.1.0` MCP | `v20.4.0` MCP | `v20` vs `v19.1.0` | `v20` vs `gh` CLI |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| **Context** | Total context sent (`input`, 30Q) | 18,909,969 | 18,248,065 | **15,245,627** | **−3,002,438 (−16.5%)** | **−3,664,342 (−19.4%)** |
| | Avg context / request (`compactions`) | 126,913 (1) | 120,053 (2) | **106,613 (1)** | **−13,440 (−11.2%)** | **−20,300 (−16.0%)** |
| **Fresh & wire** | Uncached input (`input - cached`) | 747,373 | 931,181 | **627,930** | **−303,251 (−32.6%)** | **−119,443 (−16.0%)** |
| | Follow-up / first-request fresh | 593.0k / 154.4k | 763.4k / 167.7k | **491.4k / 136.6k** | **−35.6% / −18.6%** | **−17.1% / −11.5%** |
| | In-context tool payload | 910.1 kB | 1,405.9 kB | **781.4 kB** | **−624.5 kB (−44.4%)** | **−128.8 kB (−14.1%)** |
| **Speed** | 30-turn wall time (`session wall`) | 2,587 s (2,588 s) | 3,285 s (3,286 s) | **2,379 s (2,380 s)** | **−906 s (−27.6%)** | **−208 s (−8.0%)** |
| | Mean / median / P95 turn time | 86.2s / 66.2s / 240.0s | 109.5s / 80.4s / 303.4s | **79.3s / 64.9s / 206.8s** | **−27.6% / −19.2% / −31.8%** | **−8.0% / −2.0% / −13.8%** |
| | Fastest / slowest turn (`min` / `max`) | 26.7s / 333.4s | 31.8s / 386.2s | **22.9s / 278.0s** | **−28.1% / −28.0%** | **−14.3% / −16.6%** |
| **Calls & errors** | Model requests / tool calls (`sub-queries`) | 149 / 119 (255) | 152 / 160 (343) | **143 / 133 (273)** | **−9 req / −27 calls (−20.4% sub)** | **−6 req / +14 calls** |
| | Failed turns / genuine errors (`rate`) | 0/30 · 2 (1.68%) | 0/30 · 3 (1.88%) | **0/30 · 2 (1.50%)** | **−1 error (−0.38 pt)** | **0 (−0.18 pt)** |
| | Calls hitting 19 KB context-spill cap | 0 / 119 (0.0%) | 41 / 160 (25.6%) | **5 / 133 (3.8%)** | **−36 spills (6.8× fewer)** | +5 spills |
| **Quality & depth** | Blind quality / depth (60 verdicts/pair) | 9.88 / 4.92 | 9.83 / 4.73 | **9.87 / 4.92 (`gh`) · 9.87 / 4.83 (`v19`)** | **+0.04 qual · +0.11 depth** | Parity (−0.02 / 0.00) |
| | Unanimous support / blind wins vs `v20` | 28/30 · 3 wins | 26/30 · 2 wins | **28/30 (`gh`) · 27/30 (`v19`) · 9 & 4 wins** | **9–2 wins (4.5×)** | **4–3 wins (+1 net)** |
| **Surface & runtime** | Default startup surface (`o200k_base`) | n/a (shell) | 18,414 tok (9t) | **4,700 tok (7t)** | **3.92× smaller (−74.5%)** | `full` 13t: 9,402 tok |
| | Live 30Q session `RSS` / peak `RSS` | per-cmd proc | 140.1 MB / 98 MB | **11–33.5 MB / 27 MB** | **4.2×–12.7× lower RAM** | **32×–60× less CPU vs `v19`** |

## Questions

The [headless harness](HARNESS.md#run-two-persistent-agents) runs the 30-question series or the local `G01`–`G20` bank below across Octocode RPC (`provider/model[:thinking]`), Codex (`gpt-*`), or Antigravity (`gemini-*`). Keep fresh single-question [earlier results](results/README.md) separate from persistent runs, keep incomplete sessions separate from completed 30-question series, and keep answer keys private from researchers ([local source checks](answers.md) · [local pins](local/README.md) · [release checks](CHECKS.md) · [models & benchmark references](../../docs/GH_CLI_VS_OCTOCODE_V20.md#models-used-setup--benchmark-references)).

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
