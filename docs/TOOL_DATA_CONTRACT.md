# Read tool results

The `octocode-mcp` server always returns lean JSON in one MCP text block. The CLI defaults to text. Use `--lean` for the same JSON as MCP or `--json` for the full result schema shown by `octocode-mcp schema <tool> --view output`.

## Load schemas on demand

MCP hosts can read `octocode://contract/tools` via `resources/read` for the sorted list of enabled tool names. Choose tools for the current step and read `octocode://contract/tools/ghSearchCode,ghGetFileContent` for their full definitions in that order. A single name also returns an array. Parse the resource text as JSON and keep the definitions in the current session only. Use the original names and inputs with `tools/call`. Unknown, disabled, duplicate or empty names reject the entire request. Standard `tools/list` remains available.

Start with `ghSearchCode` for a known repository. Request paths for candidate files and add `ghStructure` for neighboring files. Pass the returned revision to `ghGetFileContent` for a targeted match or range. Locally, use `localSearch` for candidate paths, `structureSearch` for syntax and `lspSearch` for semantic links. Confirm the relevant lines with `localFetch`. Load only the tools the question needs.

## Lean JSON

Check each page independently. A page with one plain success at index zero can put `data` at the top level, even when another page follows. Treat that as the first query’s result. Pages with multiple rows, split rows, errors or additional row metadata retain `results`. Inspect warnings and follow [top-level `next`](#executable-continuations) in either form.

For example, a path-only page can look like this. The cursor is illustrative.

```json
{"data":{"paths":["src/main.rs","src/lib.rs"]},"next":{"tool":"ghSearchCode","input":{"cursor":"…"}}}
```

Read the compact fields when present. Richer results keep the original fields described below.

| Tool | How to read the compact field |
|---|---|
| `ghSearchRepo` | Missing facts are unknown. Keep zero counts, false flags and empty lists. Only `language=null`, `license=null` and `description=null` in the field list denote null. Text after `: ` is literal. Resolve shared facts before reading individual rows. |
| `ghSearchCode` | `paths` holds path strings when every file has only a path. Check `files` for matches and locations. Expand `alsoAt` immediately after its file, in order. |
| `ghStructure` | `entries` lists one directory relative to `path`. On a complete direct request, inherit an omitted path and pinned SHA from the query. A missing summary means count the files and directories here. Add only file sizes in bytes. A directory ends in `/` and its optional number counts children. A link with an ambiguous target has `path` (full repository path) and `symlinkTarget`. |
| `structureSearch` | For a complete `files` search with `entryType:"file"`, `entries` lists the files within the input path. Its length is the file count. |
| `ghGetHistoryItem` | Resolve grouped paths against their directory. A rename with ambiguous punctuation uses an object. Keep `previousPath` as given, even inside a group. Use `hunks` for headers and `hunkCount` for a summary. |
| `ghSearchHistory` | When `columns` is present, map `alerts` cells to names in order. Missing trailing cells are absent. Keep explicit nulls. `prTitles` uses `7: title`. A numeric issue or PR with facts and no date or author can start directly with `7 merged@… base=main` or `7 closed`. Split at the first `: ` to preserve punctuation inside the title. |
| `localFetch`, `ghGetFileContent` | In `hits`, cite the number before each colon directly. A jump between hit lines marks a gap. An optional leading index ends at `--`. Inside `source`, `text` spans `startLine` through `endLine` inclusive, counting blank lines. The optional `selectedLines` array lists absolute hit or selected line numbers. All other lines are context. If the list is absent, all lines are selected. The optional `preface` inside `source` holds the exact outline or hit index and separator outside the line span. Short reads, gaps and standalone outlines can keep numbered `content`. |
| Native `graphQuery` (CLI only) | `columns` names each cell in `rows` in order. A short row omits trailing fields. An explicit `null` is a value. |

GitHub clients can also see these forms in lean JSON.

- For complete tree batches, read a common revision from `shared.data.commitSha` when the rows omit it. The row index and directory remain specific to each query. A recursive listing can omit its summary when every file size and both entry counts can be reconstructed. Count each folder once and never add its child count to the bytes.
- Treat `matchKeys` as a line locator. Multiple members can share one line. Read its text to confirm which member matched.
- A complete file read can put an exact declaration index in `scopes` beside `hits`. Treat it as the leading `[hits]` section ending at `--`. For disjoint ranges, each element of `sources` follows the existing `source` rules. Start at that block’s own `startLine` and include blank lines. The space between blocks is unread.
- `issueTitles` uses the same `7: title` form as `prTitles`. When `baseRef` appears beside a PR list, it applies to every PR on that page. Read branch names from that field or from the row header. Text inside a title is never a branch field.

## Reading GitHub evidence

For indexed filenames use `ghSearchCode` with `matchIn:["path"]`. For all filename
substrings in a tree use `ghStructure` with `include:["*name*"]` and finish the
walk at the same commit. For files containing either of two strings use
`matchString:["x","y"]` and `fields:["path"]`. One tool call may perform multiple
provider searches.

For an implementation, give `ghGetFileContent` the selected path and the search
result's `commitSha` as `ref`. Use `block:true` with a name or a one-line range.
Check the reported span and exits. When a range cuts a recognized declaration,
a warning identifies unread lines and a related read can recover the missing
source. The absence of a warning does not establish completeness, especially
when no syntax tree is available. For quotes or comments use `view:"content"`.

In CLI text, a PR title selection prints `number: title` or
`owner/repo#number: title`. Only the first separator splits the title. A
files-only selection prints one PR header with available head, base, merge
and changed count, followed by file changes. Indented names belong to the
preceding directory. Missing counts stay unknown. Mixed and split rows may
retain the full layout. CLI `--json` keeps the original fields and positional grammar,
including `7 - -: title` for omitted date and author.

## Requests

Send independent questions to one tool in `queries`. Each row in `results` uses `index` for the position of its question, starting at zero. Top-level `data` implies index zero. Most tools accept up to five queries per call. `graphBuild` accepts one.

```bash
octocode-mcp localFetch '{"queries":[{"path":"README.md","ranges":[{"startLine":1,"endLine":1}]}]}' --json
```

The reply's first row starts with `{"index":0,"data":{` and holds the line it read.

A call is never answered more broadly than it asked. What happens to a field the chosen operation does not take depends on what the field does:

| The field | What happens |
|---|---|
| Narrows the answer: a filter, path, repository, date or state | The call is refused, and the error names the operations that take the field. |
| Only orders, pages or presents the answer | The call runs without it, and `warnings` says so. |
| Repeats what the call already names, such as the `ecosystem` of an advisory asked for by its `id` | The call runs without it, and `warnings` says so. |
| Is valid, but in the wrong place (`startLine` beside `path`) or form (one value for a list) | It is read as meant, and `warnings` says how when the place changed. |

A request with exactly one meaning runs, so a spelling costs no extra call:

| Sent | Read as |
|---|---|
| A row without its `operation`, when one operation alone takes it | That operation |
| `repo: "owner/name"`, or the repository's github.com URL | `owner` and `repo` |
| A range as GitHub's search writes it: `stars: ">500"`, `"10..50"`, `createdAt: ">=2025-01-01"` | Its two ends, both included: `{"min": 501}` |
| One value for an object: `sort: "stars"`, `rule: "f($$$)"`, `contextLines: 2` | `{"by": "stars"}`, `{"pattern": "f($$$)"}`, two lines on each side |
| `state: "merged"` on a pull request search | `isMerged: true`, with a warning |

Anything with two meanings is refused: `stars: 500` could be a minimum or the exact count. A refusal names the field to use, and its example never leaves out a filter you sent.

## Result rows

Every row carries `data`. Its `status`, stated before `data`, says when the row is not plain evidence:

| `status` | Meaning |
|---|---|
| absent | The row holds evidence. |
| `empty` | Nothing in the requested scope matched; the row's other facts still hold. |
| `error` | `errorCode` and `error` say why; the row can include a recovery call. |
| `outOfRange` | The page starts past the end; `pagination.total` states the size. |

A batch can contain both successful and failed rows.

Inside `data` a row states, in this order: where its evidence is (`owner`, `repo`, `ref`, `commitSha`, `remote`, `root`, …), then why it may be short and what it counted (`partialReasons`, `terminalLimit`, `coverage`, `warnings`, the other disclosures such as `pagination`, `skippedPaths` or `resolvedSymbol`, then totals such as `matchCount`, `matchedFiles`, `filesScanned` or `totalLines`), then the evidence itself. A partial row names each reason in `partialReasons`.

## Shared facts

If a row omits a repository, revision, path or other repeated field, look in the containing group, the row's `data`, `shared.data` and the original request: a row leaves out an `owner`, `repo` or `path` equal to its request's. `lspSearch` leaves out a `workspaceRoot` that is the workspace itself, and a `matchCount` its `pagination.total` already states. A listing (`structureSearch`, `ghStructure`) states each folder once as a folder group `{"<folder>/": ["a.rs (120)", "b/"]}`: entry path = folder + name; a string entry is its own path, then its fields. A search's files or count view groups its files the same way where that is shorter (`{"<folder>/": ["a.rs (3)"]}`): entry path = folder + name. Every path a local row states (an entry and a folder included) is named from the workspace, so every local tool's `path` takes it unchanged; outside the workspace it is named from the row's `root`. A missing relative path says it was resolved against the workspace root. A `ghStructure` entry and folder are repository paths.

A local row read inside a git checkout states that checkout once: `commitSha`, `ref` and `remote` (`.git` itself is never readable), and `upstream` when the branch's remote-tracking ref is not at `commitSha` (`origin/main at <sha>`: a GitHub read at `commitSha` may answer `notFound`), or `no origin/main` when it was never pushed or fetched. When the one file a row read differs from `commitSha`, `worktree` says how (`modified`, `untracked`, `ignored`, or `unverified` when the object store cannot tell), so a citation at that commit is never silently wrong; `repoPath` gives the file's path in its repository only when it differs from `path` (a nested repository, a workspace inside one, a symlink), the path a GitHub read of `remote` takes. The checkout is looked for only inside the allowed roots, so `.git` is never read above them: a workspace root below its checkout's top states no checkout unless `local.allowedPaths` holds that top.

## Read content

A source read's `content` numbers each line the way `grep -n -C` prints it: `<line>:<text>` for a line the call selected or matched, `<line>-<text>` for a context line (one shown only because `contextLines` or `block` widened a match). The first character after the leading digits is that mark; the rest of the row is the line's text byte for byte, so a line that itself starts with `:` or `-` reads back whole. A range or whole-file read has only `:` rows, except a `ranges` read with `block`: the ranges' own lines are `:` rows and the lines `block` added `-` rows; a match read with context states its hit lines as its `:` rows, so `matchedLines` appears only for a hit no row shows. `--` separates two windows, and a number skipped inside a window is an empty line left out, so the window rebuilds exactly (its first and last line and a matched line always show). A file whose lines end in CRLF shows each row without its `\r`. A first page that does not hold the whole read can lead with a block of at most half the page, opened by a marker line and closed by `--`, whose rows are not source rows; its `next` reads on after the page's lines. A whole-file read leads with `[outline]` (the outline `view: "symbols"` gives) or, when that does not fit, `[outline: top level]` (top-level declarations with their member counts), else with nothing and offers the symbols read. Either outline leaves out the rows whose lines the page itself shows whole, and keeps every row when none would stay. An outline has no context rows: a declaration's head row states its span as `<start>-<end>:<text>`. A `matchString` read with `contextLines` or `block` leads with `[hits]`: every hit line number, each run inside one declaration or Markdown section as a span row tagged with its hits (`12-40:run (hits 15, 22)`), a run outside any as `15:(hits 15, 18)`, with each pattern's hit lines in `warnings` when there are several. Inside a lead block a row is never a context row: the block's marker line and its closing `--` say where its rows are. A one-page `matchString` read without `block` also leads with `[hits]` when an enclosing declaration or Markdown section extends outside the shown windows, and omits the lead when no hit sits inside a wider block. A cut row has `pagination.total` (or `totalLines`) less `offset` and `length` lines left.

A `structureSearch` details entry states `<bytes>, <N> lines` and its time, the time left out when the row states the `modifiedAt` every entry shares. A files or count view (`localSearch` `-l`, `-c`, `--count-matches`; `structureSearch` `match` `paths`, `countMatches`; `lspSearch` `view: "files"`) states each file as one string: `"<path> (<count>[, terms A|B][, lines A|B])"`, the count the view names, `terms` each pattern's count, in order, `lines` the matched lines.

Hits and outline rows are one string each, in the same gutter: `<line>:<text>`, or `<start>-<end>:<text>` for a declaration over several lines, then the row's other facts as tags in parentheses. A `localSearch` hit that carries a window (`-A`/`-B`/`-C` context, a `-U` match over several lines) is the window alone: `<line>-<text>` context rows and `<line>:<text>` hit rows, its tags after its own first `:` row. A `localSearch`, `structureSearch` `match` or `lspSearch` hit tags `in N` (its enclosing declaration, an index into the file's `declarations`), `declares N` (the declaration it declares, left out when that declaration opens on the hit's own line and is the only one there, in the line's only row; a `localSearch` declaration whose name that line tells, as the word its head introduces or its only one, and that no hit on the page names by index, is then `<start>-<end>:<kind>`, its name read from the hit), `to N` (a multiline hit's last line), `col N` (the hit's 1-based column, in UTF-16 units), `endcol N`, `count N`, `lines A|B` (its `matchedLines`, only where its `:` rows do not state them), `role R` (`lspSearch`: declaration, call, import, self, reference), `at L:C|L:C` (the other sites on its line), `through NAME at [PATH:]N` (the declaration a call dispatches through), `source S` and `more {json}` for any other field; a hit that would not read back from its string stays an object, and a diagnostic stays an object. An `lspSearch` caller, callee or workspace symbol is a declaration row whose gutter always states its span (`"430-470:function setCommand (at 438:5)"`, `"7-7:method f (at 9:1)"`), tagged `path P`, `at`, `through`, `via NAME at [PATH:]N` and `source S`. A declaration row tags `end N` (only an end before its line, which no span states), `doc N`, `start N`, `col N`, `members N`, `exported`, its modifiers as written (`async`, `static`, `abstract`), `extends A|B`, `implements A|B`, `embeds A|B`, `as A|B`, `parent NAME at N`, `path P` and `test F`, indented two spaces per member depth. `ghSearchCode` lists each hit line as `<line>:<text>` and each `contextLines` line as `<line>-<text>`; a line over 4 KB comes as windows around its hits, `<line>:<text> (col N)`, N the hit's column, and `next.readHits` reads the line on from its first window. A `localSearch` hit's `-A`/`-B`/`-C` window and an `lspSearch` row's `contextLines` window mark their lines the same way. Patches keep their own gutter: `<number><tab>` before each `+`, `-` or space line. A file past the read bound is not scanned: the row is partial (`fileTooLarge`), its coverage states the file's size and the bound, and `readHits` checks it with a `ghGetFileContent` read. `ghSearchHistory` lists each pull request, issue, commit or run as one line: its number (`owner/repo#number` on a page of several repositories) or SHA, date and author, then one token per further fact (`merged@<date>`, `comments=3`), then the title after the first `: `; a `fields` pick keeps the line, `-` in each head slot it did not pick and no `: ` without a title; a row a line cannot spell (labels, a body) stays an object. `ghSearchRepo` lists each repository as one line, `<owner>/<repo>` (`<repo>` alone when the row states `owner`) then `key=value` tokens (`stars=109530`, `pushedAt=…`) and `: <description>`, a value every repository shares (`owner`, `defaultBranch`, `language`) stated once on the row. A `securityCheck` summary lists each advisory as `<id>` then `key=value` tokens (`cves=`, `severity=`, `fixedIn=`) and `: <summary>`, and Scorecard checks as `{"Code-Review": 7}`; its `details` state the checks' documentation page once as `scorecard.docs`, and a check without its own `docs` is documented at that page plus `#` and its name in lower case. An `artifactSearch` `search` summary lists each package as `<packageName>@<version>` (the version follows the last `@` past the first character; none when the registry states no version) then `key=value` tokens (`downloadsMonthly=`) and `: <description>`. A `clasify` summary lists each part whose every answer is a plain noul as its lines, then one `<question>=<noul>` token per question (`342-428 login=0.9 logout=0.03`); a part with any other answer, and every part in `details`, is an object. A `ghGetHistoryItem` changed file states `change` as the line form spells it (`"M +9 -3"`). A `ghGetFileContent` read whose `matchString` entries partly matched names the missed ones in `matchNotFound`; a read none matched is `status: "empty"` with `totalLines`.

