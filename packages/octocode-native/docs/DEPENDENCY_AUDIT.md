# Native Rust dependency audit

Every direct dependency of the native crates and the job it owns. A passing unused-dependency scan does not prove that a dependency is needed, so each row names its job. Add a row when you add a dependency, and remove the row with it.

## Engine (`crates/engine`)

The grammar-free primitives: no Tree-sitter grammar or oxc parser links here (they are `crates/syntax`).

| Dependency | Owned job |
|---|---|
| `aho-corasick` | Literal prescans for search classification |
| `grep-matcher`, `grep-regex`, `grep-pcre2`, `grep-searcher` | In-process text search: the Rust-regex lane, the opt-in PCRE2 lane (`localSearch` `-P`; `regexEngine:"pcre2"` on the read tools), and per-file searching |
| `ignore`, `globset` | Gitignore-aware traversal (the local walk policy) and walk globs (`search/glob.rs`) |
| `memchr`, `simdutf8` | Byte, newline, and SIMD UTF-8 validation across text search, source admission, and trigram indexing |
| `crc32fast`, `zerocopy` | The trigram index's on-disk frame (`search/trigram_index/codec.rs`) |
| `foldhash` | Non-cryptographic internal hashing across text search, line spans, and trigram sets |
| `imagesize` | The PNG/JPEG sniff of a judgeable image (`text/image.rs`) |
| `rayon` | Bounded parallel file scans |
| `regex` | General matching and pre-validation of Rust-regex patterns |
| `regex-syntax` | Parsing regular-expression ASTs for search query planning |
| `serde`, `serde_json` | Typed DTOs and graph JSON |
| `sha2`, `hex` | Content digests |
| `tokio` | Processes, timeouts, and synchronization |
| `libc` (Unix), `windows-sys` (Windows) | Process groups, memory limits, and module paths |
| `criterion`, `proptest`, `tempfile` (development) | Benchmarks, property tests, and filesystem fixtures |
| `octocode-io` | The memory budget and memo shared with every other in-process store (`memory`) |
| `octocode-security` | The content-size cap and long-line windows that search reads share with redaction |
| `octocode-test-support` (development) | `TmpDir` and thread CPU time in the unit tests |

## Syntax (`crates/syntax`)

The parse engines: `signatures`, `minify`, `structural`, `fact_scan`. It stays at the global `codegen-units = 1` (the minify and structural benchmarks regress beyond the gate with more units).

| Dependency | Owned job |
|---|---|
| `tree-sitter` and the grammars `-asm`, `-c`, `-c-sharp`, `-cpp`, `-cuda`, `-go`, `-java`, `-javascript`, `-python`, `-rust`, `-scala`, `-typescript` | The parser API and the 12 graph/search grammar families in the default build. Assembly, C++, C#, CUDA, and Scala are optional dependencies that the default `portable-default` feature enables (CUDA's size: [Footprint](#footprint-interpretation)) |
| `tree-sitter-css`, `tree-sitter-scss` | Compact file reads only (`minify/grammars.rs`); these parsers do not register graph facts, symbols or AST-search capabilities |
| `oxc_allocator`, `oxc_ast`, `oxc_ast_visit`, `oxc_parser`, `oxc_semantic`, `oxc_span` | JavaScript/TypeScript parsing, symbols, references, calls, and graph facts; complements Tree-sitter |
| `aho-corasick`, `memchr`, `simdutf8` | Literal, byte, and SIMD UTF-8 scans in AST/signature extraction and structural anchors |
| `foldhash` | Non-cryptographic internal hashing across structural matching and AST extraction |
| `ignore` | The walks of structural search and fact scans |
| `rayon` | Bounded parallel parses |
| `regex` | Structural rule patterns |
| `serde`, `serde_json` | Structural rule objects and graph-fact JSON |
| `sha2` | Fact and parse digests |
| `criterion`, `tempfile` (development) | Benchmarks (`structural`, `minify`) and filesystem fixtures |
| `octocode-engine`, `octocode-io`, `octocode-security` | Internal crates: the primitives the parses run over |
| `octocode-test-support` (development) | The fixture grammar the fact-admission tests read (`tests/fact_admission.rs`), `TmpDir` and thread CPU time |

