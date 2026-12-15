---
name: octocode-graph-dev
description: "Load before evaluating an Octocode graph engine change, benchmarking a language extractor, measuring recall or testing import linking. Include changed corpora and regression comparisons."
---

# Octocode graph dev

Compare pinned builds on the same labeled corpus with the same settings. A corpus change confounds recall. Include a focused regression for the affected language and stage. For linking check import resolution separately from extraction. Count the full capped reply.

From the repo root use `node packages/octocode-graph/bin/octocode-graph.mjs graphBuild '<json>'` or replace `graphBuild` with `graphQuery`. `octocode-graph mcp` serves saved graphs. In `packages/octocode-graph` run `node ../../scripts/test-tmp.mjs node --test tests/*.test.mjs`. From root run `node scripts/test-tmp.mjs node --test skills-dev/octocode-graph-dev/scripts/*.test.mjs`. Define `dev` per [AGENTS.md](../../AGENTS.md#work-locally).

## Change the engine

1. Before linking, recall or timing edits, `dev pin` the unchanged binary and run the [language battery](references/battery.md). For `noBinary` or stale builds, run `dev build:dev` first. Keep receipts in `.octocode/tmp/graph-battery/` or `packages/octocode-benchmark/campaigns/v<major>-<YYYY-MM-DD>-graph-battery/`.
2. Find the owner, tests and potentially invalidated cache version in the [engine map](references/engine-map.md).
3. Reproduce defects first. Put per-language linking cases in `ast_graph/link_tests/<language>.rs`, using the language’s binding rules. Explain unresolved, `medium` or `low` links.
4. Fix the owner. Bump the [cache version](references/engine-map.md#cache-versions) only for invalidated data. Test engine code with `dev test:dev --crate tool-graph [--crate engine] [-- <module filter>]`. Run CODE_GRAPH.md's evaluation suite as `--crate engine -- graph::` plus `--crate tool-graph -- ast_graph`, not its bare `cargo test` lines.
5. For runtime edits rebuild, pin and run [CLI checks](../../packages/octocode-benchmark/CHECKS.md#graphbuild-and-graphquery). Repeat any baseline battery and [judge](references/battery-judge.md) each row. Otherwise test affected behavior and explain the exemption.

Report result, tests, cache decision and gaps. Update [CODE_GRAPH.md](../../packages/octocode-native/docs/engine/CODE_GRAPH.md#evaluation) for measurements, limits and open decisions. Explain recall, precision, link rate and build ms changes per row. Flag recall or precision changes for owner acceptance. Offer an [HTML report](references/battery.md#run) on request.

Use [battery](scripts/battery.mjs) to measure languages, [generator](scripts/gen-python-stdlib.mjs) for Python standard library changes and [renderer](scripts/render-report.mjs) for requested reports.
