# Native tool runtime architecture

`octocode-native` is the sole public tool execution owner and the npm distribution owner for the native binary (CLI and MCP server).

```text
octocode-mcp <tool> (CLI) ────┐
                             ├──▶ Rust ToolRuntime
octocode-mcp (stdio MCP) ─────┘       ├── generated octocode-core contracts
                                      ├── config and security policy
                                      ├── providers, credentials, and retained work
                                      ├── tool orchestration and responses
                                      ├── octocode-lsp language-server client and pool
                                      └── octocode-engine primitives
```

Neither interface loads JavaScript. The CLI commands and the MCP server run in the same binary, `octocode-mcp`, and call the same Rust runtime: bare with stdin not a terminal (as an MCP client starts it) or `octocode-mcp mcp` is the server, bare in a terminal prints help, and any other first argument is a CLI command (`parse_args` in `crates/cli/src/cli/parse.rs`). The Node launcher (`octocode-mcp`) owns process startup only; Rust owns command parsing, output, interactive selection, skills, the browser configuration server and the MCP server. The MCP server (rmcp) owns protocol framing for both eras (2025-11-25 `initialize`, 2026-07-28 `server/discover`) and lists tools from the embedded presentation; execution, validation and response shaping are the runtime's.

GitHub materialization separates acquisition from persistence. `gh_structure/materialize` (`octocode-tool-github`)
owns listing order, provider reads, limits, and continuations; its `snapshot` module owns
the v4 snapshot manifest, retained skip outcomes, SHA-256 verification, and a kernel file lock held through
publication. The lock coordinates batch rows and native processes; its asynchronous wait
uses the request deadline and cancellation budget. The shared `private_file::BeneathDir`
capability creates descendants and atomically replaces files through held directory
descriptors on Unix, refusing ancestor links and replacing a leaf link itself.
Windows retains the checked directory chain, rejects reparse points, and compares
volume/file identities when checking the held directory. Child opens and creates use
`NtCreateFile` relative to the held parent; renames and removals operate on those handles
through `NtSetInformationFile`. Directory sharing restrictions also prevent renames;
confinement does not depend on those restrictions blocking attribute-only changes.
Other non-Unix targets retain the checked-path fallback.

`materialize` acquires bytes through git before REST. `crates/tool-github/src/gh_structure/materialize/blobs.rs` takes blob ids from the REST listing (`TreeEntry.oid`), groups files into waves bounded by the call's read limit, and asks `crates/tool-github/src/gh_git/blobs.rs` (the shared git module: the `SystemGit` runner `ghCloneRepo` also uses, under its limiter and askpass credentials) to `fetch --stdin` them into a per-call bare store under `<home>/tmp/materialize-git/` (no auto gc or maintenance after the fetch) and stream them back with `cat-file --batch --buffer` (every id is written at once, so output flushes by buffer, not per object) into the unchanged writer. Admission, outcomes, manifest and layout stay in `materialize`. Any git unavailability leaves the entries to per-file REST reads. Behavior and request cost: [ghStructure](../../docs/OCTOCODE_TOOLS.md#ghstructure); store lifecycle: [storage](../../docs/STORAGE_AND_LIMITS.md#materialize-git-store).

## Public catalog