## Security (`crates/security`)

It depends on no Octocode crate, so other projects can use it. Keep it that way.

| Dependency | Owned job |
|---|---|
| `regex` | The known secret-format patterns |
| `regex-automata` | Searching the secret-format patterns with lazy-DFA caches kept between scans and threads, charged to the memory budget |
| `regex-syntax` (normal, build) | Deriving the prescan literals from the pattern table at build time (`build.rs`), and the regex-spelling check of request strings |
| `aho-corasick`, `memchr` | The literal prescan that picks the candidate patterns of a text |
| `serde` | `SanitizationResult` derives |
| `sha2`, `hex` | `patterns_identity`, the digest of the pattern list |
| `proptest` (development) | Property tests of `Edits` |

## Runtime base (`crates/runtime-base`)

| Dependency | Owned job |
|---|---|
| `serde`, `serde_json` | Contracts, configuration, and output |
| `memchr`, `simdutf8` | Byte and SIMD UTF-8 scans in contract validation, path policy, cache frames, and sanitization |
| `regex`, `regress` | Native patterns; `regress` runs the contract's ECMAScript patterns during validation |
| `url` | Endpoint and URI validation |
| `base64`, `hex` | Encodings, snapshots, and receipts |
| `sha1` | Git blob ids of the files a local row reads lines from, so each file's `worktree` state is compared with its commit by hash, no blob read (`response/checkout/objects.rs`) |
| `secrecy` | Credential secrecy in the request lifecycle |
| `globset` | Path-policy prune globs (`policy/prune.rs`) |
| `flate2`, `crc32fast` | The `OCZ1` frame of persistent cache values: zlib-rs DEFLATE and a CRC-32 of the inflated bytes (`cache/compressed.rs`) |
| `foldhash`, `parking_lot`, `zerocopy` | Cache maps, locks, and fixed-layout entry headers |
| `octocode-io`, `octocode-engine`, `octocode-security`, `octocode-contract-types` | Internal crates |
| `tokio` | Request lifecycle and synchronization |
| `libc` (Unix) | Process-group and low-level lifecycle controls |
| `windows-sys` (Windows) | File-handle confinement and job-object process controls |
| `tempfile` (optional, `test-support`; development) | Fixture directories of the tests' shared fixtures (`test_support`), enabled only by dev builds |
| `futures-util`, `sha2` (development) | Stream helpers and digests in tests |
| `serde`, `serde_json` (build) | `build.rs` renders the configuration and tool-identity Rust from the `@octocodeai/config` contracts and embeds the tool contract |
| `octocode-test-support` (development) | JSON fixtures and the shared wiremock mounts (`mock_http`) of the tests |

## Providers (`crates/providers`)

| Dependency | Owned job |
|---|---|
| `reqwest`, `bytes` | Bounded HTTP providers and response bodies |
| `flate2` | gzip request bodies to a remote classification provider (`classification/transport.rs`) |
| `aes-gcm` | Encrypted home credential files |
| `foldhash`, `simdutf8` | Non-cryptographic stripe/body maps and SIMD UTF-8 validation in `saved_answers` |
| `secrecy`, `keyring-core` | Credential secrecy and the platform credential-store abstraction |
| `apple-native-keyring-store` (macOS), `zbus-secret-service-keyring-store` (Linux), `windows-native-keyring-store` (Windows) | OS credential stores |
| `url` | Provider endpoint validation |
| `base64`, `hex` | Encodings and saved-answer keys |
| `serde`, `serde_json` | Provider payloads |
| `tokio` | Provider I/O and synchronization |
| `octocode-io`, `octocode-engine`, `octocode-github`, `octocode-contract-types`, `octocode-runtime-base` | Internal crates |
| `tempfile`, `wiremock`, `futures-util`, `libc` (Unix) (development) | Fixture directories, provider mocks, stream helpers, and process checks in tests |
| `octocode-test-support` (development) | JSON fixtures and the shared wiremock mounts (`mock_http`) of the provider tests |

