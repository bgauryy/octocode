# Octocode benchmarks

[Octocode v20 vs v19 and GitHub CLI](../../docs/GH_CLI_VS_OCTOCODE_V20.md) covers the 30-question research study, 16 tool checks and 11 workflows. Expand the evidence sections for the measurements and earlier builds.

[20.4.0 preproduction check](results/release-20.4.0/README.md) covers the 14 MCP tools, two graph commands, live provider checks, packaging and remaining release blockers.

The [64-client LSP benchmark](results/lsp-latency/fleet.md) compares shared and isolated servers across 13 repositories. It compares first and repeat hovers under normal and extreme CPU load. The [32-client runs](results/lsp-latency/burst.md) also test empty dependency caches. [Final build calls](results/lsp-latency/gate-samples.csv) · [Reproduction steps](results/lsp-latency/fleet.md#how-to-reproduce)

## GitHub research

[Quality and token savings](../../docs/GH_CLI_VS_OCTOCODE_V20.md#quality-and-token-savings-by-question) · [Question data](results/tool-efficiency/paid/octo-carbon-3way-questions.csv) · [Run the benchmark](SKILL.md) · [Refresh release measurements](HARNESS.md#refresh-the-release-benchmark) · [Agent sessions](HARNESS.md#run-two-persistent-agents) · [Judging](instructions/judge.md)

The [research screening benchmark](results/clasify-research/README.md) compares keyword ranking with `clasify` on GitHub projects and arXiv papers. The [paired agent study](results/clasify-research/agent-results.md) measures what a reader verified with and without scouting on text, images and mixed inputs.

## Questions

The 20 questions below form a separate bank. [Earlier results](results/README.md) · [Source checks](answers.md) · [Local fixtures](local/README.md) · [Release checks](CHECKS.md)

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
