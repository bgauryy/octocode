# Paired review of 14 Octocode MCP tools

**The second pass saved 842 estimated tokens across 423 MCP replies (0.51%).** Six replies shrank. After decoding, all 620 paired MCP and CLI payloads preserved the same evidence. The largest saving came from one local search with repeated matches.

| Sample | Replies | Estimated tokens before | After | Reduction |
|---|---:|---:|---:|---:|
| All MCP, as received | 423 | 170,066 | 169,251 | 0.48% |
| All MCP, normalized | 423 | 165,891 | 165,049 | 0.51% |
| Only changed MCP, normalized | 6 | 2,987 | 2,145 | 28.19% |
| CLI `--json`, normalized | 197 | 58,825 | 58,825 | 0% |

The [per-tool CSV](astra-pairs.csv) counts both transports. Size, token and change columns refer to MCP. Tool text fell from 469,898 to 467,692 UTF-8 bytes. Raw estimates include variable cursor text. The normalized comparison replaces cursor IDs, expiry, observation and fixture modification timestamps and temporary run roots before counting with `o200k_base`. All captured JSON was already compact.

## Decisions by tool

Three Astra 6.3 agents rotated roles. The local search and file reader author reviewed the preview change, the GitHub history author reviewed search grouping, and the preview author reviewed history. Each pair checked reversibility and whether a smaller response would still be readable. The [decoding rules](../../../../docs/TOOL_DATA_CONTRACT.md#repeated-matches-workflow-facts-and-preview-questions) apply after redaction, within one page, on MCP and CLI `--lean`.

| Tool | Changed / MCP | Decision |
|---|---:|---|
| localSearch | 1 / 30 | Group repeated text within one file. Keep every line occurrence, including ties. Saved 708 tokens. |
| structureSearch | 0 / 64 | Use the same grouping for repeated matches. Keep context windows intact. |
| lspSearch | 0 / 58 | Group identical reference text only when order can be recovered. Preserve distinct columns. |
| localFetch | 0 / 71 | Keep source lines, byte fragments and citation identity. No recurring complete content justified an extra lookup. |
| ghGetFileContent | 0 / 24 | Keep per-page revision and path so a continuation can be cited alone. |
| ghSearchHistory | 4 / 25 | Reuse unique, shorter workflow names and move an identical event to the page. Leave titles untouched. Saved 50 tokens. |
| ghGetHistoryItem | 0 / 38 | Keep thread relationships and partial patch metadata. Those fields differ across rows. |
| ghSearchCode | 0 / 12 | Keep varied locations, additional paths and linked reads. Equal snippets may represent distinct hits. |
| ghSearchRepo | 0 / 13 | Preserve missing language or branch facts without inventing a common value. |
| ghStructure | 0 / 14 | Keep tree totals. A page count cannot replace a whole-tree count. |
| ghCloneRepo | 0 / 5 | Keep the explicit revision. Inferring it from a filesystem path is unreliable. |
| clasify | 1 / 21 | Share an identical question across complete preview captures. Keep the content and context of each resource. Saved 84 tokens. |
| artifactSearch | 0 / 26 | Keep heterogeneous strings and objects. A fixed table would require placeholders. |
| securityCheck | 0 / 22 | Keep labels beside advisory dates and version ranges. Two rows with 14–17 fields would save about 394 bytes but make comparisons harder. |

## Separate repeated-call fixture

A TypeScript file declared `publishUpdate` and called `publishUpdate("α😀");` on 32 consecutive lines. The two frozen binaries answered the same three queries. Each decoded result matched its original and the CLI JSON. The candidate lean CLI matched MCP. These deliberately repetitive examples are excluded from the replay totals.

| Query | Estimated MCP tokens before | After | Reduction |
|---|---:|---:|---:|
| localSearch with `rg -o publishUpdate calls.ts` | 262 | 121 | 53.8% |
| structureSearch with pattern `publishUpdate($A)` | 308 | 98 | 68.2% |
| lspSearch for references to the declaration on line 1 | 501 | 141 | 71.9% |

Two additional batches mixed 30 calls with four alternating string arguments, including Unicode, with the original file. The three-query localSearch batch retained an empty result at index 1 between two hits and fell from 635 to 298 estimated tokens. The two-query structureSearch batch fell from 620 to 240. Both restored all original indexes, matches and statuses and agreed with both CLI views.

## Verification and limits

Compared two host builds of 20.4.0. The baseline is the candidate from the [first audit](wire-audit.md). Their SHA-256 digests were `15c27f7815c04865138e975da930ba90e9528d96150e4a298de9965b20fced79` and `5dd15b92d0ef946cd5db90f0146dba3740e9895a7a8caa2c1fab514f976cac8d`. The capture preceded a Rust lint fix adding a statement terminator.

The offline end-to-end suite used 324 recorded provider answers. All 930 checks passed across 52 cases and 477 calls, with zero unverified checks. The capture includes additional protocol probes and CLI comparisons. An independent comparison matched 614 payloads directly after normalization and six after expanding the new fields. The [parity reader](../../../../skills-dev/octocode-dev/scripts/e2e/mcp-evidence.mjs) checks the [presenter](../../../octocode-native/crates/cli/src/cli/lean.rs) against canonical output. All 695 CLI crate tests passed. The separate graph CLI is outside this suite.

After the statement terminator fix, all 53 focused tests passed. Development scripts, documentation, skill checks and `dev lint:ci` passed. The repository-wide `dev check` still flagged the [pre-existing server timeout](../../../octocode-native/crates/cli/src/cli/mcp_server.rs#L391) from the first audit. The CLI crate has nine such calls against a baseline of eight. No lint threshold changed.

Size guards use byte savings. Token savings can vary by tokenizer. This replay measures reply text only. It cannot establish an improvement in agent input after caching, output, speed, depth or quality over gh CLI.

## Where the tokens went

Just 25 of 423 replies account for 71,910 normalized tokens (43.6% of the final total). Counts below include the whole reply. The long-line fixture walks the same 27,009-byte line twice with different page sizes. It tests exact reconstruction across Unicode boundaries. Those two walks are separate test cases, so they do not show an agent requesting data twice.

| Final replay subset | Replies | Normalized tokens |
|---|---:|---:|
| localFetch long Unicode line | 10 | 36,544 |
| ghGetHistoryItem patch pages | 10 | 25,717 |
| ghGetHistoryItem log pages | 5 | 9,649 |

## Next experiment

localFetch and ghGetHistoryItem account for 101,998 of 165,049 normalized tokens (61.8%). Measure how often the same revision, line range or patch is read twice during a question. Test whether better first reads and more precise continuations reduce repeat calls. Keep independently verifiable evidence on each page. Use blind reviews on the paired agent benchmark before claiming a research improvement.