## Tools shared (`crates/tools-shared`)

| Dependency | Owned job |
|---|---|
| `libc` (Unix) | Process-group and low-level process controls (`bounded_process`) |
| `hex` | Encodings and digests |
| `globset`, `ignore` | Gitignore-aware walks and file-type lead globs (`leads/unparsed.rs`) |
| `foldhash` | Non-cryptographic internal maps across `judged_rows`, `same_line`, and `test_code` |
| `memchr` | Byte scans over source text |
| `regex` | Native patterns |
| `serde`, `serde_json`, `toml` | Payloads, manifests, and output |
| `tempfile` (development) | Filesystem fixtures |
| `octocode-contract-types`, `octocode-engine`, `octocode-syntax`, `octocode-security`, `octocode-io`, `octocode-runtime-base` | Internal crates; the parse engines with their default grammars |
| `octocode-test-support` (development) | Fixtures for tests: the conformance grammar and `TmpDir` |

## AST search (`crates/tool-ast`)

| Dependency | Owned job |
|---|---|
| `ignore` | Gitignore-aware walks for `structureSearch` code shape |
| `memchr` | Byte scans over source text |
| `foldhash`, `rustc-hash` | Non-cryptographic internal sets and maps in AST matching |
| `regex` | Native patterns |
| `serde`, `serde_json` | Payloads, manifests, and output |
| `tempfile` (development) | Filesystem fixtures |
| `octocode-contract-types`, `octocode-engine`, `octocode-syntax`, `octocode-runtime-base`, `octocode-tools-shared` | Internal crates; the parse engines with their default grammars |
| `octocode-security` (development) | Redaction placeholders and limits the tests assert against |
| `octocode-test-support` (development) | Fixtures for tests: the wiremock mounts and the conformance grammar |

## Clasify (`crates/tool-clasify`)

| Dependency | Owned job |
|---|---|
| `bytes`, `futures-util`, `reqwest` | Bounded HTTP and streamed responses of URL captures (`source_capture/url/fetch.rs`) and batched judgments (`judgment`) |
| `secrecy` | Classification provider credentials (`judgment`) |
| `base64`, `hex` | Encodings and digests |
| `crc32fast`, `imagesize`, `zune-jpeg`, `zune-png` | Dimensions of captured PNG and JPEG images, and padding small images for the classification provider |
| `encoding_rs` | Decoding the charset a captured page declares |
| `flate2` | Zlib compression for padded classification PNGs (`source_capture/assets/fit.rs`) |
| `html5ever` | Text extraction from captured URL sources |
| `serde`, `serde_json` | Payloads, manifests, and output |
| `tokio` | Asynchronous capture I/O |
| `url` | URL parsing and validation |
| `libc` (Unix) | No-follow, non-blocking opens of local assets |
| `tempfile`, `wiremock` (development) | Filesystem fixtures and mock HTTP servers |
| `octocode-contract-types`, `octocode-engine`, `octocode-github`, `octocode-io`, `octocode-runtime-base`, `octocode-providers`, `octocode-tools-shared` | Internal crates |
| `octocode-test-support` (development) | Shared wiremock mounts in tests |

## Code graph (`crates/tool-graph`)

| Dependency | Owned job |
|---|---|
| `flate2` | DEFLATE compression for graph blocks and checkpoints |
| `getrandom`, `hex` | Encodings, digests, and random nonces |
| `memchr`, `simdutf8` | Byte scans and SIMD UTF-8 validation over graph blocks and source text |
| `foldhash`, `rustc-hash` | Non-cryptographic internal maps and sets across graph building and queries |
| `serde`, `serde_json`, `toml` | Payloads, manifests, and output |
| `tempfile` (development) | Filesystem fixtures |
| `octocode-contract-types`, `octocode-engine`, `octocode-syntax`, `octocode-security`, `octocode-lsp`, `octocode-io`, `octocode-runtime-base`, `octocode-tools-shared` | Internal crates; the parse engines with their default grammars |
| `octocode-test-support` (development) | Fixtures for tests: the wiremock mounts and the conformance grammar |

