# Supported languages and features

Use the [tools reference](../../../../docs/OCTOCODE_TOOLS.md) to [choose the evidence you need](../../../../docs/OCTOCODE_TOOLS.md#text-ast-graph-and-lsp-choose-the-evidence-you-need). Tree-sitter is compiled into Octocode. No extra npm package or Tree-sitter CLI is required. Check the binary that will answer the request. For semantic queries, follow the [language server setup](../../../../docs/OCTOCODE_CLI.md#language-servers).

```bash
octocode-mcp schema --view full --json | node -e 'console.log(JSON.parse(require("node:fs").readFileSync(0)).grammarCapabilities)'
```

## Language matrix

The [standard release](../../crates/runtime/Cargo.toml) enables **9 search and graph grammars covering 18 extensions**. Development builds and releases with all optional grammars enable **17 search and graph grammars covering 42 extensions**. Additional providers contribute graph facts for two extensions in standard builds and three in all-grammar builds, for totals of **20** and **45** graph extensions respectively. TypeScript and TSX have separate parsers. CSS and SCSS add two parsers for compact reads only.

The [grammar registry](../../crates/syntax/src/signatures/languages/registry.rs) and [built-in language-server routes](../../crates/lsp/src/config/catalog.rs) answer different questions. LSP routes cover **33 extensions**. They include `.c++`, which the AST registry does not select by extension, and omit all three Assembly extensions. A route still needs an available server.

| Language | Extensions | Native AST search | Cross-file import linking | Built-in LSP route |
|---|---|---|---|---|
| C | `c` `h` | Yes; `.h` defaults to C (see [C++ headers](#c-headers)) | Quoted relative includes | `clangd` |
| C++ | `cc` `cpp` `cxx` `hh` `hpp` `hxx` `inl` `ipp` `tpp` `cppm` `ixx` | Optional | Quoted relative includes with the grammar | `clangd` |
| CUDA | `cu` `cuh` | Optional | Quoted relative includes with the grammar | `clangd` |
| Assembly | `asm` `assembly` `s` | Yes | Quoted relative `.include` paths | Custom server only |
| Bash | `sh` `bash` | Optional | Literal top-level `source` and `.` paths | Custom server only |
| PHP | `php` | Optional | Literal top-level `include`, `require` and their `_once` forms | Custom server only |
| PowerShell | `ps1` `psm1` | Optional | Literal top-level dot-sourced paths | Custom server only |
| Kotlin | `kt` `kts` | Optional | Explicit imports of top-level package functions, including aliases | Custom server only |
| C# | `cs` | Optional | Referenced types from imported namespaces | `csharp-ls` |
| Go | `go` | Yes | Go packages under a readable `go.mod` | `gopls` |
| Java | `java` | Yes | Imports and same-package classes | `jdtls` |
| Python | `py` `pyi` | Yes | Bounded absolute and relative modules | `basedpyright-langserver`, else `pyright-langserver`, else `pylsp` |
| Rust | `rs` | Yes | Modules; optional Cargo metadata | `rust-analyzer` |
| Scala | `sc` `sbt` `scala` | Optional | Named imports, selectors and wildcard imports | `metals` |
| JavaScript | `js` `jsx` `mjs` `cjs` | Yes | ESM and binding-safe CommonJS | `typescript-language-server` |
| TypeScript | `ts` `tsx` `mts` `cts` | Yes | ESM and binding-safe CommonJS | `tsgo`, else `typescript-language-server` |

Cross-file links from `graphBuild` are available through `graphQuery`. Tree-sitter owns structural matching for every language, JS/TS included; OXC adds JS/TS symbols, in-file references, calls, and graph facts. Uppercase `.S` normalizes to `.s`.

Two [facts providers](../../crates/syntax/src/signatures/languages/admission.rs) can supply declarations and graph facts independently of structural search, syntax trees or rendered outlines.

| Provider | Enabled by | Scope |
|---|---|---|
| [Vue and Svelte](../../crates/syntax/src/signatures/languages/components.rs) | JavaScript, TypeScript or TSX | One top-level inline script in a `.vue` or `.svelte` file. Source positions refer to the host file. Template expressions, external scripts and multiple script scopes are outside this extraction. |
| [SQL](../../crates/syntax/src/signatures/graph_facts/sql.rs) | Optional `--grammar sql` | Table and view declarations in `.sql` files. The extractor records `reads_from` for literal references with one same-file target. Views containing a `WITH` clause skip this inference. A read does not count as a call. |

Bash, PHP, PowerShell and Kotlin extract declarations and direct named calls. A script load records a path without running the script. Computed paths, dynamic invocations, receiver dispatch and Kotlin wildcard imports are outside this analysis. The Bash grammar also handles `.sh` files. It does not infer the shell dialect from the shebang. Extensions select these grammars automatically. With the corresponding grammar installed, use `bash`, `php`, `powershell` or `kotlin` for a single file’s `parser` or as a `parserGlobs` key. For example, `{"path":".","parserGlobs":{"bash":["scripts/*.task"]}}` selects Bash for those files in `graphBuild`. The Bash language ID `shellscript` is separate from the parser token. Check the binary’s grammar capabilities before relying on an optional parser.

Languages outside the graph/search registry (CSS, SCSS, HTML, JSON, TOML, YAML, Ruby, Swift, Lua, Zig, Dart and others) cannot be selected as graph or AST-search parsers. CSS and SCSS do have native grammars for compact file reads; that does not enable graph facts, symbols or structural search. Grammar-dependent operations report unsupported input where an explicit parser or file is required; directory graph discovery skips extensions outside the registry. A successful graph with `filesScanned:0` does not prove those files contain no declarations. Text search, reads, GitHub/history and package lookup do not require a graph/search grammar; minification and custom LSP routes have their own support boundaries.

### C++ headers

`.h` selects C. With C++ enabled, `structureSearch` with `operation:"match"` and `parser:"cpp"` parses selected `.h` files as C++; `syntaxTree` and `symbols` accept that override for a single file. For directory `symbols` or `graphBuild`, pass `parserGlobs:{"cpp":["include/**/*.h"]}`: globs are relative to the scan root, win over the extension, carry into continuations, and report conflicting parser matches as skipped files. The override does not change clangd: for C++ header LSP, provide `compile_commands.json` or a `.clangd` fragment such as `If: { PathMatch: include/.*\.h }` with `CompileFlags: { Add: [-xc++] }` (`PathMatch` is a regular expression, not a glob).

### Grammar features

Every Tree-sitter language is [independently selectable at build time](../PUBLISHING.md#optional-grammars). C++, C#, CUDA, Scala, Bash, PHP, PowerShell and Kotlin require an explicit opt-in for structural search, syntax-aware outlines and graph extraction. TypeScript and TSX share an upstream crate but have separate switches. The native Rust test profile enables all grammars.

Check `grammarCapabilities[].extensions` and the capability for the requested operation. Get the exact `parser` tokens from `octocode-mcp schema structureSearch --select operation=match --json`. The schema lists permitted spellings across builds, including optional parsers. For example, TSX uses `parser:"tsx"` and language ID `typescriptreact`. C# uses `parser:"csharp"` and build flag `--grammar c-sharp`.

Plain text reads and search still work for omitted languages. In a trusted local project, a compatible language server can supply a symbol outline, definitions or references. Check the route with `octocode-mcp lsp-server status src/main.cpp --live` and ask for an outline with `octocode-mcp lspSearch '{"queries":[{"path":"src/main.cpp","operation":"documentSymbols"}]}'`. A server cannot supply Octocode’s structural rules. For fetched code, use text or rebuild with the required grammar. See [server discovery and trust](LSP_SERVER_LIFECYCLE.md).

The inventory reports structural search, syntax trees, signature outlines, declaration facts, graph fact families and region adapters independently. An installed grammar is not evidence that every operation is available. Unknown languages report `languageUnsupported`; a registered provider without the requested operation reports `capabilityUnavailable`. The shared registry can admit a facts provider without a Tree-sitter grammar or rendered outline. This is an internal extension boundary, not support for installing arbitrary adapters at runtime; TOML remains unshipped.

`sourceDecoding` describes source admission separately from grammar support. Raw-file offsets and analyzer offsets are connected by [source correspondence](SOURCE_CORRESPONDENCE.md); region-adapter availability does not imply semantic binding or value-flow analysis.

## Structural matchers

`structureSearch match` uses Octocode's matcher (`crates/syntax/src/structural/octo/`) over the shared grammar registry. It supports single and multi metavariables, repeated captures, comments and trailing commas in candidates, `kind`, `regex`, `has`/`inside` (direct by default, any depth with `stopBy: end`), and `all`/`any`/`not`. Unsupported rule keys are rejected with the supported list.

A pattern must contain one complete node. Several top-level nodes (`a(); b()`) are rejected. C calls and Java method calls receive statement context; C# member patterns receive class context; C++ function patterns handle initializer-list ambiguity. Results identify syntax, not symbol identity.

## Signatures and graph facts

Use `localFetch` with `view:"symbols"` for a registered syntax outline or Markdown headings. Use `structureSearch` with `operation:"symbols"` for declaration spans. A successful outline alone cannot establish complete graph coverage.

All 17 structural parsers in an all-grammar build declare support for declarations, calls, imports and exports. Before tracing inheritance or embedding, check the `heritage` flag under `facts` in the grammar entry. C, Assembly, Bash, PHP, PowerShell and Kotlin omit it. Of those six, only C supports direct argument references. A `passes` edge records a reference in an argument slot. To claim callback execution, verify the invocation.

Assembly assigns a direct branch such as `call helper` or `jal ra, target_fn` to the preceding label. A register call has no static symbol target. The directives `.globl` and `.global` mark exported labels. Assembly-to-Assembly linking can resolve those symbols across files. A C call into Assembly remains outside that link family.

Use `octocode-graph session` for native `graphBuild` and `graphQuery` calls, or the graph MCP tools `build_graph` and `query_graph` for saved graphs. Check language counts in `stats`, call coverage, `argumentCoverage`, diagnostics and unresolved occurrences before making absence claims. See [cross-file resolution](CODE_GRAPH.md#persisted-graphs) and [per-language limits](CODE_GRAPH.md#per-language-limits).

## Minification — file reads

`localFetch` and `ghGetFileContent` accept `view:"auto"` for logic reads: layout goes, every comment stays (`compact` also drops comments that are not docs, safety notes or directives). Both choose once from the redacted selection after block expansion and before pagination. Fewer than five source lines stay exact. Larger selections need a grammar, at least one retained source row, preserved matches and at least 16 bytes of savings against numbered content. The estimate discounts empty lines and CRLF normalization. Byte windows around matches, streamed files and sources over the parse budget stay exact. Use `view:"content"` for quotations. An omitted `view` is `content` for `localFetch` and for a plain `matchString`, and `auto` for a whole file, `ranges` or `block` of `ghGetFileContent`; `output.minifyDefault: true` makes it `compact` on both.

`view:"compact"` also tries short selections. The shared [renderer](../../crates/tools-shared/src/source_view/view/compact.rs) uses the [grammar registry](../../crates/syntax/src/minify/grammars.rs) plus CSS and SCSS. It removes comments and spare whitespace while protecting literals and tool directives. Kept lines retain their own source numbers. Assembly has conflicting comment conventions across assemblers. With Assembly, Bash, PHP, PowerShell, Kotlin, an unknown grammar, extensive syntax errors or an interrupted parse, explicit compact may remove blank lines and trailing whitespace only. Auto keeps the exact selection in these cases.

[Markdown, YAML, TOML and JSON variants](../../crates/syntax/src/minify/apply.rs) stay exact. The reader marks compact text with `minified:true`. A requested outline or explicit compact block may report `viewFallback` with the applied view and reason. An exact auto decision requires no fallback notice. See [view selection](../../crates/tools-shared/src/source_view/view/select.rs) and the [tools reference](../../../../docs/OCTOCODE_TOOLS.md#localfetch). The separate `localSearch.minify` option controls search presentation. GitHub patch and history tools do not take source views.

## Language servers

Run `octocode-mcp lsp-server status --json` to see the effective routes and their availability. A standard npm install includes the optional `tsgo` server for TypeScript on supported hosts. Managed installs cover `rust-analyzer` and `clangd`. A custom `lsp-servers.json` entry can add or replace a route, including for Markdown. See [server selection and trust](LSP_SERVER_LIFECYCLE.md).

Read the [reported result level](../../../../docs/OCTOCODE_TOOLS.md#lspsearch) before relying on a binding. A syntax or text fallback supplies candidates to inspect. For missing semantic coverage, report the affected files and operation.

## Verify a build

After reading the inventory, try a structural query on a snippet. For a trusted workspace, compare declaration spans and the server outline on the same file. Replace `src/file.ts` with an existing path.

```bash
octocode-mcp structureSearch '{"queries":[{"operation":"match","content":"function f():void { ping(); }","parser":"typescript","rule":{"kind":"call_expression"}}]}'
octocode-mcp structureSearch '{"queries":[{"operation":"symbols","path":"src/file.ts"}]}'
octocode-mcp lspSearch '{"queries":[{"operation":"documentSymbols","path":"src/file.ts"}]}'
yarn workspace @octocodeai/octocode-native test:rust
yarn workspace @octocodeai/octocode-native test:node
```

Deterministic tests cover route resolution, uppercase extensions, unsupported file types, missing servers, startup failures, capabilities, readiness, cancellation, and pagination snapshots; they do not prove that an external server is installed or implements every operation.