The runtime executes every [catalog tool](../../docs/OCTOCODE_TOOLS.md). `execution/availability.rs` resolves exposure by surface and configuration. The CLI and MCP share execution, credentials, path policy and content checks. Discovery applies the [availability rules](../../docs/CONFIGURATION.md#tool-availability-cli-and-mcp) without probing providers. A key enables `clasify`, which also [keeps a search's or listing's rows by meaning](../../docs/OCTOCODE_TOOLS.md#keep-rows-by-meaning). The [data contract](../../docs/TOOL_DATA_CONTRACT.md) defines new requests, input repairs, validation errors and cursor continuations.

`clasify` exposes model discovery, whole-resource evaluation and section assessment. An evaluation row holds keyed `noul`/`choice`/`score` questions over literal `content`, a `source`, or named `resources`. Image requests can also use `box` questions. `source_capture` captures a source completely through the same authorized readers a direct call runs (contract validation, input security, the reader's path policy and redaction, output sanitization), following every content page pinned to the first page's file snapshot or commit; a selection over the state limit (`clasify.semanticPolicy.maxStateChars`) fails its row instead of being judged in part. A URL source is fetched over HTTPS under the address policy and saved as a capture file that a `localFetch` lead reads back. The caller supplies independent questions. `clasify/rows.rs` combines the call’s `mainGoal` and row’s `background` beside the evidence. The caller’s `reasoning` stays local.

For a local text evaluation, `clasify/preview.rs` uses the same screened capture and admission plan as the live request. The summary counts selected lines or units without returning their bodies. Details exposes the screened local capture. A live request captures again. `clasify/scout.rs` groups a file by declaration boundaries and cost. `clasify/combined.rs` combines the judgments independently and defines the yes and unsettled thresholds. A choice whose winning section lacks a high yes probability gets a warning. `clasify/units/reads.rs` groups ranked search hits by file and score band, merges nearby ranges and splits reads at the contract’s array limit. Both paths offer the uncertain evidence separately when yes results exist and as the primary read when none do. These continuations invoke readers directly. No uncertainty triggers another provider call.

`judgment` (`octocode-tool-clasify`) is the one evaluator behind `clasify`: prepared state, provider questions, optional captured image assets and capability options in; validated answers, model and usage out. It owns the provider client, request batching (all questions over one state in one request when the serialized group fits the headroom, else one request per question), response validation (`crates/providers/src/classification/jev.rs`), retries (`octocode_io::retry::Backoff`, `classify_status`, `read_bounded`), the process-wide endpoint gate (`crates/providers/src/classification/gate.rs`, bounded by the runtime's constant classification concurrency, idle gates dropped past 64), and accounting. Identical evaluations within one call share a request. The key covers the screened provider request, context window, grouping mode and required question count. Successful answers share one allocation between that request and the evaluator cache. Each of the two stores bounds entry count and charges the larger of estimated retained bytes and serialized answer size. Clearing the cache invalidates both stores. Reuse reports zero new provider calls. A section continuation retains its own settled cells as work already performed. The same authenticated transport exposes the provider model catalog, accounted separately from inference. Image source capture reuses local access policy, GitHub content by resolved commit, HTTPS address checks, and the existing capture store; it sends bytes internally and returns only provenance and a saved inspection path. A `clasify` row's `predicates` compile, one atomic yes/no question each, through the contract's `classifierTemplate` (`tool-clasify/src/clasify/rows.rs`); a tool `source`'s rows become units (`tool-clasify/src/clasify/units.rs`) and are judged through `tool-clasify/src/selection/judge.rs`. [Keep rows by meaning](../../docs/OCTOCODE_TOOLS.md#keep-rows-by-meaning) owns those semantics.

`clasify operation:"sections"` shares those readers and the evaluator. `source_sections` (`octocode-tool-clasify`) owns source-coordinate geometry used by section planning; it reuses declaration parsing and UTF-8 line indexes. `source_capture/resource` acquires one complete authorized text capture, preserving original bytes for planning before sanitization. The section executor retains only sanitized target/context state, shared questions, immutable source identity and per-question outcomes. It checks the retained-plan budget while adding units. Answers are emitted once their section is settled; pending work stays in coverage counts and emitted page continuations. Invalid provider answers fail their own cells while valid siblings survive, with one usage receipt per actual request.

The runtime owns section sessions separately from saved display pages. Work tokens bind access, source identity, questions, model and policy; a persistent transaction lock and fresh disk reads serialize cross-process progress. Active work is saved before inference so an interrupted request is reported as unassessed instead of automatically repeated. Local work revalidates the original locator, canonical path and snapshot; settled replay performs no inference. Section plans expire after 30 minutes and are bounded by the byte budget of `cache::CacheConfig::derived` (the process memory budget). These are retained-state limits, not a process RSS ceiling. Memory-only CLI calls reject plans requiring continuation before inference; long-lived MCP sessions and persistent CLI storage can resume them. The user-facing contract is in [the classification guide](../../docs/OCTOCODE_CLASIFY.md#clasify-sections-map-questions-across-many-files).

Search and fetch never hand off to `clasify`, and emit no automatic reread lead of evidence they already returned.

## Ownership

Production imports point one way: `id`/`num` → `contracts` → `policy` → `config`/`security` → `execution` → `response` → `cache` → `providers` → the tools → `runtime`. A lower module never imports a higher one: the crate graph keeps each layer below the crates that use it, and `crates/runtime/src/tools/module_boundaries.rs` keeps the layers inside a crate (`BASE_LAYERS` for the modules up to `cache`, `SHARED_LAYERS` inside `octocode-tools-shared`, no tool importing another inside a tool family, `LAYERS` for the facade); a callback the runtime gives a tool is a trait the lower layer defines. The modules up to `cache` are the crate `octocode-runtime-base` (`crates/runtime-base`); `providers` is the crate `octocode-providers` (`crates/providers`) above it, so the network clients, keychains and TLS build beside the lower layers instead of inside them; the tools are `octocode-tools-shared` and one crate per tool family (`crates/tool-*`), so a tool edit recompiles its family and the facade only; `runtime` and the build identity stay in `octocode-native` (`crates/runtime`).

| Module | Owns | Must not own |
|---|---|---|
| `id` / `num` | Tool identity (`ToolId`, error codes) and saturating integer conversions: leaves every layer imports | Anything above them |
| `config` | Native configuration acquisition and diagnostics | Tool behavior |
| `contracts` | Generated schemas, constraints, defaults, validation, and canonical contract fingerprint | Provider or tool execution |
| `execution` | The request kernel: `ExecutionContext`/`ExecutionError`, cooperative cancellation, the runtime's code limits, and per-runtime tool availability | Anything from response, providers, tools or runtime |
| `runtime` | Admission, dispatch and ordered bulk orchestration (execution codes include `responseTooLarge` and `unroutedTool`). `runtime/error.rs` is the one projection of a rejected call: `tool_error_result` builds the `{error, details?, errorCode}` envelope and its one-line text for CLI JSON, the terminal, the warm server and MCP | CLI presentation or MCP SDK types |
| `policy` / `security` | Path, content, command, and secret policy; the one error scrubber (`scrub_error_text`) shared by the CLI and MCP | Interface-specific behavior |
| `providers` / `cache` | Remote DTOs (GitHub, artifact registries, classification and its Jev wire validator), HTTP, retries, credentials, retained continuation state | CLI or MCP framing |
| the tool crates (`tool-*`) | Public operations composed from shared runtime services and engine primitives | Independent config, auth, or response systems |
| `response` | Contract-checked indexed rows, evidence-preserving pagination, typed continuations, sanitized rendering, and the result vocabulary tools write (`result`, `paging`, `page_windows`, `numbered`, `token_line`, `output`, `outcome`, `exit` classification) | Tool execution |
| `lsp_search` (`octocode-tool-lsp`) + `runtime/domain_dispatch` | Runtime composition around the engine language-server pool (pool owned by the runtime engine, dispatched and prewarmed through `domain_dispatch`) | A second lifecycle implementation |
| `octocode-tools-shared` (the list, each module's purpose and its layer live in `crates/runtime/src/tools/module_boundaries/tool_edges.rs` `SHARED_LAYERS`; the helpers in its `lib.rs` are its lowest layer) | Logic two or more tool families use: for example `empty_walk` (why an empty local walk is empty and the minimal flags that lift it), `leads` (follow-up queries one tool offers into another), `declarations`, `clone_scope`, `source_view` (the one view engine over fetched source text: localFetch and ghGetFileContent render through it) | Tool-specific behavior, and a module only one family uses: that module lives in the family's crate as a non-tool (`NON_TOOLS` in the same guard: `judgment`, `selection`, `source_capture`, and `source_sections` in `tool-clasify`, whose `SourceReader` trait is how clasify reads through the runtime's dispatcher without naming it; `gh_shared` and `gh_git` in `tool-github`; `large_source` and `match_list` in `tool-local`; `editor_lock` in `tool-lsp`; `artifact` in `tool-packages`). The crate graph rejects every import from tools-shared into a tool and from one tool family into another; the guard rejects a tool importing another tool of its family, and every shared-to-shared or non-tool edge that does not point to a lower layer (for example `selection` imports `judgment`, never the reverse). |
| `ast_graph/store` (`octocode-tool-graph`) | Persisted code graph behind `graphBuild` and `graphQuery`: immutable snapshots under `<workspace>/.octocode/graph/`, or the `octocode-graph/` directory Octocode owns inside `local.graphHome` (`snapshots::graph_home`), an output root no local tool reads | Tool schemas or MCP registration |
| `crates/cli` | Arguments, human output, and shell exits | Node, duplicated tools, or use-case decisions (`runtime/auth.rs` decides what `auth login`/`status`/`logout` do; the CLI prints) |
| `crates/cli/src/cli/mcp_server/` | The stdio MCP server: tool and instruction listing composed from the embedded presentation and runtime catalog (`listing.rs`), request dispatch into the runtime and era-specific response metadata (`handler.rs`), startup, signals and shutdown (`mcp_server.rs`) | Tool behavior or contract text |
| `crates/cli/src/cli/serve/` | The warm server for read-only CLI and MCP tool calls (`--socket`: Unix socket, runtimes per directory and environment on one language-server pool; `--stdio`: persistent multiplexed NDJSON worker for `octocode-graph`), and its limits ([README](README.md#warm-tool-server)) | Tool behavior |
| `crates/cli/src/cli/mcp_install.rs`, `mcp_manage.rs`, `mcp_clients.rs` | MCP client configuration writers and the client path catalogue | Tool execution |
| `crates/cli/src/cli/lsp_provision/` | Verified language-server downloads: allowlisted hosts, SHA-256 pinned assets, bounded time and size, streamed through an owner-only spool file under a per-target `flock` | Engine LSP discovery |
| `crates/lsp` (`octocode-lsp`) | Language-server client, process pool, JSON-RPC transport, server discovery, workspace root detection, managed binary verification, and anchor resolution | Tool schemas, MCP framing, or `runtime-base` policy |
| `crates/io` | Primitives the crates above the engine share ([`crates/io/src/lib.rs`](crates/io/src/lib.rs) lists them) | Tool, provider, or contract logic |
| `crates/contract-types` | The generated tool wire types, nothing else (a crate of its own so a runtime edit does not re-check them) | Hand-written types, views, or trait impls |
| `crates/contract-base` | The generated wire types the crates below `contract-types` name (`octocode_contract_base::…`), what they reach, and the generated conversion error; `contract-types` re-exports them, so each has one definition | Hand-written types, or types only the runtime names |

The engine owns shared process containment and teardown (`process`), streaming
JSON size measurement (`json_size`), and redaction placeholder matching
(`security`). Runtime rows catch unwinding panics at `runtime/domain_dispatch`;
worker-thread isolation, sanitizer errors, and minifier fallback stay with their
owners. These independent threads and recovery policies cannot be replaced by
an outer row catch. Consumers call each engine operation at its defining module.

Twenty-one crates, and these Cargo edges only (`tests/architecture_guards.rs` `CRATE_EDGES`): `io`, `contract-base` and `security` are leaves; `contract-types` → `contract-base`; `engine` → `io`, `security`; `syntax` → `io`, `engine`, `security`; `lsp` → `io`, `engine`, `syntax`, `security`; `github` → `io`, `contract-base`; `runtime-base` → `io`, `contract-types`, `engine`, `security`; `providers` → `io`, `contract-types`, `engine`, `github`, `runtime-base`; `tools-shared` → `io`, `contract-types`, `engine`, `syntax`, `security`, `runtime-base`; `tool-ast` → `contract-types`, `engine`, `syntax`, `runtime-base`, `tools-shared`; `tool-clasify` → `io`, `contract-types`, `engine`, `github`, `runtime-base`, `providers`, `tools-shared`; `tool-graph` → `io`, `contract-types`, `engine`, `syntax`, `security`, `lsp`, `runtime-base`, `tools-shared`; `tool-local` → `io`, `contract-types`, `engine`, `syntax`, `security`, `runtime-base`, `tools-shared`; `tool-lsp` → `io`, `contract-types`, `engine`, `syntax`, `security`, `lsp`, `runtime-base`, `tools-shared`; `tool-packages` → `io`, `contract-types`, `engine`, `github`, `runtime-base`, `providers`; `test-support` → `engine`, `syntax`; `tool-github` → `io`, `contract-types`, `engine`, `syntax`, `security`, `github`, `runtime-base`, `providers`, `tools-shared`; `runtime` → `io`, `contract-types`, `engine`, `syntax`, `lsp`, `github`, `runtime-base`, `providers`, `tools-shared`, `tool-ast`, `tool-clasify`, `tool-github`, `tool-graph`, `tool-local`, `tool-lsp`, `tool-packages`; `cli` → `io`, `contract-types`, `engine`, `security`, `lsp`, `github`, `runtime-base`, `providers`, `runtime`.
`crates/runtime` (`octocode-native`) is the facade: admission, dispatch, the build identity and the
tests that cross a tool seam. Dispatch hands the build identity to the tools that bind cursors to it
(`localSearch`, `structureSearch` code shape) as a parameter, so no tool crate names the facade, and the tools' tests
pass a fixed one (`octocode_runtime_base::test_support::BUILD_IDENTITY`). The tools live below it: `crates/tools-shared` (`octocode-tools-shared`)
holds the modules two or more tools use, layered by `SHARED_LAYERS`, and each tool family is a crate
(`crates/tool-*`) whose tools import no other tool. Every one of them is a pure `rlib`.
`crates/runtime-base` holds the layers below the tools (identifiers, contracts, content, policy,
configuration, security, execution, response, cache) and the fixtures the tools' tests
share (`test_support`, behind its `test-support` feature, which only dev builds enable);
`crates/providers` holds the providers above it (GitHub authentication and keychains, the
classification provider, the shared HTTP clients, saved provider answers);
`crates/test-support` holds the fixtures no release graph links (the wiremock mounts, the
conformance grammar, temporary directories, thread CPU time), a dev-dependency only.
`crates/io` owns shared I/O, request cancellation (`cancellation::Cancellation`,
the one signal every check reads lock-free), request budgets, retries, HTTP
clients, locks and bounded storage for in-progress continuations. `crates/github` owns the GitHub
protocol and transport. `Partition` binds an origin to the exact credential for
rate admission, authorization and rejection state. Runtime owns configuration,
credential selection and generated tool contracts; `crates/cli` owns the native
CLI and MCP server. All twenty-one crates inherit one workspace version and remain
unpublished Cargo packages.

Fresh tool calls validate source identity and policy before reusing derived work.
Content-digest memos can reuse outlines, parsed declarations and name mentions;
scan memos revalidate watched files, directories and ignore rules. Fresh judgments
still call their provider. A request carries the commit it actually resolved through
both success and recovery paths; returned files and capture paths remain inspectable outputs.

Provider-answer reuse additionally follows the origin's freshness rules.
`providers::saved_answers` (`KeptAnswers`, striped across 32 per-digest reference
locks so concurrent blob/page writes do not serialize across unrelated digests) keeps
GitHub and registry responses by origin and exact
credential, and `SavedAnswer::reuse` applies the origin's rule: a SHA-named read
needs no question, `max-age` holds until it lapses, a validator asks (GitHub's 304
costs no rate limit), and an answer that offers neither takes a chosen, disclosed
window (`SEARCH_REUSE_WINDOW`, `SavedAnswer::search_reuse`): GitHub search
(repository, issue and commit searches state `no-cache`) and the GraphQL reads that
are part of a search's answer (`execute_search_graphql`: a capped repository
search's split counts, which count up to the end of the window a call falls in so a
repeat asks the same counts, and the facts of the pull requests a page lists),
registry and deps.dev
answers that state no lifetime, and download counts whatever freshness they state
(`RegistryClient::counts`). A registry 404 or 410 is kept only when it states a
lifetime; a read through a typed view (`artifact/view.rs`) is kept as that view,
under a key no whole-document read shares. Every search sends its
ANDed terms in one order (`canonical_terms`), so every term order of it shares
one request; a code search also asks GitHub's largest page whatever its
`limit`, while other searches ask for the page their caller needs. A missing tag is kept as long as the registry answer that named the
release stands (`GitHubTransport::keep_absent`). Before batch rows run, `runtime::github::BatchWarm`
resolves shared repository refs once (`ghGetFileContent`, `ghStructure`), warms
commit file reads across concurrent GraphQL chunks with tree-entry vouching
(`GitHubProvider::warm_files_at_commits`, also used by `ghSearchCode`'s `LinePlan`):
a lone file too, whose folder's tree and blob come back in one request instead of
two REST reads, and a regular file whose bytes it cannot vouch for (binary, cut
past GitHub's 512 KB text) keeps the tree's proof alone, so its read asks REST for
the bytes and no tree,
and batches aliased pull-request first pages (`ghGetHistoryItem`). Reuse without asking is disclosed on the row by the
time it was observed. Answers the output gate would rewrite stay in process memory,
so no credential a provider returned reaches a file. On disk, a save or forget leaves
the request path: it waits in the store's pending changes, which every read in the
process sees first, while one writer on the blocking pool applies them in order
(the gate, the body's one hash and the store writes run there). An answer's new
body, the list naming it and its sealed record are one store batch
(`cache::Batch`): staged to temp files, then one hold of the store's lock and one
capacity reservation admit them, renamed in that order so no record names a
missing body; a batch that does not fit the budget keeps none of them. The writer is
tracked with the rate-limit writes (`GitHubBudget::detach_write`), so
`ToolRuntime::close` flushes it before the CLI or MCP server exits;
`KeptAnswers::settle` waits for it where a caller names a kept body's file.

Continuation storage has one authoritative location. Persistent stores read disk
on every access and hold no duplicate in-process copy; memory-only stores retain
state only within their runtime. `cache::Directory` inventories persisted work.
The shared bounded memory store (`octocode_io::memo::Memo`) partitions entries across
32 hash shards with borrowed-key lookup and expired-entry sweeps before LRU eviction
under the single process memory budget. Issued continuations select their captured evidence; fresh requests
reuse derived state only while its source and policy proof remains current.

Disk admission holds a per-store OS lock and reserves entry bytes before atomic
publication. Headers and bodies are written separately without another body-sized
buffer. Interrupted writes can overcount; reconciliation scans restore accounting.
The bound covers entry headers and bodies, excluding filesystem allocation,
bookkeeping and one atomic-write staging copy. Writes are not fsynced, so recovery
after an OS crash or power loss is not guaranteed. Failed retention is explicit:
`put_confirmed` returns false, and callers must not issue an unreachable continuation.

Graph builds publish requested snapshots in either storage mode. Persistent builds
retain extraction checkpoints only for interrupted work; successful publication
retires the matching job generation. Published snapshots are authoritative outputs.
Graph topology uses dense node/string IDs and bidirectional compressed adjacency
arrays; queries decode only their required tables and selected evidence blocks.
Clone outputs are linked git worktrees of one shared partial store per repository
(`<home>/clone-store/`, system Git 2.36 or newer). Each is staged as a worktree and
published by an atomic `git worktree move` under `<home>/clones/`; only clean
destinations are replaced, and neither outputs nor stores have a TTL or eviction.
A store that held a credential-named blob is superseded by a new generation.

Live language servers, synchronized documents, request IDs, HTTP connections,
rate-limit admission, compiled grammar/regex programs and installed toolchains are
operational state. Saved pages, ongoing scans and section assessments are the
specific evidence and progress addressed by issued continuations.

`ToolRuntime::clear_caches` drains and closes its runtime, clears retained process
work, and removes inventoried home state and workspace extraction checkpoints.
An extraction job whose lock a running build holds stays whole and is reported in
`inUse`; a build that exited, or crashed, holds no lock. The job lock ends before
its snapshot is published, so settling accepts a job that is gone.
The CLI first requests acknowledged shutdown of warm servers. Separate MCP
processes must stop and restart. Published graphs, clone outputs, credentials,
installations and rate-limit coordination remain intact. Maintenance due at persistent-runtime startup ages inspectable captures and
materializations according to their retention policy.

Public continuations use one issued-handle registry (`runtime/engine/cursors`). Each
opaque handle selects a target tool, the complete normalized request, and either
typed tool progress or an immutable response page. Handles bind the surface,
credentials, policy, workspace and contract; public inputs cannot edit that state.
The registry and its selected provider answers share the idle lifetime declared in
`cache::CONTINUATION_IDLE`, subject to their byte budgets.
A per-request trace records GitHub credential partitions used by direct tools and
indirect captures. Local auth inspection must match before saved work is retained
and replayed; it never refreshes credentials. Responses with no saved work need no
cursor authorization.

Saved output pages retain complete settled evidence in a separate store, bounded
by the byte budget of `cache::CacheConfig::derived`. Reading these pages performs
no source acquisition or inference. Tool continuations resume their declared work:
local sources remain snapshot-bound, and GitHub source reads remain pinned to the
captured commit. Missing or expired handles fail explicitly. Memory storage lasts
within one runtime; persistent storage permits replay across CLI processes. A
one-shot memory CLI call returns the complete result when it cannot retain reachable
pages. Failed response retention returns intact evidence with an oversized disclosure.

Outputs use `results: [{index, data, status?, rowPart?}]`. Producers construct typed
`continue` calls under `next` and typed `related` calls under `related`; `hints` are
prose. `response::continuations` walks only contract-declared call positions, and
runtime publication replaces each continuation's saved input with `{cursor}`.
Members carry their own evidence fields; there is no implicit shared-field inheritance.

The engine's `scan_budget` holds the time and walk budget of an unbounded scan (no caller `maxFiles`): it stops at a chunk boundary past the budget and returns the walk-order index to resume from, and `octocode_lsp::module_path` anchors bundled language-server lookup at `current_exe()`, the one native binary.

`crates/engine` holds the grammar-free primitives (text, walks and text search, graph-fact DTOs, processes); `crates/syntax` (`octocode-syntax`) holds the parse engines over the Tree-sitter grammars and oxc (`signatures`, `minify`, `structural`, `fact_scan`) and is consumed with its default grammar set. PCRE2 is unconditional, structural matching is implemented by `structural/octo` over the shared Tree-sitter registry, and the default build includes every grammar. Both expose reusable algorithms, not public policy, and have no host-interface surface. Engine errors carry a `reason` and an `ErrorKind`; a graph scan's typed refusal is `octocode_engine::error::GraphScanError`, so `runtime-base` maps it without depending on the grammars.

The engine's top-level modules are layered too (`ENGINE_LAYERS` in the same `crates/runtime/src/tools/module_boundaries.rs` guard): shared vocabulary (`symbol_kind`, `stamp`, `json_size`, …), `digest` and `text` below the DTOs (`types`), and the DTOs below `search`. `SYNTAX_LAYERS` layers `octocode-syntax` the same way: grammar selection (`grammar`) below `signatures`, `signatures` below `minify`, and those below `structural` and `fact_scan`. No two modules of either crate import each other.

`crates/lsp` (`octocode-lsp`) owns the language-server client, process pool (`pool.rs`, `client.rs`), discovery and SCIP runner above `engine` and `syntax`, so the CLI warm server and the MCP server share one pool while `engine` and `tools-shared` stay free of language-server process IO.

Source reads own one decoded buffer. Whole-judged local search reads each regular
file once into a reusable per-thread `Region` (`memory::Region::with_thread_read`,
off the Rust heap), reuses pre-read `SourceStamp` and repository boundary metadata
from the directory walk, skips unchanged non-matching files through a `SourceStamp`-verified
case-folded ASCII trigram index (`search::trigram_index`), and pre-gates multi-term
patterns (`>= 4` terms) through a single `RegexSet` DFA before per-term matching.
Sanitization borrows unchanged text on a zero-allocation clean UTF-8 fast path and owns
only replacements (`STAMPED_PASSES` memoizes redaction outcomes for unchanged stamped
files across repeated queries); selected views (`source_view::retained`) share decoded
source and flat LF offsets across `compact`, `ranges`, `matchString` and `content` calls
instead of re-decoding or allocating one string per source line. Structural `structureSearch` `match`
compiles node kinds to `u16` bitsets (`CandidatePlan`), caches parsed Tree-sitter trees
by SHA-256 (`HOT_TREES`), and accelerates simple pattern rules (`{ "pattern": "..." }`)
with SIMD `memmem` literal pre-filtering and bottom-up `descendant_for_byte_range`
matching; `ghSearchCode` blob line scanning likewise uses a byte-level literal automaton
and lazy per-line lowercasing so non-matching lines never allocate strings. Classification
request sizing (`ClassificationProvider::request_sizes`) and single-question group splits
(`ClassificationProvider::build_singles`) sanitize evidence once and measure compact JSON
wire lengths without intermediate buffers (`json_size::bytes`); a split builds each
request as the sender takes it (`Singles`), so only the requests in flight hold a copy of
the state, while `clasify` `sections`
captures resources, builds AST-grouped section units and prices pending sections in parallel
while admitting capture and retained-plan byte budgets in deterministic input order. A request passes its parsed declaration
document explicitly to consumers. Source edits invalidate continuation snapshots.
A fresh request may reuse in-memory outlines, parsed declarations and name
mentions keyed by the digest of the text they came from (or the listing that
proves it unchanged), and a structureSearch page's folder counts under one proof
of the counted folders, the directories between them and the listed root, and the
ignore inputs they read (`structure_search/folder_counts.rs`), within the process
memory budget and idle retention; continuation stores stay keyed by their snapshot.

## GitHub authentication

`providers/github/auth` owns one lazy credential-selection flow shared by tool
requests and CLI auth inspection. Config owns environment-token precedence and
protected keys through `packages/octocode-config/config-contract.json`; Node interfaces pass their
environment through without discovering or injecting credentials.

The resolver checks an explicit override, then the configured host's environment
token, encrypted home credentials, existing OS credentials, and finally host-scoped
`gh auth token`. Stored
credentials retain their username and expiry metadata. Request mode refreshes
expired stored credentials under the existing cross-process lock and rereads
storage after acquiring it; inspection mode never refreshes. A deleted credential
is not reused. A usable `gh` fallback keeps its own source identity and never
enters the stored-token refresh path. CLI source labels remain `env`, `platform`,
`gh-cli`, and `none`; home credentials add `octocode-storage`.

Discovery uses the runtime's explicit environment and adds common Homebrew paths
after the supplied PATH. Environment tokens are removed from the `gh` subprocess
because the resolver has already applied their host scope. Its output is bounded,
and timeout/cancellation paths kill and reap the child. Discovery and refresh
share the request deadline; cancellation and timeout do not start another fallback.
OS keychain calls run on blocking workers and are awaited before checking the
budget again: an OS keychain prompt cannot be forcibly cancelled by the resolver.
Every request reloads credentials from its configured source; account switches,
logout and token rotation take effect on the next request. The selected credential
is pinned before transport work begins. Local
tools and catalog inspection perform no credential discovery.

`CredentialStore` takes the resolved Octocode home from config. New logins use AES-256-GCM home files. Existing OS-store credentials remain a fallback. Refresh persists to its original source.
Home updates lock the document and atomically replace it, preserving other hosts.
A refresh cannot overwrite a newer home login or recreate a deleted credential.
Forced login replaces credentials only after successful authorization and saving.
Logout removes the host from both stores and leaves environment and gh auth alone.

The CLI and MCP use the same native credential resolver. It tracks source, host, refresh metadata and request deadlines. Config owns home and dotenv policy.

## Language capability ownership

`crates/syntax/src/signatures/languages.rs` is the sole native grammar inventory. Structural search/rewrite, signatures, graph facts, syntax inspection, directory language filters, and LSP grammar adapters derive from that registry; built-in language-server routing comes from a separate server table (`crates/lsp/src/config/catalog.rs`). Counts, grammar features, and per-language coverage: [SUPPORTED_LANGUAGES_AND_FEATURES.md](docs/engine/SUPPORTED_LANGUAGES_AND_FEATURES.md). A structureSearch match rule is a JSON object, decoded once into the engine's typed rule; YAML files are read as source text only.

`RegistryView` separates structural search, syntax inspection, rendered outlines and fact capabilities. It can admit a versioned facts provider without requiring a Tree-sitter grammar; operation admission and the capability catalog use the same immutable view. Core's fingerprinted `AnalysisCapabilities` schema owns the served shape, including grammar-independent source decoding. Graph manifests include registry identity.

`signatures::extract_graph_facts` returns a typed `GraphFactsDocument` directly to
LSP fallbacks. Importer checks share that document between name matching and
module reachability; each consumer keeps its own parse-quality policy. AST symbol
requests retain declaration-only extraction, while graph scans retain reference
counts from the same extraction. A Rust outline skips function-body statements
whose bytes hold no item keyword, attribute (`#`) or label (`'`), so they
declare nothing; recovered parses, everything after `#[cfg(test)]`, and item
contents (fields, variants, impl, trait, mod and extern items) are still read
in full.

`engine::text::analysis` binds immutable parser templates to each admitted raw source and composes observed spans through representation maps. The base's `response::source_evidence` projects complete origins and descriptor closures through generated wire types; graph storage persists captured correspondence instead of reconstructing it from current files. [Source correspondence](docs/engine/SOURCE_CORRESPONDENCE.md) owns public coordinate meanings, paging and resource limits.

`octocode_lsp::managed` owns the pinned server manifest and the verified install layout `<home>/lsp/<server>/<tag>/<bin>` with a `.ok` marker; the CLI only downloads and installs. Route resolution order is in [LSP_SERVER_LIFECYCLE.md](docs/engine/LSP_SERVER_LIFECYCLE.md#resolution). LSP discovery reads no `OCTOCODE_*` process environment; the runtime passes resolved options.

Generic text search, reads, minification, file recognition, GitHub/history operations, artifact registries, and trusted custom LSP configuration do not consult the grammar allowlist. Syntax graph relations remain candidate evidence; callers use explicit LSP operations for semantic proof.

## Local walk policy

Every local tool walks under one policy owned by `engine::search::walk` and one glob dialect owned by `engine::search::glob`:

- Ignore rules are standard gitignore semantics as the `ignore` crate implements them: `.gitignore` (inside a git repository only), `.ignore`, the global gitignore, `.git/info/exclude`, and the ignore files above the walked root. `IgnorePolicy { include_ignored, include_hidden }` comes from the request's `includeIgnored`/`includeHidden` (localSearch: `--no-ignore`, `--hidden`); `includeIgnored:true` lifts every source at once. `IgnoreRules` decides one path the same way and names the deciding rule (`why`), for empty-result hints. localSearch and structureSearch build `walk_builder` with `IgnorePolicy::ALL` and decide each entry through `EntryRule` (`crates/engine/src/search/walk/entry_rule.rs`), which records what it skips; only `walk_builder_under` callers apply the rules inside the walker. The hidden-name rule is `walk::is_hidden_name`.
- Globs (`include`, `exclude`, `names`, `languageGlobs`) are gitignore globs: `*` never crosses `/`, a glob without `/` matches a name at any depth, one with `/` the path below the root. An invalid glob is always an `invalidGlob` error.
- A walk is cancelled by one `stop` function (`ErrorKind::Cancelled`); directory names are pruned by one `Prune` set.
- `engine::text::read_source` is the one bounded read (non-blocking open, size from the opened handle, capped read) and `engine::text::sniff` the one binary definition (a NUL, or dense C0 controls, in the first 8 KiB).

`fs_query` (structureSearch, graph scans) keeps its own name-ordered recursion: its policy callback prunes subtrees and probes refuse oversized directories before listing them, which the `ignore` walker's `'static` entry filter cannot express. It applies the same `IgnoreRules`, `Prune`, and globs.

## Safety and lifecycle invariants

- Native runtime absence fails closed at every Node interface.
- Requests are admitted before asynchronous work starts and own cleanup through completion.
- Cancellation, worker handles, HTTP clients, retained work, and LSP clients are runtime-owned resources.
- Credentials are pinned per request and never copied into public responses.
- Every completed row is checked against its generated tool output contract.
- Pagination and continuations retain the query identity needed to resume safely.
- `localFetch` and `ghGetFileContent` share extraction: literal and regex matches use original byte coordinates and include every source line touched by a multiline match. Case-insensitive Unicode normalization never supplies offsets for slicing original content. `regexEngine:"rust"` is the Rust regex engine `localSearch` runs by default (no `-P`), so one pattern has one verdict and reason in both tools at any file size; backreferences and lookaround need `regexEngine:"pcre2"` (localSearch: `-P`).
- Structural rewrite uses embedded engine primitives while the tool layer retains locks, hashes, path policy, selection, postconditions, transactions, and recovery.
- Public rewrite paths (rows, patch headers, `expectedHashes` keys) are workspace-relative like every local tool's rows; guarded apply resolves relative keys against the workspace root and also accepts absolute keys. Match ids stay keyed on the scanned-directory path, and the snapshot carries a contract version, so a preview from an older path form fails closed with `staleSnapshot` and a typed `related` restart call.
- A poisoned lock is recovered with `PoisonError::into_inner`, never skipped: a skip silently drops work, and on coordination state it strands waiters. `crates/runtime/tests/lock_poison_policy.rs` enforces this across the crates, with a reason for each allowed exception.
- No external search, AST, rewrite, or provider executable is used. Intentional subprocesses are limited to system Git cloning, configured language servers, and supported credential discovery.

## Contract generation

`@octocodeai/octocode-core` authors the tool contracts (Zod). `@octocodeai/config` is the only generator: `node skills-dev/octocode-dev/scripts/dev.mjs contracts:regen` (repo root) refreshes core and writes `packages/octocode-config/contract/` — the enforcement contract JSON, parity fixtures, CLI presentation, and generated Rust wire types. Native keeps no copy. `crates/runtime-base/build.rs` embeds those files in place (`contracts::generated`), reruns when they change, and checks the Rust types and CLI presentation against the contract's fingerprint. Tests compare the embedded JSON directly with the generated source. Package-version bookkeeping is not a build input.

Core's `toolContract/constraints.ts` and `constraints/` declare shared constraints once for Zod validation and the enforcement schema. Object sizes and array membership use JSON Schema keywords; conditional relationships, ordered bounds, totals, logical tree depth and URL component policies use generic annotations. Native interprets the supplied field names, bounds, diagnostics and paths. Core's guarded exporter rejects unrepresented custom checks instead of silently dropping refinements. Native audits every embedded schema once, including inactive branches, and propagates invalid-contract errors through predicate probes. AST request shape, scope and recursive rule constraints belong to core; the engine still decodes and compiles rules against its language grammars. Generated parity fixtures check admission, defaults and selected diagnostics against core.

Tool wire types come from the same run: the `octocode-contract-types` crate (`crates/contract-types`) `include!`s `packages/octocode-config/contract/tool_types.rs` (typify, from the bundled JSON Schema that also produces the TypeScript types), trimmed to the generated types native source names and what they reach, with each shape emitted once (a name native uses stays its type's name), so native compiles only those. Every type derives `Serialize`; `Deserialize` only where something decodes it: what a tool's query or input reaches, a type native names (a saved page, a row checked against its type), and a type no tool schema reaches. The types a crate below `contract-types` names through `octocode_contract_base::` (GitHub's error codes and client waits) are emitted to `packages/octocode-config/contract/tool_types_base.rs` for `crates/contract-base`, which `contract-types` re-exports. Naming a generated type the file lacks fails to compile until `node skills-dev/octocode-dev/scripts/dev.mjs contracts:regen`; `check:tool-contract` fails when the names native uses changed. Ordinary tools parse their validated rows directly into generated `<Tool>Query` types and build continuations from them. Tool modules add accessors for engine integer types as plain functions taking the query (Rust allows no `impl` block on another crate's type), but never a second serde wire type. `crates/runtime-base/src/contracts/field-effect-coverage.json` is a review index of native field owners, not execution proof: a field declares its effect classes, and a path with no entry inherits its nearest declared ancestor's. `tests/field_effect_coverage.rs` walks the generated contract and fails on a published query path that resolves to no effect or a key that names no schema path. Behavioral tests exercise matcher, filter, context, pagination, and security effects.

Contract annotations native alone reads stay out of every agent-facing schema. One is `x-listing` (core `listing()`): what a listing query field does to the walk (`name`, `metadata`, `prune`, `scope`). `build.rs` renders it as `contracts::listing_roles`, and structureSearch derives its filter lists, its filtered-listing test and the walk identity a cursor continues from that table. A role native does not know fails the build. Roles come only from the listing forms (`tree`, `files`): a code-shape form's field of the same name (`symbols` `maxDepth`, an outline depth) takes none. A field with a role that the walk does not apply fails `structure_search::tests::roles`.

structureSearch is one tool over two engines. `tools-shared` `structure_rows` splits its generated query type, once, into `ListingRow` (`tree`, `files`: `tool-local` `structure_search`) and `CodeShape` (`match`, `syntaxTree`, `symbols`: `tool-ast` `ast_search`); dispatch matches on that `Engine`, so neither engine reads the other's forms.

Core also derives `pageContextFields` from output field requirements and roles. The shared response pager retains required fields and optional provenance or disclosure fields on each fragment, while distributing evidence collections exactly once. Required empty collections remain present; optional emptied collections disappear. This table stays in the enforcement contract, so CLI and MCP use the same paging behavior without exposing another agent-facing setting or maintaining a native schema walker.

`config` reports the config and dotenv paths, key names, and config warnings. `config set` and `config unset` use `config/edit.rs` for locked atomic edits, sharing the dotenv parser and generated protected-key policy. They preserve unrelated lines and never return values.

Configuration policy is independently owned by `@octocodeai/config`: a Zod declaration in `packages/octocode-config/scripts/config-contract/declaration/`, which the config generator validates and emits as `config-contract.json` (plus its JSON Schema). A config test fails if the emitted files drift from the declaration. Native `crates/runtime-base/build.rs` does not re-run meta-schema validation; it renders Rust config structs, defaults, environment policy, and generic resolver/validator metadata into `OUT_DIR` and fails closed on any missing or mistyped field it reads. Generated files are not hand edited.

## Bundled skills

`crates/cli/src/cli/skill/` owns the `SKILL.md` name line, the platform registry, installation,
freshness checks, repair and removal. The Node launcher delegates these commands
to the native executable. Runtime config owns home and credential resolution.

`crates/cli/build.rs` runs `scripts/embed-skills.mjs`, which uses the Node package's
`stage-skills.mjs` filter to stage canonical `skills/` files into Cargo's output
directory. Rust embeds those bytes and executable permissions. Cargo watches the
source tree and staging scripts, so a changed workflow is included on rebuild.
The script also decodes each skill's `description`, which must be one frontmatter line
holding a JSON string, and embeds it as a `&'static str`; `skills:check` enforces that
form for the public skills. At runtime Octocode reads no YAML: `skill install --add`
takes `name` from its single `name:` line (bare or double-quoted), and any other form
asks for a name override.
Node is a build prerequisite; no Node process or extraction cache is needed to
list, inspect, install, check or remove skills from a shipped binary.

Installation copies into `$OCTOCODE_HOME/skills/<name>` and links selected global
or project host directories to that durable copy. Windows link mode uses directory
junctions. Replacement stages beside the target, retains a backup until publication
succeeds, and restores it on failure. `--upgrade` updates copy destinations only
when they still match the previous canonical tree; edited copies require `--force`.
Dry runs validate and report conflicts without writing. Freshness checks compare
paths, sizes and bytes, reuse comparisons within a check, and leave external
development links alone. The CLI tests run with an empty executable search path;
the migration fixtures preserve installer reports and filesystem behavior.

## Build modes

`scripts/build-native.cjs` builds the `octocode-cli` crate (its `octocode-mcp` binary) in one Cargo
invocation with the committed lockfile.

- The binary contains the full CLI, the MCP server and the runtime. The crate declares no default Cargo features.
- Every build stages the host binary into its platform package so the local launcher executes the rebuilt runtime. Staging atomically replaces the inode — never an in-place overwrite, which can crash a running MCP server or leave a stale macOS code-signature cache.
- Each platform package contains the optimized native binary only; there is no addon. The workspace root is private: the `octocode-mcp` launcher depends on the platform packages directly, and `bin/platform.cjs` (`PLATFORMS`) is the one platform list that `scripts/platform-packages.cjs` derives their manifests and pins from.
- Host-platform staging and platform verification run the binary in a subprocess before release acceptance.
- Release acceptance exercises the direct native CLI, the built Node launcher, and real stdio MCP calls (the binary directly and through the `octocode-mcp` package).

Rust crate extraction does not create new npm packages. Build commands use the
committed lockfile; release preparation synchronizes versions before compilation,
and prepublish checks versions without rewriting manifests or resolving dependencies.

Build notes:
- `crates/runtime-base/build.rs` (contract embedding and config generation) resolves `packages/octocode-config` from the manifest directory, so the crate builds only inside this monorepo. That is fine while `publish = false`. `crates/runtime/build.rs` computes the build identity over every path dependency, `crates/runtime-base` included; base takes the identity as a parameter (`ResponsePageOptions::build_identity`), so a tool edit never recompiles it.
- The optional dependencies in `crates/runtime/Cargo.toml` exist to unify feature sets for development builds.