## Local tools (`crates/tool-local`)

| Dependency | Owned job |
|---|---|
| `flate2` | DEFLATE compression for packed `localSearch` page streams (`local_search/packed.rs`) |
| `compact_str` | Inline short strings (`<= 24` B) for `Declaration` and saved outline kinds (`local_search/enclosing`) |
| `foldhash`, `rustc-hash` | Non-cryptographic internal maps and sets across `localSearch` and `structureSearch` |
| `hex` | Encodings, digests, and random nonces |
| `memchr`, `simdutf8` | Byte scans and SIMD UTF-8 validation across `localSearch` and `large_source` |
| `regex` | Native patterns |
| `serde`, `serde_json` | Payloads, manifests, and output |
| `sha2` (development) | Digests in tests |
| `tempfile` (development) | Filesystem fixtures |
| `octocode-contract-types`, `octocode-engine`, `octocode-syntax`, `octocode-security`, `octocode-io`, `octocode-runtime-base`, `octocode-tools-shared` | Internal crates; the parse engines with their default grammars; `octocode-io` for the large-source scan's primitives (`large_source`) |
| `octocode-test-support` (development) | Test fixtures |

## LSP search (`crates/tool-lsp`)

| Dependency | Owned job |
|---|---|
| `futures-util`, `reqwest` | Bounded HTTP and streamed responses |
| `ignore` | Gitignore-aware walks for `lspSearch` |
| `foldhash`, `rustc-hash` | Non-cryptographic internal maps and covered-file sets (`lsp_search/scope`) |
| `hex` | Encodings, digests, and random nonces |
| `memchr`, `simdutf8` | Byte scans and SIMD UTF-8 word scans (`lsp_search/words.rs`) |
| `regex` | Native patterns |
| `serde`, `serde_json`, `toml` | Payloads, manifests, and output |
| `tokio` | Asynchronous I/O, processes, timeouts, and synchronization |
| `url` | URL parsing and validation |
| `tempfile` (development) | Filesystem fixtures |
| `libc` (Unix), `windows-sys` (Windows) | The editor lock's owner and liveness checks (`editor_lock`) |
| `octocode-contract-types`, `octocode-engine`, `octocode-syntax`, `octocode-security`, `octocode-lsp`, `octocode-io`, `octocode-runtime-base`, `octocode-tools-shared` | Internal crates; the parse engines with their default grammars |
| `octocode-test-support` (development) | Fixtures for tests: the wiremock mounts and the conformance grammar |

## Package tools (`crates/tool-packages`)

| Dependency | Owned job |
|---|---|
| `base64`, `hex` | Encodings, digests, and random nonces |
| `flate2` | Reading `.cargo_vcs_info.json` from `.crate` archives |
| `futures-util`, `reqwest` | Bounded HTTP and streamed responses |
| `regex` | Native patterns |
| `secrecy` | Credential secrecy |
| `semver` | Registry version ranges |
| `serde`, `serde_json` | Payloads, manifests, and output |
| `tokio` | Asynchronous I/O, processes, timeouts, and synchronization |
| `url` | URL parsing and validation |
| `sha2` (development) | Digests in tests |
| `wiremock` (development) | Mock HTTP servers in tests |
| `octocode-contract-types`, `octocode-engine`, `octocode-github`, `octocode-io`, `octocode-runtime-base`, `octocode-providers` | Internal crates; no parse engine or grammar (the empty-search broadening is `octocode_runtime_base::response::broaden`) |
| `octocode-test-support` (development) | Fixtures for tests: the wiremock mounts and the conformance grammar |

## GitHub tools (`crates/tool-github`)

