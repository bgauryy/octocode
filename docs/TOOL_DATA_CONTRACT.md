# Read tool results

Use `--json` in the CLI to get structured results. MCP returns JSON in its text block by default. To look up a field, run `octocode-mcp schema <tool> --view output`.

## Requests

Send independent questions to one tool in `queries`. Each result's `index` is the position of its question, starting at zero. Most tools accept up to five queries per call. `graphBuild` accepts one.

```bash
octocode-mcp localFetch '{"queries":[{"path":"README.md","ranges":[{"startLine":1,"endLine":1}]}]}' --json
```

The reply's first row starts with `{"index":0,"data":{` and holds the line it read.

## Result rows

Every row carries `data`. Its `status` says when the row is not plain evidence:

| `status` | Meaning |
|---|---|
| absent | The row holds evidence. |
| `empty` | Nothing in the requested scope matched; the row's other facts still hold. |
| `error` | `errorCode` and `error` say why; the row can include a recovery call. |
| `outOfRange` | The page starts past the end; `pagination.total` states the size. |

A batch can contain both successful and failed rows.

## Shared facts

If a row omits a repository, revision or other repeated field, look in the containing group, the row's `data`, `shared.data` and the original request. For grouped file names, join the directory and file name to get the path. A `structureSearch` or `ghStructure` tree row names every entry from its `path` (or the request's; none on GitHub: the repository root): join that path, the group's `dir` when there is one, and the entry.

A local row read inside a git checkout states that checkout once: `commitSha`, `ref` and `remote` (`.git` itself is never readable). When the one file a row read differs from `commitSha`, `worktree` says how (`modified`, `untracked`, `ignored`, or `unverified` when the object store cannot tell), so a citation at that commit is never silently wrong; `repoPath` gives the file's path in its repository when `path` is not already that path (a nested repository, or a workspace inside one), the path a GitHub read of `remote` takes.

## Read content

A source read's `content` numbers each line (`<line>\t<text>`): `--` separates two windows, and a number skipped inside a window is an empty line left out, so the window rebuilds exactly (its first and last line and a matched line always show). A file whose lines end in CRLF shows each row without its `\r`. A first page that does not hold the whole read leads with a map, then `--` and its lines, and its `next` reads on after them: a whole-file read, the file's outline as `view: "symbols"` gives it; a `matchString` read, every hit line, each run inside one declaration behind that declaration's `start-end` row, with each pattern's hit lines in `warnings` when there are several. A cut row has `pagination.total` (or `totalLines`) less `offset` and `length` lines left.

Hits and outline rows are one string each, in the same gutter: `<line>\t<text>`, then the row's other facts as tags in parentheses. A `localSearch` hit tags `in N` (its enclosing declaration, an index into the file's `declarations`), `declares N` (the declaration its line opens), `end N`, `col N` (the hit's 1-based column, in UTF-16 units), `count N`, `lines A|B` (its `matchedLines`) and `more {json}` for any other field; a hit that would not read back from its string stays an object. A declaration row tags `end N`, `doc N`, `start N`, `col N`, `members N`, `exported`, `as A|B`, `parent NAME at N`, `path P` and `test F`, indented two spaces per member depth. `ghSearchCode` lists each hit line as `<line>\t<text>`; a line over 4 KB comes as windows around its hits, `<line>\t<text> (col N)`, N the hit's column, and `next.readHits` reads it whole. `ghSearchHistory` lists each pull request, issue, commit or run as one line: its number (`owner/repo#number` on a page of several repositories) or SHA, date and author, then one token per further fact (`merged@<date>`, `comments=3`), then the title after the first `: `; a row a line cannot spell (a `fields` pick, labels, a body) stays an object.

## Executable continuations

| In the response | How to use it |
|---|---|
| Top-level `next` | Fetch the next page. Send its `input` unchanged to its `tool`. Repeat until the response has no top-level `next`. |
| A row's `next.*` | Open the branch you need, such as a patch, a source read, or a retry. A classifier confirmation can authorize additional paid work. |
| `related` | Start a suggested follow-up query. |
| `warnings`, `isPartial`, `skippedPaths` | Check what the tool established and which parts of the requested scope it missed. |

For example, a top-level `next` of `{"tool":"localSearch","input":{"cursor":"…"}}` means: call `localSearch` with `{"cursor":"…"}`. The CLI's text output prints the same call as a ready-to-run `# next:` line, and `--all-pages` follows every top-level `next` for you and prints one joined reply. A later page can contain the first result for another query in the same batch. Match it to the question by `index`.

## Pages and size

Set `responseChars` beside `queries` on the first call to request the size of one reply page, for example `{"queries":[…],"responseChars":20000}`. Without it, each query brings an automatic page of `8000` characters: a batch of N queries pages at N × `8000`, the characters N separate calls would return, in one turn. A reply without `responseChars` whose every row is bounded by its own request and states what it has left (a line selection of one file, from `ranges` or `matchString`; one history item's requested sections, each counted whole) and that fits two automatic pages arrives whole, with no `next`. Whole files, searches and trees keep the one-page rule. `structureSearch`, `localSearch`, `ghStructure` and `ghSearchRepo` fill each page with whole rows and continue from the next row; `astSearch` and `lspSearch` rows page at the automatic window. A search states its exact totals once its scan has covered the scope (page 1 when one page covers it, else the last page); until then a page states how much it scanned (`filesScanned`) and a `related` count call. A `limit` you set cuts the list too, so the reply also carries a top-level `next`: it holds only the rows past your limit. Follow it when your claim needs those rows; a stated `pagination.total` already counts every row. An indivisible value can exceed the target and sets `oversized`. Fixed envelope fields, repeated context and the executable `next` call can also take the delivered page above the target. When a row spans pages, `rowPart` gives the order of its pieces. Append collection items, keep repeated identifiers once and join split text at the returned JSON pointer. Use the output schema's `collectionPaths` when joining results in a script. For source byte windows, use `offset` to put the text in file order.

## Errors and recovery

An error row's `errorClass` names the recovery:

| `errorClass` | What to do |
|---|---|
| `correctInput` | Fix the field the error names, then send the call again. |
| `refused` | Do not retry; tell the user: a setting, path policy, credential or quota blocks the call, and the error names it. |
| `unservable` | Use another tool or source; this one cannot answer the request. |
| `transient` | Send the call again unchanged when `retryable` is true, then report what stays unread. |
| `restart` | The snapshot expired or the source changed (`staleSnapshot`): drop the pages you have and send `next.restart` unchanged. |

[All user guides](README.md) · [Tool reference](OCTOCODE_TOOLS.md) · [CLI exit codes](OCTOCODE_CLI.md#exit-codes) · [Storage and cursor lifetime](STORAGE_AND_LIMITS.md#cache-storage-and-lifecycle) · [Autonomous research](OCTOCODE_ORCHESTRATION.md)
