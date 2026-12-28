# Octocode tools

The catalog has 16 tools. Run `octocode-mcp schema` to list the ones your CLI can run, and `octocode-graph schema` for the two graph tools. Your MCP client's tool list shows which ones it can call. [Enable optional tools](CONFIGURATION.md#tool-availability-cli-and-mcp)

<a id="text-ast-graph-and-lsp-choose-the-evidence-you-need"></a>

## Choose the evidence you need

Run `octocode-mcp schema --view flow` for the agent guide to tool choice and recovery. Add `--json` to read the same guide from the `flow` field. For structured capabilities, use `octocode-mcp schema --view full --json`.

| I want to… | Start with |
|---|---|
| Find a file, phrase, code pattern or caller | [Local code tools](#local-code-tools-reference) |
| Read a file at a tag or find the change that introduced it | [GitHub tools](#github-tools-reference) |
| Find a package release or check it for known advisories | [Packages and advisories](#package-and-advisory-tools) |
| Find passages by meaning | [Classification](#semantic-assessment-reference) |

Within local code, pick the lightest layer that settles the question: `localSearch` matches literal strings and regular expressions across any text file; `structureSearch` `match` and `symbols` read syntax trees (calls, declarations, patterns) without starting a server; `graphBuild` and `graphQuery` map module imports, cycles, hubs and change reach across a repository; `lspSearch` resolves symbol identity (definitions, references, callers, implementations, type hierarchy) through a language server, with labeled syntax fallback when none runs.

For examples that connect multiple tools, see the [question-to-source workflows](../README.md#how-an-agent-uses-octocode). For a request you can adapt, run `octocode-mcp schema <tool> --view variants`. Use `--select operation=<value>` to narrow a schema and `--view output` to look up a result field. [Read a paged answer](TOOL_DATA_CONTRACT.md#executable-continuations)

For AST match rules, run `octocode-mcp schema structureSearch --select operation=match`. Over MCP, read the resource `octocode://contract/input/structureSearch/match`; `resources/templates/list` returns its URI pattern. For a graph operation, run `octocode-graph schema graphQuery --select operation=impact`: graph tools are CLI commands, so no MCP resource serves their schemas.

## Select paths, then search text

| What you know | How to narrow the read |
|---|---|
| Exact file and revision | Go straight to `localFetch` or `ghGetFileContent`. Use `ranges` for known lines, or `matchString` with `regexEngine` for text. |
| Directory and part of a path | Use `structureSearch` with `operation:"files"` or `ghStructure` with `operation:"tree"`. Start with a glob. Use `pathRegex` for more precise alternatives. |
| Indexed GitHub term | `ghSearchCode` finds literal candidates. Add `pathRegex` to filter their paths. A path expression alone cannot search the index. For regex over the contents, read a pinned candidate or search a materialized tree locally. |
| Commit, comparison or PR | `ghGetHistoryItem` can combine a path expression and a text expression. Choose `files` for an inventory, `hunks` for coordinates or `patches` for lines. [Verify both sides](#find-code-in-a-commit-by-path-and-text). |

`pathRegex` uses Rust regex syntax on slash-separated paths below the search directory, without a leading slash. Changed paths are relative to the repository root. A code search naming one exact file also uses its repository path. Match anywhere by default, use `^` and `$` for the entire path or `(?i)` for case-insensitive matching. Existing glob, depth and test filters still apply. For renames, the same old or new path must satisfy both the glob and the regex. A directory need not match for its children to qualify. On GitHub trees a path expression requests recursive results unless you set `maxDepth`.

For example, under `path:"packages"`, use `pathRegex:"^(client|server)/src/index[.]ts$"` to select two entry points. To find a URL **inside** a selected file, pass it in `matchString` with `regexEngine:"literal"`. Use `"rust"` or `"pcre2"` for a text pattern. These settings affect file or patch text independently of path matching. A URL identifying a resource still goes in its tool's locator field. For text across downloaded files, use `localSearch` with a scoped `rgCommand` and reuse the returned paths and lines. Include only the terms and context needed for the claim.

A resource identifier selects the source. For example, `securityCheck` accepts `{"operation":"url","url":"pkg:npm/lodash@4.17.20"}`. A [classification source](OCTOCODE_CLASIFY.md) can use a public HTML URL with a fragment to select a section. For a matched file, pass the returned line ranges into classification. Keep a [stable source](STORAGE_AND_LIMITS.md#narrow-a-read-without-downloading-it-again) while refining the filter.

## Local code tools reference

### `structureSearch`

One tool for a workspace's layout and its code shape; `operation` picks the form. List a directory with `"tree"`. Use `"files"` to filter by name, size or date. This query finds the largest file in the scanned workspace.

```json
{"queries":[{"operation":"files","path":".","entryType":"file","sort":{"by":"bytes","order":"desc"},"limit":1}]}
```

Every entry is a path every local tool takes unchanged: a string entry is its own row path, then its fields, and a folder with several entries on the page is a folder group `{"<folder>/": [entries]}` whose entry path is folder + name. A page holds as many entries as `responseChars` allows; `limit` sizes page 1 only. A folder states its entry count, `src/ (6)`, only where the walk already read it.

For syntax queries, match the file extension to `grammarCapabilities` in `octocode-mcp schema --view full --json` on the installed build. Check `structuralSearch` for matches, `syntaxTree` for nodes and `signatureOutline` for symbols. A provider can report graph declarations without supporting outlines. For inline snippets, check the `parser` enum in `octocode-mcp schema structureSearch --json` as well. For example, Bash uses `parser:"bash"` and language ID `shellscript`. On a file, omit `parser` to let the extension select the grammar. Language servers have independent routes that you can check with `octocode-mcp lsp-server status <file>`.

Find calls or declarations by syntax with `"match"` and a `rule`; a rule can use `$X` to match a single node. `"syntaxTree"` shows the nodes at a line, and `"symbols"` outlines declarations with their modifiers and base types: `1-3: class Walker (exported, abstract, extends Base, implements Runs|Stops)`. On a directory, `match` and `symbols` read a file only when it passes every filter sent: `extensions` as on `files`, `include`, `exclude`, `testCode` and, on `match`, `parser`; an extension they cannot parse (`md`) is named in `diagnostics`, since no file of it was searched. To try a rule on a snippet, pass `content` and `parser` together. A match page fills the caller's `responseChars` and continues at the row it stopped at; `limit` sizes page 1 only. Page 1 reads only the files its page needs: `matchCount` arrives once the scan has read the whole scope, and until then `filesScanned` says how far it got and a related `countMatches` call counts every match. `view: "paths"` lists each matching file instead. Each match row names the declaration it sits in (`enclosing`, an index into its file's `declarations`, whose line and end line read it), and `includeCaptures` adds each capture's text and line.

```json
{"queries":[{"operation":"match","content":"retry(1); log(2)","parser":"typescript","rule":{"pattern":"retry($A)"}}]}
```

For a declaration by name, pass `"operation":"symbols","symbolFilter":{"terms":["outer"]}`. A result like `4-8:function outer` gives both ends for `localFetch` in the returned file. To inspect siblings, list that file's parent with `"operation":"tree","maxDepth":1`. For the file's own outline, use `localFetch` with `"view":"symbols"`.

### `localSearch`

Search with one ripgrep command in `rgCommand`: `rg [flags] PATTERN [PATH…]`, no pipes or shell. Each path is answered as one query, up to 5 in a call. Octocode reads the command itself (no `rg` binary runs), so every hit passes the same secret masking, path policy and paging as every other local tool. Pass the returned path and line to `localFetch` to read the surrounding code.

```json
{"queries":[{"rgCommand":"rg -w Octocode README.md"}]}
```

On the CLI the command is the whole argument: `octocode-mcp localSearch 'rg -w Octocode README.md'`. Set `"minify": true` beside `rgCommand` to skim many hits: each hit line loses its indentation, and rows drop `declarations` and `matchKeys`; context blocks (`-A`/`-B`/`-C`) and long-line windows stay as read.

Flags it reads: `-F` literal, `-P` PCRE2, `-i`/`-s`/`-S` case, `-w`, `-v`, `-U` and `--multiline-dotall`; views `-l`, `--files-without-match`, `-c`, `--count-matches`, `-o`; context `-A`/`-B`/`-C N`; scope `-t TYPE`, `-g GLOB` (`'!GLOB'` excludes), `--hidden`, `--no-ignore` (also lifts the default excludes such as `node_modules`), `-u`/`-uu`, `--max-depth N`, `--tests=exclude|only`, `--sort`/`--sortr path|modified|accessed|created`. Several `-e` patterns are ORed. Flags of output or speed (`-n`, `--stats`, `--json`, `--max-columns`, `--threads`, `--no-messages`) change nothing, since the reply has one form. `-m N` is left out with a warning: every hit is returned, paged by size. Any other flag is refused naming the flag, and a command no path can run (a pattern that does not compile, an unknown `-t` type) is refused once, not once per path.

Each hit is one string, `<line>:<text>` with its tags (`in N` names the enclosing declaration in the file's `declarations`, `to N` a multiline hit's last line, `col N` the hit's column): [hit rows](TOOL_DATA_CONTRACT.md#read-content). A hit on a long line shows the part around it and none of the context lines asked for; a warning says so, and the reply's `localFetch` call reads both. Page 1 states `matchCount` and `matchedFiles` when its scan covered the scope; on a larger scope it states `filesScanned` and a `related` `rgCommand` call with `--count-matches`, and the walk's last page states the totals.

### `localFetch`

Read a known file. Each view drops more than the one before it:

| `view` | What it drops | Use it for |
|---|---|---|
| `content` (default) | Blank lines only | Quotations, edits, formatting |
| `auto` | Indentation and spare spaces; every comment stays | Logic |
| `compact` | Also comments, except doc comments, safety notes and directives | Long code you will not quote |

Line numbers are always the file's, and `minified: true` marks a row that is not exact. `auto` chooses once for the entire selection, after block expansion and redaction: it keeps fewer than five nonblank lines exact, and a longer selection too unless the format supports it, code and matches survive, and the savings cover the cost across pages. `compact` also tries short selections. JSON and JSONC lose only their indentation in both. Omitting `view` here returns exact text, because an edit needs it; [`output.minifyDefault`](CONFIGURATION.md) can make it `compact`.

A read, or a `localSearch` page, whose text holds bidirectional controls, zero-width or tag characters warns with their kinds and lines. The text itself is unchanged.

`ranges` uses inclusive line numbers starting at 1. Use `matchString` with `block: true` to read the enclosing declaration or Markdown section, or `view: "symbols"` to see an outline. This query reads the `## Install` section of a README.

```json
{"queries":[{"path":"README.md","matchString":["## Install"],"block":true}]}
```

On MCP or the CLI with `--lean`, a batch can mix `hits` and `content`. For example, a zero-context search might return `2:first` and `7:second` in `hits`. The jump tells you lines 3 through 6 were outside the match. A range in the next query still returns numbered `content`. This also applies to `ghGetFileContent`.

A read that runs past one page can lead its first page with a marked block of at most half the page: `[outline]` or `[outline: top level]` for a whole-file read (the declarations that page does not already show whole), `[hits]` (the hit line numbers by declaration) for a `matchString` read with `contextLines` or `block`. A one-page `matchString` read states in `[hits]` the declarations or sections its hits are in, where the page does not show them whole. A `matchString` no line holds as text, but that holds regex syntax, is read as a regex with a warning, at any file size; send `regexEngine` to choose. `contextLines` takes `{before, after}` or one number for both. Each row reads as `grep -n -C` prints it: `12:text` for a selected or hit line, `11-text` for a context line. [Read content](TOOL_DATA_CONTRACT.md#read-content)

### Graph package · `graphBuild` and `graphQuery`

Build a snapshot of a directory, then query the same path for importers, cycles or the reach of a change. In an unfamiliar scope, `map` lists every file most central first, with its rank, fan-in, fan-out and the declarations other files use, as signatures. Each call, use, inheritance and passed-value row states its `confidence` and how it was bound (`via`), and `confidence: "high"` keeps only bound edges, `impact` included. To reuse a specific snapshot, pass the build's `graph` value. Both are commands of the graph package's CLI (`npx -y @octocodeai/octocode-graph graphBuild '<json>'`), not MCP tools, and `octocode-mcp` does not run them. For agents, the graph package's MCP server (`octocode-graph mcp`) serves six saved-graph tools: `build_graph`, `query_graph`, `refresh_graph`, `diff_graph`, `check_graph` and `link_graph`. [Code graph examples](OCTOCODE_GRAPH.md)

### `lspSearch`

Find a symbol's definition, references or callers. Start with its file and name. Without a `line`, the name anchors at its one declaration in that file. A member anchors by its path in the file's outline, `Class/method` or `Outer/Inner/method`, and a `definition` of it shows the whole member. Add the line from a source read to anchor a use, or when the file declares the name more than once (the refusal lists each line). A `documentSymbols` outline lists declarations and their members and counts the symbols inside function and method bodies; `locals: true` lists those too. With `maxDepth: 1` its first pages list only the top-level declarations, a warning counts the members each holds, and the pages after them list those members, each naming its parent. A `references` row or `callers` call site of a method that reaches it through an interface or abstract method it implements names that declaration as `through`; a direct call has none. Each location row names the declaration around it by `enclosing`, an index into its file's `declarations` (`symbolName`, `kind`, `line`, `endLine`), and the `Self` uses of a Rust type inside one impl or type block are one `role: "self"` row whose `sites` list each use. Hits on one line are one row whose `sites` list each column, and `pagination` counts hits, as `matchCount` does. A later page is cut from the answer page 1 computed, without asking the server again; it goes stale only when a file of a row not yet served changed. `callers` and `references` of a Rust impl method include the calls through `dyn Trait` or a generic bound of the trait method it implements, marked `through`. A name the file only imports anchors on its import binding when `line` is omitted. A top-level declaration that its TS/JS module does not export reaches only its own file: no importer scan runs for it. A hierarchy walk that stops at its cap lists each unexpanded parent with the `next` key (`resume`) that continues from it. `callers` or `callees` on a type, enum, trait or constant answers empty with `category: "notCallable"` (use `references` or `implementation`), and standard-library callees (TypeScript `lib.*.d.ts`, Rust std) are listed by name in `builtinLib`, outside the call graph. `octocode-mcp lsp-server status <file>` shows which language server handles the file.

<a id="typescript-backends"></a>

#### TypeScript and JavaScript servers

A default npm install includes the optional `tsgo` package (`@typescript/native-preview`) on supported platforms. Octocode also resolves TypeScript 7 native LSP (`@typescript/native-<platform>` or `tsc --lsp` when trusted) for TypeScript (`.ts`, `.tsx`, `.mts`, `.cts`). JavaScript (`.js`, `.jsx`, `.mjs`, `.cjs`) uses `typescript-language-server` when installed, and TypeScript falls back to `typescript-language-server` if the native TypeScript server cannot start. A language-server result resolves symbol identity; when no server runs, a supported file returns partial syntax candidates (`lsp.level: "syntax"`) to check in source. [Language servers and custom configuration](OCTOCODE_CLI.md#language-servers)

<a id="subtypes-and-implementations-without-an-answer-in-time"></a>

#### Subtypes and implementations without an answer in time

On a type declaration, `subtypes` and `implementation` race the language server against a syntax scan of workspace heritage clauses, giving the server 20 s after the scan finishes. If the server fails or misses that window, the row returns the partial syntax candidates (`isPartial: true`, `lsp.source: "native-graph-facts"`) with a warning and a `related` call to retry the server. When the server answers `implementation` and the scan finds declarations it left out, those extra rows are appended and flagged the same way.

#### First call on a cold workspace

Project indexing and dependency downloads can outlast an MCP call. If the response reports `languageServerIndexing` or a timeout while the server was still working, keep the session open. Inspect the source while loading continues, then retry once after progress. A syntax fallback cannot confirm a type. If the server was idle, check diagnostics and the [server and cache settings](CONFIGURATION.md#language-servers-lsp-serversjson).

A saved outline can answer for an unchanged file. Saved workspace symbols and definitions require an unchanged workspace fingerprint. Each saved answer carries a warning.

With the default `targeted` prewarm setting, the first `lspSearch` enables later file and manifest reads to warm eligible servers. Heavy servers such as rust-analyzer need an explicit request. An empty, explicitly configured Go module cache can also defer startup until a request can load dependencies. One-shot CLI calls do not prewarm.

#### Fetched code

Language servers are off by default for cloned repositories, materialized files and URL captures. You can still search their text and syntax. [Trust for project code](SECURITY.md#trust-for-project-code) With `lsp.trustFetchedCode` on, a server starts there without loading dependencies (rust-analyzer's `cargo.noDeps`; a custom server's `fetchedInitializationOptions`), so names defined in other packages can have no location; each answer says so.

## GitHub tools reference

With deferred MCP tools, look up the exact name for the current step. The research skill includes this map before the first lookup. A host using core directly can supply `researchToolRouting(listed)` once, filtered to its authorized Octocode catalog. Keep the full typed schemas available for selection.

For a native host, run `octocode-mcp schema --view routing` in the server's directory with its environment. Use the single line of stdout as host instructions **before** discovery. For JSON, read the `routing` field from `octocode-mcp schema --view routing --json`. For example, a server using the GitHub preset can generate its hint with `OCTOCODE_TOOLS_PRESET=github octocode-mcp schema --view routing`.

Generate once per tool configuration. Refresh on permission or catalog changes. Skip empty output and avoid adding a second hint if the skill is already loaded. If your host hides additional tools, use the Core helper with its filtered list instead. The hint guides selection. It cannot grant access or force a client to defer schemas.

### Smaller listings for eager MCP clients

For a client that loads every tool definition up front, try `octocode-mcp mcp --signatures`. It puts the query fields and choices in each tool description. A `?` marks an optional field, brackets mark an array and `|` separates choices. Batch limits and cursors stay in the input schema. Request the full definition with `octocode://contract/tools/{name}` or run `octocode-mcp schema <name> --view query`.

In this mode the client sees each query as an open object. Octocode validates the complete request when called. Clients that require typed fields for form generation, strict argument checks or autocomplete should use the default `octocode-mcp mcp`. The flag affects discovery only. It does not shorten replies, change tool permissions or enable additional tools.

For a client with a small output window, request only the lines, fields or patch needed to verify the claim. A PR and its merge commit can carry the same patch. Read both when comparing them or when one leaves a gap. Use [responseChars and continuations](TOOL_DATA_CONTRACT.md#pages-and-size) if a batch would exceed the client window.

Skip repository discovery when you know the repository. For a package, resolve the exact version with `artifactSearch` and verify the package name at the returned revision. A complete unfiltered listing of its directory can establish that a child is absent at that revision. A search miss cannot. Use `ghSearchCode` with `matchIn: ["path"]` for filenames or `fields: ["path"]` for files containing text. If a hit already answers the question, cite it. Otherwise carry its path and `commitSha` into `ghGetFileContent` as `path` and `ref`. A pinned read can omit the SHA you sent. For history, use `fields` on `ghSearchHistory` to select columns and `sections` on `ghGetHistoryItem` to read parts of one item. Follow a top-level `next` with its input alone.

### Find with Octocode, act with `gh`

The GitHub tools only read GitHub. They send no write request and refuse GraphQL mutations, even when your token allows writes. Clones, downloaded files and caches go to the Octocode home on your machine. `octocode-mcp auth login` asks GitHub for a token and saves it there.

To change something on GitHub, find and prove it with Octocode, then act with the [GitHub CLI](https://cli.github.com) (`gh`).

| Goal | Find and prove with Octocode | Act with `gh` |
|---|---|---|
| Review or merge a pull request | `ghGetHistoryItem` reads its files, patches and discussion. | `gh pr checkout`, `gh pr review`, `gh pr merge` |
| Propose a fix | `ghSearchHistory` finds the commit that caused the bug, and `ghGetHistoryItem` shows its patch. | `gh pr create` |
| Report a bug | `ghSearchHistory` finds issues that already cover it. | `gh issue create` |
| Rerun failed CI | `ghSearchHistory` `workflowRun` finds the run, and `next.log` shows the failure. | `gh run rerun <run-id> --failed` |
| Publish a release, or manage secrets and projects | None | `gh release`, `gh secret`, `gh project` |

A `gh auth login` can serve both: Octocode uses the `gh` login when it finds no token of its own. `gh` can't use an Octocode sign-in. [Token resolution](AUTHENTICATION.md#github-token-resolution)

### `ghSearchRepo`

Find a repository by keyword or list an owner's repositories. An absent field is unknown. For owner listings, use `filters.archive: "include"` to keep rows with unknown archive status. Use the returned `owner` and `repo` for later reads. A keyword of several words is one exact phrase; `OR` inside one keyword joins alternatives and `NOT` excludes (`http OR grpc`, `NOT web`). When nothing matches, the reply's `related` call asks the wider searches that match something. A `limit` sizes the first page; each later page holds as many rows as the response page does and continues from its row. An owner listing's first page counts the repositories it lists (`pagination.total`), and a `list` that names a `repo` reads that repository as `get`. A search without `owner` leaves forks out, as GitHub does; `filters.fork` is `"include"` or `"only"` to change that, and `filters.archive` takes the same values. A search past GitHub's 1,000-result window carries `next.split`: the same search cut by creation date; a part still past the window carries its own split.

### `ghSearchCode`

**Select files first, then read lines.** Each `keywords` entry is required in the file (AND). Each `matchString` entry is a literal alternative (OR). Combine the two to require every keyword and at least one alternative. The terms can be on different lines. The reply shows lines containing any positive term, so a single line need not prove the entire query.

| Goal | Fields beside `owner` and `repo` |
|---|---|
| Both names in a file | `"keywords":["limitFunction","rejectOnClear"]` |
| Either name | `"matchString":["limitFunction","rejectOnClear"]` |
| A required term and either name | `"keywords":["concurrency"],"matchString":["limitFunction","rejectOnClear"]` |
| Only the paths containing those terms | Add `"fields":["path"]` |
| Search filenames instead of contents | Set `"matchIn":["path"]` |

Budget one index search per distinct alternative per page. ASCII case variants share a search. An alternative already required by the keywords makes the OR group redundant for selecting files. Its other terms still contribute hit lines. One known file can be read directly.

Search GitHub's default-branch index. A requested `ref` checks indexed candidates at that revision. An empty index result never proves absence, at any ref: the index can lack a repository, a fork, a file over its size limit or a recent change. Its coverage is partial and says so, and its related `ghStructure` call lists the searched folder (or the root) at the requested ref, filtered by the call's own `include`, `exclude` and `testCode`, or by the file names it asked for (`nameContains`, the keywords of a path search, each with every extension) at any depth. Only a `path` read whole states complete coverage.

For a different ref, keep the ref, list its tree with `ghStructure` and batch targeted `ghGetFileContent` reads of likely files. If you already have the paths, go straight to the reads. Consecutive paths in `alsoAt` share the displayed matches. A file excluded by multiple alternatives counts once per page. GitHub allows 10 code searches a minute. A `path` naming one file in one repository reads that file and spends no search; several names in it are one `matchString`. For [GitHub’s REST code index](https://docs.github.com/en/search-github/searching-on-github/searching-code), Octocode merges separate searches to implement OR. A keyword that spells `a OR b` is searched as text first; when nothing holds it, it is read as its alternatives, with a warning. `NOT x` leaves out the files that hold `x`; SQL's `NOT NULL` is searched as text first.

All `extensions` are one initial search, and the folders, file names and extensions that every `include` glob states are part of it. GitHub can answer one form of a search with nothing while another form finds the file, so an empty page is asked once more in another form while quota remains. `include`, `exclude` and `testCode` filter hits by path with the local tools' glob rule and test-path convention; a page they thin is refilled from the next page while search quota remains, and the reply counts what each filter left out. Page 1 of a walk over several pages states GitHub's own count in `reportedFiles`; a row cut to fit the window states every hit's line number in `matchedLines`. A line over 4 KB is listed as windows around its hits, each ending `(col N)`, N the hit's column. A file past the read bound is not scanned: the reply is partial (`fileTooLarge`), states the file's size, and its `readHits` call checks the file with `ghGetFileContent`.

### `ghStructure`

To inspect files beside `crates/core/main.rs`, list `path: "crates/core"` at the same ref with `maxDepth: 1`. Globs are relative to that directory. A trailing slash selects a folder. At depth one a glob such as `flags/**` cannot reach its children. When the listing confirms the folder and the filters allow it, the empty result offers a pinned, read-only query for that folder. If you change the root yourself, rebase exclusions first.

For siblings, send the parent path and a pinned ref. Links with ambiguous delimiters give their full `path` and literal `symlinkTarget`. In lean JSON, resolve `entries` against the returned path or the input path. Reuse the input commit if an identical SHA was omitted. For exact lines, start with `ghGetFileContent` and one `matchString` array. Zero context is the default. Cite the number before each row's `:` or `-` directly; a number skipped inside a window is an empty line. Add `block:true` to check a declaration or its exits.

Browse a repository tree, list refs, or see its languages. Use `ref` to select a tag, branch or commit. A `path` that differs from one path only in case is read as that path, with a warning, as in `ghGetFileContent`. Set `materialize: true` to download selected files for repeated local searches. `exclude` and `testCode` filter a tree the way `structureSearch` does (the local glob rule, the test-path convention), and the first page counts what each left out (`excludedCount`, `testCodeExcluded`). A folder whose entries the page does not show states how many it holds, `src/ (120)`, only where a read already covered it (no request is made for a count): a one-level listing reads its folder's own tree, a deeper one its recursive tree, and a later listing of that commit at or below a held recursive tree sends no request. A count is every entry below the folder, whatever the filters keep. A tree GitHub truncates (a repository the size of Linux) is walked folder by folder and listed as the walk finds entries, its first page as soon as it is full. In `files`, standalone strings and folder keys are relative to the repository root. Join each folder key to its child name once. Only the lean `entries` form uses the listed directory as its base. Without `limit`, a tree or refs page holds as many rows as the response page does and the next page continues from its row; the first refs page counts the tags and branches (`summary`).

### `ghGetFileContent`

For several files in one repository, put `owner` and `repo` beside `queries`. Share `ref` there too or set individual revisions on the rows. Omit shared fields from every row. To mix repositories, put all source fields on the rows.

```json
{"owner":"sindresorhus","repo":"is","ref":"e9c026c611c1160eaad50da00be4e676b626018f","queries":[{"path":"source/index.ts","ranges":[{"startLine":1,"endLine":20}]},{"path":"source/types.ts","view":"symbols"}]}
```

Group known ranges in one query when the repository, revision and path match. For example, `"ranges":[{"startLine":12,"endLine":18},{"startLine":71,"endLine":80}]` reads two windows without requesting the gap. Overlapping windows share lines. Use the numbered source rows for citations and check the whole relevant scope before claiming absence.

Carry `owner`, `repo`, `path` and the search result’s `commitSha` into the read, using the SHA as `ref`. For the same hit lines, put the positive keywords and alternatives together in `matchString`. A reader returns lines matching **any** entry. Set `regexEngine: "literal"` and `caseMode: "insensitive"` to match the search. Otherwise smart case treats uppercase letters as significant, and a literal miss can trigger a regex retry. Use `regexEngine: "rust"` or `"pcre2"` for intentional regexes.

Read a known path in a repository. For structured data, `matchKeys` locates the first key or element on the hit line. When a line contains several keys, check the actual matched text before attributing the hit to one of them. Use the complete declaration span from the hit in `ranges`. For one known line set both `startLine` and `endLine` to it and add `block: true`. An omitted end runs to the end of the file.

For a condition inside a function, request the matching expression and a few `contextLines`. When you know only names, send them together in `matchString` and use `block: true` for bodies. For the layout inside a file, start with `view: "symbols"`. The views are those of `localFetch`, but an omitted `view` is `auto` for a whole file, `ranges` or `block: true`, since these files are not edited in place, and `content` for a plain `matchString`. Use `view: "content"` for quotations or formatting. Follow the returned continuation to keep the same revision and view.

For PRs, request `patches` from `ghGetHistoryItem` and follow all pages. Read surrounding code separately at the head for additions and at the compared old revision and path for deletions. A compact source view can hide a change to a comment. The source setting leaves patches and discussion unchanged.

#### Read both sides of a change

The [Vue patch example](#find-code-in-a-commit-by-path-and-text) identifies an old line at 404 and a new one at 406. Keep the shared repository on the batch and pin each range to its own revision.

```json
{"owner":"vuejs","repo":"core","queries":[{"ref":"898e2ca2441ea3ac064f3b38db47a0aa1b7a556d","path":"packages/runtime-core/src/hydration.ts","ranges":[{"startLine":402,"endLine":405}]},{"ref":"3859af4066edeba647e886decb9b4737d7f371cc","path":"packages/runtime-core/src/hydration.ts","ranges":[{"startLine":404,"endLine":407}]}]}
```

### `ghSearchHistory`

Find commits, pull requests and issues. For a PR target branch, request `baseRef` in `fields`. This keeps the actual branch even if it is the default. Ordinary summaries omit a known default. Search results can be ranked by relevance, so compare `mergedAt` across the complete candidate window for the latest merge.

This request finds commits that changed the README in a public repository.

```json
{"queries":[{"operation":"commit","owner":"octocat","repo":"Hello-World","path":"README"}]}
```

`keywords` takes operators: `["regex", "unicode OR pcre2"]` is `regex` beside either word, and `NOT web` excludes one. A word with a leading dash (`-web`) is text; a warning says so. `labels` must all match; `"bug,ui"` is either one. Commit search has no grouping, so a request that mixes AND and OR there is refused with a ready call that runs one search per combination.

Each row is one line: the pull request or issue number, commit SHA or run id, its date and author, one token per further fact, then the title after the first `: ` ([history rows](TOOL_DATA_CONTRACT.md#read-content)). A `body` requested in `fields` is the one `ghGetHistoryItem` shows: HTML comments GitHub hides are left out with a notice, and comments inside code stay.

`workflowRun` lists a repository's GitHub Actions runs, newest first, filtered by `workflow` (a file name such as `ci.yml`, or an id), `ref` (the branch, tag or commit it ran on), event, status or conclusion, and creation date. `codeScanningAlert` and `dependabotAlert` list security alerts; GitHub serves them only to a token with the `security_events` (or `repo`) scope whose account can see the repository's alerts, and a refusal names what is missing rather than reading as no alerts.

`diff` finds the commits that added or removed `matchString` in a file, like `git log -S`: the history is read from a [clone store](#ghclonerepo), so it needs what `ghCloneRepo` needs. The reply states the commit, path and number of commits searched. A `next` call continues the same walk.

Each distinct pattern is counted separately and case-sensitively. A file appears once if any count changed. For one pattern, `+2=file` means two more matches. For several, `1:-2,2:+2=file` means the first pattern lost two matches and the second gained two. Repeated patterns use their first position. The path is omitted when it equals the requested path.

```json
{"queries":[{"operation":"diff","owner":"BurntSushi","repo":"ripgrep","matchString":["max_columns_preview"]}]}
```

### `ghGetHistoryItem`

If you know the changed paths, request `sections:["patches"]` with `include` directly. For a focused question across an unfamiliar PR, start with `sections:["files"]` to locate both implementation and tests. Batch the relevant patch reads. Use `matchString` and `contextLines` for specific assertions and read the surrounding setup if it affects the conclusion. For a complete review, walk the unfiltered patches and report any unavailable files.

For inline PR feedback, request `sections:["reviewComments"]`. To follow one file, use `reviewPath` with the exact repository-relative path recorded on the thread's first comment. It selects the thread with its replies. A human reply keeps an automated parent when you request `bots:false`. Leave `bots` unset for a complete review. The `include` globs select changed files and patches independently of the discussion.

```json
{
  "queries": [
    {
      "owner": "vuejs",
      "repo": "core",
      "operation": "pullRequest",
      "number": 15035,
      "reviewPath": "packages/runtime-core/src/hydration.ts",
      "bots": false
    }
  ]
}
```

For a complete read, increase the top-level `responseChars` if the client can accept a larger page. Follow each top-level `next` with its supplied input. A retry after an error can reuse the same cursor. Check warnings and partial coverage before reporting a file has no feedback.

Read a commit, pull request or issue, or compare two refs. A file inventory groups siblings when shorter, in first-directory order. Ambiguous names use objects with a group-relative or full `path` and a full `previousPath` for renames. GitHub numbers issues and pull requests together: a number of the other kind is read as what it is, with a warning. For PR totals, start with `sections: ["files"]`. Sum additions and deletions only when the full inventory and counts are available. For a quote, request `sections: ["patches"]` and narrow by `include` or `matchString`. Omit `sections` for general metadata. For a commit message and its diff, or comparison counts and their patch evidence, request `sections: ["stats", "patches"]` together. Read the metadata on the first page and follow the file continuation for the rest. Only pull requests accept `commitFiles`. Use `octocode-mcp schema ghGetHistoryItem --select operation=commit` for the sections available on a commit. `sections: ["hunks"]` lists each changed file with one line per `@@` hunk header and no patch text, to pick the patch to read; `include` narrows the files (on a comparison, also the commits that touch one). A read that asks for several sections continues all of them through the one top-level `next`; a `next.<section>` left on a row reads a section the request did not ask for.

`workflowRun` reads one Actions run by its `runId`: its jobs with their steps, failed first, and no log. When runtime settings matter, inspect the log even on success. An action can warn about unrecognized inputs and run with defaults. A failed job's `next.log` call reads its log, the first window ending at the failure (`##[error]`), without ANSI escapes or timestamps; `jobId` reads one job's log.

#### Find code in a commit by path and text

For a known SHA, start with `ghGetHistoryItem`. Choose the smallest answer that settles the question. These requests use the same [Vue commit](https://github.com/vuejs/core/commit/3859af4066edeba647e886decb9b4737d7f371cc).

1. To discover changed paths, list the files. Skip this step if you already know the path.

```json
{"queries":[{"operation":"commit","owner":"vuejs","repo":"core","ref":"3859af4066edeba647e886decb9b4737d7f371cc","sections":["files"]}]}
```

2. To locate a change, select paths with `include` and search their diffs with `matchString`. The entries are alternatives. Choose `regexEngine:"literal"` for exact text and `caseMode:"sensitive"` for exact case. A `hunks` request returns matching headers. Omit `matchString` to list all headers in scope. For the actual lines, switch to `patches`. Add `contextLines` only alongside `matchString`.

```json
{"queries":[{"operation":"commit","owner":"vuejs","repo":"core","ref":"3859af4066edeba647e886decb9b4737d7f371cc","sections":["patches"],"include":["packages/runtime-core/src/hydration.ts"],"matchString":["subTree.anchor"],"regexEngine":"literal"}]}
```

3. Use the line number on its own side of the diff. Here the old line is 404 in the parent and the new line is 406 in the commit. For a renamed file use the former path on the parent. An unchanged context line or a hunk header can match without any edit to that text. Check the `+` or `-` mark before claiming a change. For surrounding logic [read the parent and commit together](#read-both-sides-of-a-change).

If a patch is unavailable, inspect both readable sides and keep any remaining gap explicit. For totals or absence follow every top-level `next.input` and check partial coverage. On a PR, use separate queries in one batch when the patch and the discussion need different text filters.

When the commit is unknown, use [history search](#ghsearchhistory). Commit `keywords` search messages. Use a path and ref to list commits touching a file, or use the clone-enabled `diff` operation to find a change in the occurrence count of a term. A move or rewrite preserving that count can be absent from `diff`. For repeated searches in the source at one revision, request a sparse [checkout](#ghclonerepo), then use `localSearch` and pass the resulting path and ranges to `localFetch`. Verify the checkout SHA before citing it.

### `ghCloneRepo`

Create a checkout for repeated local searches. Pass the returned `path` to the local tools and cite its `commitSha` with your findings. Use `paths` for a sparse checkout. Cloning requires Git and persistent storage; over MCP it also needs `tools.enableClone` with the local tools on. [Storage settings](STORAGE_AND_LIMITS.md#cache-storage-and-lifecycle)

## Package and advisory tools

### `artifactSearch`

Resolve the version from your lockfile to registry metadata and its source repository, or search a registry by keywords. The supported ecosystems are npm, PyPI, crates, Maven, NuGet, Go, Packagist and RubyGems. Use `view: "details"` for dependencies and license information.

```json
{"queries":[{"operation":"resolve","ecosystem":"npm","packageName":"zod","version":"3.22.4"}]}
```

For an npm command with a release commit and a known package directory, the suggested read targets the manifest and, when they fit in one request, its executable paths. If the registry omits the directory, the suggested tree lists candidate manifests at that commit. Check the manifest name and version before following its `bin` entry. A missing built file in Git says nothing about the published archive.

Read a returned `ref` with its `verification` field: `provenance` and `tag` tie the ref to the release, `registryRef` is the registry's unconfirmed claim, and `defaultBranch` means no release ref was found, so the default branch can hold another version. When a release tag verifies a commit, `releaseTag` gives its exact spelling, even if it matches the version. Use `commitSha` as the read ref when available, otherwise use `ref`. For a GitHub source, pass the owner, repository and chosen ref to `ghGetFileContent`. For a source hosted elsewhere, use its repository URL.

### `securityCheck`

Check a specific package version, repository, commit, advisory ID or package URL for known advisories. Over MCP it needs `tools.enableSecurity`. The summary reports affected versions and available upgrades when established, each advisory by its one-line title (the record's summary, else the first sentence of its details). Use `view: "details"` for advisory sources and version ranges, then use `artifactSearch` to inspect a proposed upgrade. A verdict is always about one version: for a range such as `^4.17.0` or a tag such as `latest`, `answer` names the version it resolved to and checked. Where no registry resolves the range, the reply lists the package's advisories without a verdict and asks for one exact version. An empty result means no known advisory matched the query, not that the package is safe. Repository and package rows also carry the public source repository's OpenSSF Scorecard from deps.dev: its score, scan date and the checks scoring 0 to 9 (`{"Code-Review": 7}`); `view: "details"` adds every check with its reason and documentation, inconclusive (-1) checks, and the commit (`commitSha`) and Scorecard version that produced it. A repository with no published Scorecard is unscored, not clean. [What gets sent](SECURITY.md#advisory-egress)

## Semantic assessment reference

### `clasify`

Ask a question about a file, image, page or set of search results. It appears when `OCTOCODE_TYPESAFE_KEY` is set. A fresh evaluation sends the selected evidence to the configured provider, which bills per input token. Follow `next.read` to inspect the supporting source. [Setup, budgets and examples](OCTOCODE_CLASIFY.md)

### Keep rows by meaning

Give `clasify` a tool query as its source and describe what you want to find with `predicates`. [Filter search hits](OCTOCODE_CLASIFY.md#filter-search-hits)

[All user guides](README.md) · [Read tool results](TOOL_DATA_CONTRACT.md) · [Code graph](OCTOCODE_GRAPH.md) · [Classification](OCTOCODE_CLASIFY.md) · [Autonomous research](OCTOCODE_ORCHESTRATION.md)