| Dependency | Owned job |
|---|---|
| `base64`, `hex` | Encodings, digests, and random nonces |
| `bytes`, `futures-util` | Bounded HTTP and streamed responses |
| `globset` | PR changed-file `include` globs and ref patterns |
| `regex` | Native patterns |
| `serde`, `serde_json` | Payloads, manifests, and output |
| `tokio` | Asynchronous I/O, processes, timeouts, and synchronization |
| `url` | URL parsing and validation |
| `getrandom` | Random nonces of system-git blob transfers and askpass (`gh_git`) |
| `memchr` | Byte scans of git output |
| `libc` (Unix) | The askpass helper's liveness check (`gh_git/process/askpass.rs`) |
| `sha1`, `tempfile` (development) | Git blob OID digests and filesystem fixtures in tests |
| `wiremock` (optional, `test-support`; development) | Mock HTTP servers in tests and the GitHub fixtures (`gh_shared::test_support`) |
| `octocode-test-support` (development) | Shared test fixtures, never a release edge |
| `octocode-contract-types`, `octocode-engine`, `octocode-syntax`, `octocode-security`, `octocode-github`, `octocode-io`, `octocode-runtime-base`, `octocode-providers`, `octocode-tools-shared` | Internal crates; the parse engines with their default grammars |

## Runtime facade (`crates/runtime`)

| Dependency | Owned job |
|---|---|
| `futures-util` | Bounded HTTP and streamed responses |
| `hex` | Encodings, digests, and random nonces |
| `secrecy` | Credential secrecy |
| `serde`, `serde_json` | Payloads, manifests, and output |
| `tokio` | Asynchronous I/O, processes, timeouts, and synchronization |
| `url` | URL parsing and validation |
| `toml` (build, development) | `build.rs` reads the path dependencies of the manifests the build identity hashes; manifest parsing in architecture guard tests |
| `base64`, `regex`, `sha2`, `tempfile`, `wiremock` (development) | Encodings, pattern checks, digests, filesystem fixtures, and mock HTTP servers in tests |
| `getrandom`, `hyper`, `hyper-util`, `zerocopy` (optional, `dev-unify`) | Feature unification for development builds: the features the test selection's dev-dependencies turn on |
| `octocode-contract-types`, `octocode-engine`, `octocode-syntax`, `octocode-lsp`, `octocode-github`, `octocode-io`, `octocode-runtime-base`, `octocode-providers`, `octocode-tool-ast`, `octocode-tool-clasify`, `octocode-tool-github`, `octocode-tool-graph`, `octocode-tool-local`, `octocode-tool-lsp`, `octocode-tool-packages`, `octocode-tools-shared` | Internal crates; the parse engines with their default grammars |
| `octocode-security` (development) | Redaction placeholders and limits the tests assert against |
| `octocode-test-support` (development) | Fixtures for tests: the wiremock mounts and the conformance grammar |

## Test support (`crates/test-support`)

| Dependency | Owned job |
|---|---|
| `base64`, `hex` | Encodings, digests, and random nonces |
| `serde`, `serde_json`, `toml` | Payloads, manifests, and output |
| `sha2` | Digests in tests |
| `tokio` | Asynchronous I/O, processes, timeouts, and synchronization |
| `wiremock` | Mock HTTP servers in tests |
| `tempfile` | `TmpDir` |
| `libc` (Unix) | Thread CPU time (`cpu`) |
| `octocode-engine`, `octocode-syntax` | Internal crates: the conformance grammar reads the graph-fact model and the grammar registry |

## Other crates

