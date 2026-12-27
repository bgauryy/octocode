# Supported languages and features

Which languages each native capability covers. Tool fields and behavior are in the [tools reference](../../../../docs/OCTOCODE_TOOLS.md); which evidence to choose is in [Text, AST, graph, and LSP](../../../../docs/OCTOCODE_TOOLS.md#text-ast-graph-and-lsp-choose-the-evidence-you-need). The shipped build prints its grammar inventory:

```bash
npx @octocodeai/octocode-mcp schema --view full --json | node -e "let d='';process.stdin.on('data',c=>d+=c).on('end',()=>console.log(JSON.stringify(JSON.parse(d).grammarCapabilities,null,2)))"
```

## Language matrix

The standard release registers **11 graph/search grammars for 30 extensions in 10 language families**. TypeScript and TSX have separate entries. CSS and SCSS add two parsers for compact file reads. With both optional grammars the registry covers 35 extensions in 12 families. The graph/search registry lives in `crates/syntax/src/signatures/languages/registry.rs`, with membership checked in `signatures/languages/tests/registry.rs`. Structural match, syntax trees, symbols, signatures, graph facts, and LSP grammar adapters derive from it. Built-in language-server routes are a separate table (`crates/lsp/src/config/catalog.rs`) covering **32 extensions**: Assembly has no route.

| Language | Extensions | Native AST search | Cross-file import linking | Built-in LSP route |
|---|---|---|---|---|
| C | `c` `h` | Yes; `.h` defaults to C (see [C++ headers](#c-headers)) | Quoted relative includes | `clangd` |
| C++ | `cc` `cpp` `cxx` `hh` `hpp` `hxx` `inl` `ipp` `tpp` `cppm` `ixx` | Yes | Quoted relative includes | `clangd` |
| CUDA | `cu` `cuh` | Optional | Quoted relative includes with the grammar | `clangd` |
| Assembly | `asm` `assembly` `s` | Yes; symbols are labels and directives | None | Custom server only |
| C# | `cs` | Yes | None | `csharp-ls` |
| Go | `go` | Yes | Go packages under a readable `go.mod` | `gopls` |
| Java | `java` | Yes | Imports and same-package classes | `jdtls` |
| Python | `py` `pyi` | Yes | Bounded absolute and relative modules | `basedpyright-langserver`, else `pyright-langserver`, else `pylsp` |
| Rust | `rs` | Yes | Modules; optional Cargo metadata | `rust-analyzer` |
| Scala | `sc` `sbt` `scala` | Optional | None | `metals` |
| JavaScript | `js` `jsx` `mjs` `cjs` | Yes | ESM and binding-safe CommonJS | `typescript-language-server` |
| TypeScript | `ts` `tsx` `mts` `cts` | Yes | ESM and binding-safe CommonJS | `tsgo`, else `typescript-language-server` |

Cross-file links from `graphBuild` are available through `graphQuery`. A grammar does not install or guarantee a language server. Tree-sitter owns structural matching for every language, JS/TS included; OXC adds JS/TS symbols, in-file references, calls, and graph facts. Uppercase `.S` normalizes to `.s`.

Languages outside the graph/search registry (Kotlin, PHP, CSS, SCSS, HTML, JSON, TOML, YAML, Ruby, Swift, Shell, SQL, Lua, Zig, Vue, Svelte, Dart, and others) cannot be selected as graph or AST-search parsers. CSS and SCSS do have native grammars for compact file reads; that does not enable graph facts, symbols or structural search. Grammar-dependent operations report unsupported input where an explicit parser or file is required; directory graph discovery skips extensions outside the registry. A successful graph with `filesScanned:0` does not prove those files contain no declarations. Text search, reads, GitHub/history and package lookup do not require a graph/search grammar; minification and custom LSP routes have their own support boundaries.

### C++ headers

`.h` selects C. `structureSearch` with `operation:"match"` and `parser:"cpp"` parses selected `.h` files as C++; `syntaxTree` and `symbols` accept that override for a single file. For directory `symbols` or `graphBuild`, pass `parserGlobs:{"cpp":["include/**/*.h"]}`: globs are relative to the scan root, win over the extension, carry into continuations, and report conflicting parser matches as skipped files. The override does not change clangd: for C++ header LSP, provide `compile_commands.json` or a `.clangd` fragment such as `If: { PathMatch: include/.*\.h }` with `CompileFlags: { Add: [-xc++] }` (`PathMatch` is a regular expression, not a glob).

### Grammar features

The standard release includes Assembly, C++ and C#. [Build with CUDA or Scala](../PUBLISHING.md#optional-grammars) to enable structural search, syntax-aware outlines and graph extraction for those languages. Each is a separate compile-time option. Development builds and the Rust test selection include both. Text search and the built-in language-server routes remain available independently. The registry checks in `signatures/languages/tests/registry.rs` derive their expectations from the enabled features.

The inventory reports structural search, syntax trees, signature outlines, declaration facts, graph fact families and region adapters independently. An installed grammar is not evidence that every operation is available. Unknown languages report `languageUnsupported`; a registered provider without the requested operation reports `capabilityUnavailable`. The shared registry can admit a facts provider without a Tree-sitter grammar or rendered outline. This is an internal extension boundary, not support for installing arbitrary adapters at runtime; TOML remains unshipped.

`sourceDecoding` describes source admission separately from grammar support. Raw-file offsets and analyzer offsets are connected by [source correspondence](SOURCE_CORRESPONDENCE.md); region-adapter availability does not imply semantic binding or value-flow analysis.

## Structural matchers

`structureSearch match` uses Octocode's matcher (`crates/syntax/src/structural/octo/`) over the shared grammar registry. It supports single and multi metavariables, repeated captures, comments and trailing commas in candidates, `kind`, `regex`, `has`/`inside` (direct by default, any depth with `stopBy: end`), and `all`/`any`/`not`. Unsupported rule keys are rejected with the supported list.

A pattern must contain one complete node. Several top-level nodes (`a(); b()`) are rejected. C calls and Java method calls receive statement context; C# member patterns receive class context; C++ function patterns handle initializer-list ambiguity. Results identify syntax, not symbol identity.

## Signatures and graph facts

`localFetch view:"symbols"` outlines every registered language with Tree-sitter body queries; Markdown has a heading fallback. Graph facts are syntax-derived and vary by language; an outline does not establish complete declaration or call extraction. Assembly exposes labels as declarations and claims no calls, containment, exports, or cross-file links.

All registered entries can contribute declarations to a graph. With both optional parsers enabled, the 12 entries other than Assembly declare call, import, export and direct argument-reference extraction. Heritage extraction is declared for 11 entries: TypeScript, TSX, JavaScript, Python, Rust, Go (embedding), Java, Scala, C++, CUDA and C#. These flags identify implemented fact families, not complete support for every construct. A `passes` relation observes an argument reference; it does not establish callback invocation or value flow. Inspect `stats.languages`, call coverage, `argumentCoverage`, diagnostics and unresolved occurrences before making absence claims. Native `graphBuild` and `graphQuery` run through the `octocode-graph` CLI, never `octocode-mcp`'s MCP server, whatever its settings or tool preset. The graph package's MCP server exposes saved-graph tools such as `build_graph` and `query_graph`; its builds use the same native grammar registry.

Cross-file import links cover JS/TS ESM and binding-safe CommonJS, Rust modules, bounded Python absolute and relative imports, Go packages, Java imports/same-package classes, and quoted relative C/C++/CUDA includes. Explicit relative `package.json` imports become bounded metadata leaves. CommonJS links need an unshadowed literal `require`, `module.require`, or `createRequire(import.meta.url)` binding; dynamic, shadowed, or reassigned loaders, ambiguous package attributes and stub layouts stay coverage diagnostics. C/C++ system and macro includes are not linked. Assembly, C# and Scala report unsupported import linking. In-file facts and syntax candidates can still exist for C# and Scala; an import fact does not prove a resolved dependency.

## Minification — file reads

`localFetch` and `ghGetFileContent` accept `view:"auto"` for logic reads: layout goes, every comment stays (`compact` also drops comments that are not docs, safety notes or directives). Both choose once from the redacted selection after block expansion and before pagination. Fewer than five source lines stay exact. Larger selections need a grammar, at least one retained source row, preserved matches and at least 16 bytes of savings against numbered content. The estimate discounts empty lines and CRLF normalization. Byte windows around matches, streamed files and sources over the parse budget stay exact. Use `view:"content"` for quotations. An omitted `view` is `content` for `localFetch` and for a plain `matchString`, and `auto` for a whole file, `ranges` or `block` of `ghGetFileContent`; `output.minifyDefault: true` makes it `compact` on both.

`view:"compact"` also tries short selections. The shared [renderer](../../crates/tools-shared/src/source_view/view/compact.rs) uses the [grammar registry](../../crates/syntax/src/minify/grammars.rs) plus CSS and SCSS. It removes comments and spare whitespace while protecting literals and tool directives. Kept lines retain their own source numbers. Assembly has conflicting comment conventions across assemblers. With assembly, an unknown grammar, extensive syntax errors or an interrupted parse, explicit compact may remove blank lines and trailing whitespace only. Auto keeps the exact selection in these cases.

[Markdown, YAML, TOML and JSON variants](../../crates/syntax/src/minify/apply.rs) stay exact. The reader marks compact text with `minified:true`. A requested outline or explicit compact block may report `viewFallback` with the applied view and reason. An exact auto decision requires no fallback notice. See [view selection](../../crates/tools-shared/src/source_view/view/select.rs) and the [tools reference](../../../../docs/OCTOCODE_TOOLS.md#localfetch). The separate `localSearch.minify` option controls search presentation. GitHub patch and history tools do not take source views.

## Language servers

Routing order, trust, provisioning, pooling, and memory caps are in [LSP_SERVER_LIFECYCLE.md](LSP_SERVER_LIFECYCLE.md). Managed installs (`npx @octocodeai/octocode-mcp lsp-server install`) cover `rust-analyzer` and `clangd`; every other built-in route uses an installed executable. A custom `lsp-servers.json` entry adds or replaces a route for any extension. An IDE provider or language server supplies semantic results. If a server is unavailable, a supported file can return labeled syntax candidates. [Result levels](../../../../docs/OCTOCODE_TOOLS.md#lspsearch) Use `localFetch view:"symbols"` for syntax outlines or Markdown headings without a server; Markdown LSP needs a custom server route.

## Verify a build

Read the grammar inventory (above), then exercise the public path. Don't infer grammar support from an LSP route.

```bash
npx @octocodeai/octocode-mcp structureSearch '{"queries":[{"operation":"symbols","path":"src/file.ts"}]}'
npx @octocodeai/octocode-mcp lspSearch '{"queries":[{"operation":"documentSymbols","path":"src/file.ts"}]}'
yarn workspace @octocodeai/octocode-native test:rust
yarn workspace @octocodeai/octocode-native test:node
```

Deterministic tests cover route resolution, uppercase extensions, unsupported file types, missing servers, startup failures, capabilities, readiness, cancellation, and pagination snapshots; they do not prove that an external server is installed or implements every operation.
