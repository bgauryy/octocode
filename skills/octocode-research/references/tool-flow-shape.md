Load to ask for the least that answers, or to judge unread material with `clasify`. Other parts: [routes](tool-flow.md), [carry across sources](tool-flow-carry.md), [analysis, history and recovery](tool-flow-recover.md).

## Shape: the least that answers

| Needed evidence | Select |
|---|---|
| Paths by name | `ghSearchCode matchIn:["path"]` on the index or `ghStructure include` at a ref. Locally use `structureSearch` |
| Paths containing text | `localSearch` `{"rgCommand":"rg -l …"}`; `ghSearchCode fields:[path]`; `structureSearch view:paths` |
| Counts or distinct values | `localSearch` `{"rgCommand":"rg -c …"}` (lines per file) or `rg --count-matches …` (whole scope, exact totals; a content page's total is a floor until its scan covered the scope); distinct values: `rg -o …`, counted over every page |
| Outline | `localFetch view:symbols`; large code: filtered `structureSearch` symbols |
| One declaration | Unique `matchString` + `block:true`, or AST span → `ranges` |
| Conditions or neighboring lines | `matchString` + `contextLines`; reuse search case, whole-word and regex options |
| Several known spans | One `ranges:[{startLine,endLine},…]` read |
| Who uses a symbol | `lspSearch references view:files`; `callers` for calls only |
| Inferred type | `lspSearch hover`; definition alone only locates source |
| One change | History `sections` + `include`, then matching patch lines |
| Read code | A read is exact by default, to quote or edit; `view:compact` skims (`minified: true`, source line numbers kept; do not quote it) |
| Minified text | Inspect the returned window and `column`; use the emitted `localFetch` call when the claim needs the whole line |

Views select evidence: files have no bodies, symbols no implementations, compact no exact quotes. Widen only when the claim needs more; smaller pages never replace completing the selected evidence.

- `block:true` returns the whole enclosing declaration or Markdown section, and `blocks[]` states its `line`/`endLine`. One Markdown section with its subsections: `localFetch` `{"path":"<file>.md","matchString":["^## <Heading>$"],"regexEngine":"rust","block":true}` (escape regex characters in the heading); a literal `"## <Heading>"` also matches longer headings that contain it. Underline-style headings are content of the enclosing `#` section. For code, verify the declaration closes; follow its continuation or use the AST's `line`/`endLine`, never a guessed end.
- On parser limits inspect `viewFallback` (an outline not made) or `fileTooLarge`; use exact search rather than treating a missing outline as absence.
- A `localSearch` hit ending `(in N)` or `(declares N)` points at row N of its file's `declarations`: read the line span that row states, or `block:true` at the hit line, never a guessed range. An LSP callers site already states its line and enclosing function.
- `workspaceSymbol` takes `symbolName` and may return fuzzy candidates; confirm each at a source anchor.

## Scout: judge what you have not read

Use exact tools for literal facts, counts, identity and absence. Narrow by path, glob or term first; scout only when judgment by meaning can change the next read, and only with `clasify` listed; otherwise page and read exactly. Discover concrete files before treating a directory as a source.

| Unread material | Scout | Verify |
|---|---|---|
| Search hits, listing rows or history rows | `clasify evaluate` with `source:{tool, query}` and `predicates` (answers per row as `p1`, `p2`, …) | `coverage`, then the emitted `next.read` of the deciding spans |
| One large source | `clasify evaluate` with a supported `source` and typed `questions` | Emitted `next.read` or resource read |
| Which files in a set | `clasify evaluate` + `resources` | One answer set per file, then source reads |
| Relevant regions across files | `clasify sections` + `resources` | Page until no `remainingSections`; read selected spans |
| Images | `clasify evaluate` + assets | Presence before `box`; inspect the image for layout claims |
| Long command output: tests, builds, CI or service logs, `git log`, `ps` | Save it under the workspace; `clasify evaluate` with that path as `source` for whether, why and where (the answer's `lines`), `sections` for every place or the order | A known marker: `localSearch` on the saved file; else the answer's `next.read` of its `lines` |

1. Narrow to candidates. When filtering code, include the action in the search window (for example, `rg -C 2 429 src`). A branch condition alone cannot show what the branch does.
2. Ask one observable fact per question. Set `mainGoal` to the task and `background` to known definitions such as “queue(job) schedules a retry.” Use `criteria.true` for the action and `criteria.false` for the closest near miss, such as logging an intent. Avoid broad companion predicates that widen the read. Jev has no conversation history or sibling answers.
3. Set `preview:true` and an appropriate `maxRequests`. Check destinations, local scope, `hitsWithoutContext` and the request ceiling. Inspect screened captures with `view:"details"` while keeping preview on. Widen a hit window only if the question needs the omitted lines. Live calls send selected evidence, questions, background and goal to the provider. Keep secrets out and stay within authorization.
4. Open `next.read` for yes results (at least 0.7). With no yes it can open unsettled evidence (0.3 to below 0.7). With both, check `next.readUnsettled` separately. Read before spending on another judgment. For a forced `choice`, ask a companion `noul` about whether any candidate fits. Require a high answer in the same part before using the label.

- Predicates over a tool `source` judge each row of that tool's page (a search hit with its context, a listing row as its path), not hidden whole files. The query's match context must include the condition being judged; `responseChars` changes output pages, not provider context.
- `evaluate` uses typed `questions` (`noul`, `choice`, `score`, `box`); use the live schema for mutually exclusive source/content/assets shapes. A path inside literal `content` is not fetched. A box alone does not establish target presence.
- Run the reply's `next` until none is left, then the section pages needed for the claim. Undecided, unanswered, failed (`next.retry`) and quiet units (`next.quiet`) are not negative proof. Counts and absence come from an exact search over the same scope, never from answers.
- A text evaluation ranks parts and reports a winning part per question. Check coverage and source order for cross-part claims. Only an exact walk can establish absence or completeness.
- Read the deciding original spans before citing a model answer. If they do not support it, revise the hypothesis. Scores and labels are judgments, not source facts or runtime observations.
- Check `errorCode`, `coverage` and `usage`. Saved-page replay differs from fresh billed judgment; do not repeat a fresh call to obtain its next page. Missing credentials or capabilities are gaps, not authorization to change settings.