## Executable continuations

| In the response | How to use it |
|---|---|
| Top-level `next` | Fetch the next page. Send its `input` unchanged to its `tool`. Repeat until the response has no top-level `next`. |
| A row's `next.*` | Open the branch you need, such as a patch, a source read, or a retry. A classifier confirmation can authorize additional paid work. |
| `related` | Start a suggested follow-up query. |
| `warnings`, `partialReasons`, `skippedPaths` | Check what the tool established and which parts of the requested scope it missed. |

For example, a top-level `next` of `{"tool":"localSearch","input":{"cursor":"…"}}` means: call `localSearch` with `{"cursor":"…"}`. The CLI's text output prints the same call as a ready-to-run `# next:` line, and `--all-pages` follows every top-level `next` for you and prints one joined reply. A later page can contain the first result for another query in the same batch. Match it to the question by `index`.

## Pages and size

Set `responseChars` beside `queries` on the first call to request the size of one reply page, for example `{"queries":[…],"responseChars":20000}`. Without it, each query brings an automatic page of `8000` characters: a batch of N queries pages at N × `8000`, the characters N separate calls would return, in one turn. A reply without `responseChars` whose every row is bounded by its own request and states what it has left (a line selection of one file, from `ranges` or `matchString`; one history item's requested sections, each counted whole) and that fits two automatic pages arrives whole, with no `next`. Whole files, searches and trees keep the one-page rule. `structureSearch`, `localSearch`, `ghStructure` and `ghSearchRepo` fill each page with whole rows and continue from the next row (a `limit` sizes page 1 only on `structureSearch` and `ghSearchRepo`; `ghStructure` holds every page to it); `lspSearch` rows page at the automatic window. A search states its exact totals once its scan has covered the scope (page 1 when one page covers it, else the last page); until then a page states how much it scanned (`filesScanned`) and a `related` count call. A `limit` you set cuts the list too, so the reply also carries a top-level `next`: it holds only the rows past your limit. Follow it when your claim needs those rows; a stated `pagination.total` already counts every row. An indivisible value can exceed the target and sets `oversized`. Fixed envelope fields, repeated context and the executable `next` call can also take the delivered page above the target. When a row spans pages, `rowPart` gives the order of its pieces. Append collection items, keep repeated identifiers once and join split text at the returned JSON pointer; every piece states the names of what it belongs to (path, repository, number) whole. A later piece leaves out evidence an earlier piece delivered, or states it in its empty form (`""`, `[]`) where the output schema requires the member, so keep the earlier value. Use the output schema's `collectionPaths` when joining results in a script. For source byte windows, use `offset` to put the text in file order.

## Errors and recovery

An error row's `errorClass` names the recovery:

| `errorClass` | What to do |
|---|---|
| `correctInput` | Fix the field the error names, then send the call again. A cursor that names no saved work (`responseSnapshotExpired`: unknown, edited or expired) is fixed by sending the original request again without `cursor`. |
| `refused` | Do not retry; tell the user: a setting, path policy, credential or quota blocks the call, and the error names it. |
| `unservable` | Use another tool or source; this one cannot answer the request. |
| `transient` | Send the call again unchanged when `retryable` is true, then report what stays unread. |
| `restart` | The source changed (`staleSnapshot`): drop the pages you have and send `next.restart` unchanged. |

[All user guides](README.md) · [Tool reference](OCTOCODE_TOOLS.md) · [CLI exit codes](OCTOCODE_CLI.md#exit-codes) · [Storage and cursor lifetime](STORAGE_AND_LIMITS.md#cache-storage-and-lifecycle) · [Autonomous research](OCTOCODE_ORCHESTRATION.md)
