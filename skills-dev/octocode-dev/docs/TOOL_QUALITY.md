# Tool quality

Owners: `<repo>/docs/{TOOL_DATA_CONTRACT,OCTOCODE_TOOLS}.md`+`schema`, `<repo>/skills/octocode-research/references/tool-flow*.md`, [CHECKS.md](../../../packages/octocode-benchmark/CHECKS.md), [code](DEVELOPMENT.md#where-code-lives).

## Acceptance
Test public reqs & emitted calls (no snapshots/prose eq/local schema interpreters). Assert evidence, scope, provider effects, identity, replay isolation, full walks:
- `{queries:[...]}`<=limit or `{cursor}`. Repairs (`normalize/tests/repairs.rs`): bare row silent; 1-level hoisted (`matchIn`/`filters`,`view`/`queries`) & plain end date (UTC) read+disclosed; dup slot deduped if eq, refused if differing+narrowing, else own slot+disclosed; empty str=absent (disclosed if narrowing; refused if sole target e.g. `content` sans `path`); unusable field omitted+disclosed only if result-eq (order/paging/view/inapplicable filter/redundant id), else refused w/ repair (filter/scope/path/ref). Refuse ambiguous/unknown.
- 0-based `index`, isolated row errors (envelope ok!=rows ok).
- Ops/defaults/selectors/req & cross-op fields; first-line repair runs verbatim via real adapter (MCP validates pre-callback) on intent-splitting fixtures (same-name symbol/conflicting filter/date bound).
- Doc examples run on real paths/ids; cover [TOOL_CHECKS.md](TOOL_CHECKS.md).
- `next`/`next.*` continue; `related[]` fresh; `hints[]` prose; `response/continuations.rs` `finalize` validates calls.

### Surface
- `octo schema`/`octocode-graph schema`. `clasify` needs key (CLI:`missingConfiguration`); MCP opt-ins `OCTOCODE_ENABLE_{LOCAL,CLONE,SECURITY}`, overridden by `OCTOCODE_TOOLS_PRESET` ([matrix](../../../docs/CONFIGURATION.md#tool-availability-cli-and-mcp)). `graphBuild`/`graphQuery`=CLI only; `octocode-graph mcp` serves `build_graph`/`query_graph`. CLI ignores MCP visibility, keeps security. Discovery: 0 provider calls; memory mode omits `ghCloneRepo` (`required_setting`, `runtime-base/src/execution/availability.rs`). Test CLI+MCP on surface/format edits.

### Evidence and output
- Check provenance/completeness post-shaping (MCP omits `outputSchema`, use core/native), post-redaction views, transforms apart, ws-relative paths, narrow vs full (`false`!=missing!=unavailable).
- Paginate pre-shrink; walk continuations (exact union, terminates) on lists/files/matches/graph/diagnostics/lines/chars/history/patches keeping filters/op/view/ref; test tiny windows/boundaries/multibyte/empty/short final.
- Cursors: no max (`no_cursor_field_declares_a_maximum`). `response/paging.rs` (`mark_partial`,`terminal_limit`) owns `isPartial`/`partialReasons`/`terminalLimit`; tools disclose provider stops.
- Efficiency: cold+warm reqs/cache/chars/latency/coverage on fixed corpus/query/rev/contract; no evidence/paging loss.

### Checking automatic pagination

Run `dev e2e --tier all --offline --bin <pin>` on each build. In each ledger’s summary, compare the `pagination` entries by the tool that actually replied. A search case can also call a reader. Each successful CLI/MCP pair counts once. Graph calls use the graph CLI.

- `defaultStarts` counts initial calls without `responseChars`. `defaultPaged` counts those offering a display cursor, including upstream pages. `explicitStarts` and `cursorCalls` are separate. A zero can mean the tested result fit on one page.
- `maxDefaultStartChars` measures the largest initial reply in UTF-16 units. To compare complete reads, sum `chars` across the same walk and check the source rows before interpreting savings. Token counts require separate model measurements.
- Pass the search hit’s path and literal to `matchString`, preserving case semantics and the GitHub commit. Check each expected source line once across all pages. Ignore lead blocks and window separators when counting hits. Keep literals that resemble comments intact.
- For a match inside a huge line, check the byte window against the source and follow its related full-line read separately. Required cursors must still reach every other match. A compact read that saves space by skipping a hit fails even if its offsets look continuous.

### Context and descriptions
- UTF-8 bytes of `tools/list`+`initialize.instructions`: `node skills/octocode-agentic/scripts/mcp-surface.mjs capture --cmd 'node packages/octocode-mcp/dist/index.js' --out <file>` -> `mcp-surface.mjs size <file>`; name tokenizer.
- Shorten: `node skills-dev/octocode-dev/scripts/tool-inventory.mjs <tool> --schema-diff <older tool-contract.json>`; recheck CLI+fresh MCP. Moving detail out: replay CLI schema+MCP resource. No target cuts (2026-11-24 20% cut: 3.4->4.6 GH calls/q).
- Routing: `octocode-agentic` (frozen cases/graders/schemas/instr/model; score choice/args/validity/exec apart).

## Audit a tool end to end
1. **Inventory**: `node skills-dev/octocode-dev/scripts/tool-inventory.mjs <tool>`. 0-hit: check Rust struct (`rename_all`/`rename`/`alias`), drop dead core input or wire bug. Check `consumed`/`forwarded`/`output-control` via `lspSearch` (logged!=consumed).
2. **Guidance**: `<when>…</when>` (next/better tool), 1 `Example:`, facts; no `next.*`/dup instr (`publishedSurfaceBudget.test.ts`). 1 job/default/field (`default`==native); `maximum`=runtime/provider limit; core only (not `packages/octocode-mcp`). `node skills-dev/octocode-dev/scripts/tool-inventory.mjs <tool> --sizes`; audit `git log -p` cuts.
3. **Exec**: `octo <tool> '<json>'`->`contracts/prepare.rs`->`runtime/dispatch.rs`->`crates/tool-<family>/src/<tool>/`->provider->`response/`->render. Count reqs & GH quota (code 10/m, search 30/m, core 5k/h). Flag dup `nativeRules`, `_ =>` enums, bad `next.retry` (<`retryAfter` or >`mcp_reply_budget` 50s, `execution/limits.rs`), cache leaks (`crates/runtime/tests/{tool_cache_contracts,runtime_github_cache}.rs`).
4. **Output**: hit/empty/partial/oversized/error on CLI/`--json`/MCP. Grep `truncate`/`take(`/`.min(`/ `[..` (pager gets whole values; continuations>=row). Chars/fact; no echoes/dupes; outputs chain.
5. **Dogfood**: fresh CLI subagent; `node skills-dev/octocode-harness-review/scripts/harness-tally.mjs <transcript.jsonl>...`; store private traces in `.octocode/tmp/<task>/`.
6. **Verify**: [request flow](../SKILL.md#request-flow), `yarn workspace @octocodeai/config check:tool-contract`, `octo schema <tool> --view query`, CLI+MCP, `dev walk <tool> '<json>'`, clean `tool-inventory.mjs`.
