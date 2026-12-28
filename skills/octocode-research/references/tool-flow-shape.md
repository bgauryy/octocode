Load to ask for the least that answers, or to judge unread material with `clasify`. Other parts: [routes](tool-flow.md), [carry across sources](tool-flow-carry.md), [analysis, history and recovery](tool-flow-recover.md).

## Shape: the least that answers

| Needed evidence | Select |
|---|---|
| Paths by name | `ghSearchCode matchIn:["path"]` on the index or `ghStructure include` at a ref. Locally use `structureSearch` |
| Paths containing text | `localSearch` `{"rgCommand":"rg -l …"}`; `ghSearchCode fields:[path]`; `structureSearch view:paths` |
| Counts or distinct values | `localSearch` `{"rgCommand":"rg -c …"}` (lines per file) or `rg --count-matches …` (whole scope, exact totals; a content page's total is a floor until its scan covered the scope); distinct values: `rg -o …`, counted over every page |
| Outline | `localFetch view:symbols`; large code: filtered `structureSearch` symbols |
| One declaration | Unique `matchString` + `block:true`, or AST span → `ranges` |
| Conditions or neighboring lines | `matchString` + `contextLines` with the same case and regex settings. For whole-word hits (`rg -w`), read the observed lines with `ranges` or pass an explicit word-boundary regex. |
| Several known spans | One `ranges:[{startLine,endLine},…]` read |
| Who uses a symbol | `lspSearch references view:files`; `callers` for calls only |
| Inferred type | `lspSearch hover`; definition alone only locates source |
| One change | History `sections` + `include`, then matching patch lines |
| Quote or edit code | Set `view:"content"` explicitly. GitHub range and whole-file reads default to `auto`. Exact reads skip blank lines. Never quote a `minified: true` result. |
| Minified text | Inspect the returned window and `column`; use the emitted `localFetch` call when the claim needs the whole line |

Views select evidence: files have no bodies, symbols no implementations, compact no exact quotes. Widen only when the claim needs more; smaller pages never replace completing the selected evidence.

- `block:true` returns the whole enclosing declaration or Markdown section, and `blocks[]` states its `line`/`endLine`. One Markdown section with its subsections: `localFetch` `{"path":"<file>.md","matchString":["^## <Heading>$"],"regexEngine":"rust","block":true}` (escape regex characters in the heading); a literal `"## <Heading>"` also matches longer headings that contain it. Underline-style headings are content of the enclosing `#` section. For code, verify the declaration closes; follow its continuation or use the AST's `line`/`endLine`, never a guessed end.
- On parser limits inspect `viewFallback` (an outline not made) or `fileTooLarge`; use exact search rather than treating a missing outline as absence.
- A `localSearch` hit ending `(in N)` or `(declares N)` points at row N of its file's `declarations`: read the line span that row states, or `block:true` at the hit line, never a guessed range. An LSP callers site already states its line and enclosing function.
- `workspaceSymbol` takes `symbolName` and may return fuzzy candidates; confirm each at a source anchor.

## Scout: judge what you have not read

Rank candidates only when their meaning changes what to read first and sharing is authorized. Otherwise use exact reads. Use exact tools for literal facts, counts, identity and absence. Discover concrete files before treating a directory as a source.

| Unread material | Scout | Verify |
|---|---|---|
| Search hits, listings or history | `evaluate` with a listed `source.tool`, its `query` and `predicates` | Check coverage and offered reads. For repositories read the pinned README, for packages resolve identity, for history open the item and diff when available. |
| A file or independent excerpts | `evaluate` with a file source and optional text ranges, or `content` array with `each:true` | Read the winning span or map the unit index back to its original source |
| Which files in a set | `clasify evaluate` + `resources` | One answer set per file, then source reads |
| Relevant regions across files | `clasify sections` + `resources` | Check `remainingSections` and approval for each billed page. Read selected spans. |
| Images | Whole PNG/JPEG as `source`, or use `assets` with text in `content` | Check presence before `box`. Verify layout and text against the original. |
| Long command output: tests, builds, CI or service logs, `git log`, `ps` | Save it under the workspace; `clasify evaluate` with that path as `source` for whether, why and where (the answer's `lines`), `sections` for every place or the order | A known marker: `localSearch` on the saved file; else the answer's `next.read` of its `lines` |

1. Narrow to candidates. When filtering code, include the action in the search window (for example, `rg -C 2 429 src`). A branch condition alone cannot show what the branch does.
2. Ask one observable fact per question. Set `mainGoal` to the task and `background` to known definitions such as “queue(job) schedules a retry.” Use `criteria.true` for the action and `criteria.false` for the closest near miss, such as logging an intent. Avoid broad companion predicates that widen the read. Jev has no conversation history or sibling answers.
3. Set `preview:true` and an appropriate `maxRequests`. Check destinations, local scope, `hitsWithoutContext` and the request ceiling. Inspect screened captures with `view:"details"` while keeping preview on. Widen a hit window only if the question needs the omitted lines. Live calls send selected evidence, questions, background and goal to the provider. Keep secrets out and stay within authorization.
4. Check `related` source reads or `next.read` for yes results (at least 0.7) and unsettled evidence (0.3 to below 0.7). Check `next.readUnsettled` separately when offered. Read before spending on another judgment. For a forced `choice`, ask a companion `noul` about whether any candidate fits. Require a high answer in the same part before using the label.

- Predicates over a tool `source` judge each row of that tool's page (a search hit with its context, a listing row as its path), not hidden whole files. The query's match context must include the condition being judged; `responseChars` changes output pages, not provider context.
- `evaluate` uses typed `questions` (`noul`, `choice`, `score`, `box`); use the live schema for mutually exclusive source/content/assets shapes. A path inside literal `content` is not fetched. A box alone does not establish target presence.
- Follow saved display pages unchanged. A new search page bills against the walk. `sections` resets `maxRequests` per page. Stay within approved spend and disclose unread scope. Undecided, unanswered, failed (`next.retry`) and quiet units (`next.quiet`) are not negative proof. Counts and absence come from an exact search over the same scope, never from answers.
- A text evaluation ranks parts and reports a winning part per question. Check coverage and source order for cross-part claims. Only an exact walk can establish absence or completeness.
- Read the deciding original spans before citing a model answer. If they do not support it, revise the hypothesis. Scores and labels are judgments, not source facts or runtime observations.
- Check `errorCode`, `coverage` and `usage`. Saved-page replay differs from fresh billed judgment; do not repeat a fresh call to obtain its next page. Missing credentials or capabilities are gaps, not authorization to change settings.
