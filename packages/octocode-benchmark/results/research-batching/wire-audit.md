# Response size audit across 14 tools

**The JSON was already minified.** All 423 MCP tool results and 197 CLI JSON responses per build used compact JSON. Each MCP result contained one text payload and no duplicate structured result. The CLI adds one terminal newline. The changes remove repetition inside the payload.

[Per-tool counts and measurements](wire-audit.csv) cover all 14 tools in the capture. The table below counts only MCP results. Token counts are o200k_base estimates of the tool text, outside the JSON-RPC frame. The full replay includes adverse inputs and large fixtures. Its mix differs from the 30-question benchmark.

| Sample | Replies | Before | After | Reduction |
|---|---:|---:|---:|---:|
| All MCP replies, as received | 423 | 171,484 | 170,096 | 0.81% |
| All MCP replies, volatile fields normalized | 423 | 167,289 | 165,891 | 0.84% |
| Changed MCP replies, normalized | 25 | 21,701 | 20,303 | 6.44% |
| Of those, cursor repairs | 14 | 1,021 | 546 | 46.5% |
| Of those, table representations | 11 | 20,680 | 19,757 | 4.46% |
| CLI `--json`, normalized | 197 | 58,825 | 58,825 | 0% |

MCP reply text fell from 475,982 to 469,898 UTF-8 bytes. The structured CLI representation was unchanged in this capture. The error formatter is shared by the two transports. The forced invalid cursor tests were sent only on MCP.

## What changed

- All 14 tools had a conflicting recovery example when an empty query list accompanied a cursor. The correct instruction to send the issued cursor alone now stands by itself. Ordinary fresh-call examples remain.
- In MCP and CLI `--lean`, regular lists can state their field names once. Job lists, file patches, advisory references, credits and package advisories qualify. A shared type, status or conclusion is stated once when every row has the same value and it pays for the wrapper. [Decoding rules](../../../../docs/TOOL_DATA_CONTRACT.md#repeated-records) keep each list self-contained.
- A pilot saved three bytes on two patch objects but added one estimated token. The final implementation requires repeated key text alone to pay for the table header. All 11 changed table replies shrank in the final replay. Shape changes on arbitrary future inputs are priced in bytes, so the exact tokenizer result can vary.
- Batched searches now reuse path-only code and title-only history projections. Every result keeps its original index. A missing row, an unknown field or a failed sibling must never become invented evidence.

## Retained evidence

Rows, line numbers, explicit nulls, duplicate source text, false values, explicit empty lists, statuses, identity, coverage, warnings and executable continuation inputs carry meaning. A repeated identifier on a cursor page lets the caller cite the result without the first page. A file with the same contents at two paths can prove two separate facts. These values remain available. The table optimization runs after redaction and page selection. It does not reduce upstream API traffic or guarantee fewer pages.

## Live checks outside the aggregate

Both builds used the default local MCP server against BurntSushi/ripgrep. A mixed issue and PR search for `pcre2` created since 2026-01-01 with title projection went from 991 to 902 estimated tokens. A path-only code batch for `fn main` and `pub struct Args` went from 215 to 200. The second code query had zero indexed matches. Its partial coverage and suggested verification remained present.

Decoding recovered identical numbered titles and paths. The CLI lean view matched MCP after allowing the cache observation timestamp. An earlier unfiltered history walk with a three-row page size was stopped as too broad. A rejected date selector was corrected to `filters.createdAt.from`. Neither probe entered the figures above.

## Verification and limits

Compared host binaries `abc6a239eb5007d444149aceb43e0a46eff0358dff6e057cbd9d04094f9fbf1d` and `15c27f7815c04865138e975da930ba90e9528d96150e4a298de9965b20fced79` on the same offline end-to-end cases with 324 recorded provider answers. Captured raw tool text before the parity decoder. Normalization replaced cursor IDs, expiry, observation and fixture modification times and per-run temporary roots. Across the 620 paired payloads, 595 matched directly after normalization, 11 matched after expanding tables, and 14 differed only by removal of the contradictory example. The graph CLI has separate behavioral checks and is outside these 14 MCP tools.

The candidate passed 930 checks in 52 cases with 477 calls and zero unverified checks. The wire capture also includes direct protocol probes and CLI comparisons. Runtime tests passed 1,360 with seven ignored. CLI tests passed 687. Development scripts, documentation and skills checks passed. The repository static check still reports a pre-existing disallowed timeout in `cli/src/cli/mcp_server.rs`. No lint threshold changed.

This is a response-level comparison. It does not measure agent quality, provider cache reuse, elapsed research time or billed model input.
