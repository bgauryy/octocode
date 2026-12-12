# structureSearch questions

Use the [shared question protocol](README.md), [CLI/MCP checks](../../CHECKS.md#every-tool-every-time) and [expert alternatives](../../COMPARISONS.md). Assign `FIXTURE` before either arm starts; the 2026-11-14 round pins `campaigns/20.2.0-2026-11-14-tool-ratings/local/fixture` with the adjacent `fixture-manifest.json`. Expected sets and source oracles stay in the campaign, outside these prompts.

## ST-01

List the directory tree rooted at `FIXTURE/tree` at depth 2, selecting names and directory identity. Compare with policy-matched find or fd and establish which depth convention each uses.

## ST-02

List all ordinary files under `FIXTURE/tree`, ordered by descending byte size, then by descending line count. Return the metric requested for every row and compare with stat and wc; keep ties explicit.

## ST-03

List all ordinary files under `FIXTURE` with row limit 2 and `responseChars:1200`; walk every required page. Reconstruct the selected path set exactly once. Repeat in details view and verify the same membership.

## ST-04

Apply a filename regex for `parent` and a separate one for `child` under `FIXTURE/tree`. Establish whether the filter means a basename or path component from the schema and output, and compare the same selection to an expert command.

## ST-05

Request a filename that is absent under `FIXTURE/tree`, then submit `operation:"files"` with the nearby invalid sort field `size` in place of the schema-defined size metric. Assess scope disclosure and actionable rejection on CLI and MCP.

## ST-06

Repeat ST-02, then add one file in a disposable tree copy. Verify membership and ordering refresh without changing the frozen fixture. State why fixed equal mtimes make the fixture unsuitable for a unique newest-file winner; create a recorded disposable timestamp variation before testing modified-time order.

## ST-07

Find empty `.txt` files under `FIXTURE/data`, and separately list only directories under `FIXTURE/tree`. Compare extension and entry-type semantics with a policy-matched expert find command. Ensure a zero-byte file remains a real selected row.

## Code shape: match, syntaxTree, symbols

The `AS-` questions below compare with ast-grep, not fd/stat/wc.

### AS-01

Find free calls of `runTask` in `FIXTURE/src/calls.ts`, excluding definitions, comments, string contents and receiver calls. Compare selected locations and source snippets with the equivalent ast-grep pattern; a lexical rg result is only a decoy baseline.

### AS-02

Find `runTask` calls contained in the `outer` declaration, including the receiver-call form if the rule selects it. Use a structural kind/inside or has rule and compare the identical selection with ast-grep. Record rule semantics before running.

### AS-03

List symbols from `FIXTURE/src` with small row and response windows and complete all continuations. Cross-check declared source identities with the frozen source and symbols view of localFetch. Keep source-confirmed symbol scope distinct from reference identity.

### AS-04

Search `FIXTURE/src/receiver.rs` with the bare free-call pattern `send($$$A)` where receiver calls may be a distinct shape. Assess the empty-result coverage and any executable lead, then follow the lead to settle the requested call shape. Compare both forms to ast-grep.

### AS-05

Request the syntax tree around line 5 of `FIXTURE/src/calls.ts`, preserving named-node ranges; compare the corresponding ast-grep inspection. Then submit a match operation without its required `rule`, assessing correction guidance and parity.

### AS-06

Repeat AS-01, then search a disposable copy before and after adding a free call. Establish fresh source locations without changing the frozen fixture.

### AS-07

Find free `runTask` calls in `FIXTURE/src/calls.ts` as paths and countMatches views, then ask for an exact symbol filter selecting `outer`. Compare the same counts and symbol declarations with source and ast-grep, separating occurrences from matching files.