- `octocode-github`: GitHub transport (`reqwest`, `bytes`, `futures-util`, `tokio`), `url`, `base64` (file contents), `sha1` (Git blob OID verification), `sha2`/`hex` (cache keys), `secrecy`, payload serialization (`serde`, `serde_json`), `octocode-io` (HTTP client policy and bounded memo), and the contract types it reports (`octocode-contract-base`: error codes and client waits). Configuration stays in the runtime base; credential discovery and keyrings are `octocode-providers`. Development: `flate2`, `tempfile`, `wiremock`, and `octocode-test-support` (the shared wiremock mounts, `mock_http`).
- `octocode-contract-base`: the `serde` derives of the generated wire types the crates below `octocode-contract-types` name.
- `octocode-contract-types`: the generated wire types' `serde`/`serde_json` derives, `regress` (their ECMAScript patterns), and `octocode-contract-base`, whose types it re-exports.
- `octocode-io`: optional `reqwest` client policy, `http` and `hyper-util` behind its `http` feature (URI and system-proxy resolution, enabled only by network crates so local tool crates link no HTTP stack), `bytes`, `futures-util`, `secrecy`, `tokio-util`, `foldhash` and `parking_lot` (the shared bounded memo and its budget), `getrandom`, `hex`, `libc` (Unix), and `tokio`. Development: `flate2`, `tempfile`, and `wiremock`.
- `octocode-lsp`: `indexmap` with `foldhash` for the pool's bounded least-recently-used start backoffs (no LRU crate), `rustc-hash`, `simdutf8`, and `hex` for JSON-RPC framing, workspace maps, and digests; `tokio`, `serde`/`serde_json`, `toml`, `globset`, `ignore`, `url`, `which`, `libc` (Unix), `windows-sys` (Windows), `tree-sitter`, and internal crates (`octocode-io`, `octocode-engine`, `octocode-syntax`, `octocode-security`) for the language-server client, its process pool, transport and workspace discovery. Development: `tempfile`.
- `octocode-cli` (the `octocode-mcp` binary):
  - `clap` for arguments; `tokio` for the async runtime (a current-thread reactor; tool work runs on its blocking pool).
  - `flate2`, `zip`, `reqwest`, `futures-util` and `url` for managed language-server downloads and installs.
  - `hyper`, `hyper-util`, `http-body-util`, `bytes`, `tokio-util`, `getrandom`, `base64` and `subtle` for the private loopback server of `octocode-mcp config view`: one-time tokens, compared in constant time.
  - `rmcp` (`server`, `transport-io`) for `octocode-mcp mcp`, the stdio MCP server: protocol framing and both protocol eras; tool listing and execution stay in this crate and the runtime.
  - `serde`, `serde_json` and `toml` for MCP client configs and skill bundles.
  - `tempfile` to stage a skill install beside its destination, so a failed replace rolls back.
  - `junction` (Windows) for skill directory links; `libc` (Unix) for the warm server: detaching its session, its owner check, and file timestamps; `mimalloc` on every target so multi-threaded rayon/tokio allocations avoid system allocator lock contention (and glibc's per-thread arenas holding freed memory); `libmimalloc-sys` (`extended`) for the same allocator's C entry points: `tree-sitter`'s parse trees, queries and parser stacks allocate through it (`tree-sitter`, a direct dependency for `set_allocator` at startup), and `mi_collect` returns its free pages to the system when the engine releases memory.
  - Internal crates: `octocode-native`, `octocode-runtime-base`, `octocode-providers`, `octocode-github`, `octocode-lsp`, `octocode-engine`, `octocode-security`, `octocode-io`, and `octocode-contract-types`.
  - Development: `wiremock` and `octocode-test-support`.

## Footprint interpretation

A same-source, same-profile ablation on Darwin ARM64 (2026-09-20, release profile, stripped) measured the runtime library artifact at 27,877,344 bytes without Assembly and CUDA. Enabling only Assembly added 16,528 bytes (+0.06%); enabling only CUDA added 7,116,704 bytes (+6.787 MiB, +25.53%). CUDA ships in `portable-default` regardless; it is the largest grammar. Turning it on by default (2026-10-18, Darwin ARM64, release, stripped) grew the CLI binary from 53,075,776 to 60,389,296 bytes, about 6.9 MiB. These are shipped-artifact sizes, not source or build-cache sizes.

## Duplicate versions

`cargo tree --workspace --all-features --duplicates` lists the version splits. They are transitive and no Tree-sitter grammar is duplicated; pinning cannot collapse them without patching upstream crates:

- `core-foundation` 0.9 and 0.10: 0.9 comes through `reqwest`'s `system-proxy` feature, which honors the OS proxy settings.
- `syn` 2 and 3: an upstream split between proc-macro crates.
- `base64` 0.22 and 0.23, `itertools` 0.13 and 0.15: development only, through `wiremock` and `criterion`.
