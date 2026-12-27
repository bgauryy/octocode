# Developing Octocode

Rules/`dev`/`octo`: `<repo>/AGENTS.md`. Docs: [RUST_BUILDS.md](RUST_BUILDS.md) ([tools](RUST_BUILDS.md#rust-dev-tools)), [LINT_CHECKS.md](LINT_CHECKS.md), [PROFILING.md](PROFILING.md).
`cfg(windows)`/`cfg(unix)`: `dev gates` runs `check:cross` (`win32-x64-msvc`, `linux-x64-gnu`; `build-native.cjs --check`, [PUBLISHING.md](../../../packages/octocode-native/docs/PUBLISHING.md#build)); missing cargo-xwin/cargo-zigbuild/zig/target fails w/ install cmd.

## Where code lives
`crates/`=`packages/octocode-native/crates/`; `RB`=`crates/runtime-base/src`; `CORE`=`../octocode-mcp-host/packages/octocode-core`; `TC`=`CORE/src/toolContract`.
No tool->tool imports; shared->`tools-shared` (`SHARED_LAYERS`, `crates/runtime/src/tools/module_boundaries/tool_edges.rs`). `engine`: grammar-free primitives (no policy). `syntax`: Tree-sitter/oxc, minify, structural search, fact scan. `lsp`: pool/discovery/SCIP. `security`: standalone secret detect/redact (0 Octocode deps). `io`: I/O/memo/HTTP. `test-support`: dev-dep only.

|Piece|Path|
|---|---|
|Defs|`TC/tools/{<tool>,_*}.ts`, `published{,Forms,Json}.ts`; graph tools: `packages/octocode-graph/contract/`|
|Rules/lim|`TC/{nativeRules/,instructions,outputSchemas,outputEnvelope,outputResponse,limits}.ts` (`MCP_INSTRUCTIONS`,`MCP_TOOL_INSTRUCTIONS`; CLI `<cli>`: `crates/cli/src/cli/schema.rs`)|
|Contract|`packages/octocode-config/contract/` (`crates/runtime-base/build.rs`); `contract-{types,base}`|
|Effects|`RB/contracts/{field-effect-coverage.json,prepare.rs,validate.rs,normalize.rs}` (`field_effect_coverage.rs`; `normalize/ignored.rs`: omits unused `view`/`ordering`/`execution`, refuses others unless eq)|
|Dispatch|`crates/runtime/src/runtime/{dispatch,domain_dispatch}.rs`, `engine/`|
|Tools|`crates/tool-<family>/src/<snake_tool>/` (`local`,`ast`,`lsp`,`github`,`packages`,`graph`,`clasify`); `tool-clasify/src/{judgment,selection,source_capture,source_sections}/`|
|GH/prov|`crates/github/` (`transport/saved.rs`), `crates/providers/src/`|
|Resp/sec|`RB/response/{paging,continuations,cursor}.rs`, `RB/{policy,security}/`, `crates/security/`, `RB/execution/limits.rs` (`RuntimeLimits::DEFAULT`)|
|CLI/MCP|`crates/cli/src/cli{.rs,/mcp_server*,/skill/}` (Node-staged `skills/`); `packages/octocode-mcp/src/{index.ts,cli/native-delegate.ts}`|
|Cfg/test|[ADDING_CONFIG.md](ADDING_CONFIG.md); `skills-dev/octocode-dev/scripts/providers/`; `CORE/src/__tests__/` (`publishedSurfaceBudget`), `crates/{runtime,cli}/tests/main.rs` (1 bin/crate)|

## Contract pipeline
1. Edit/build `CORE` or `packages/octocode-graph/contract/` -> `dev contracts:regen` (refreshes sibling or npm pin post `dev setup --reset`; runs `@octocodeai/config generate:tool-contract`; `check:tool-contract` fails stale).
2. `dev build:dev`: `--check=fast` (JSON+headers); `check:tool-contract`/verify/`dev gates` diff full Rust bodies. Staging verifies `--version` (ver+8-char fingerprint), keeping old bin on mismatch.
3. Release: align config dep; `npm pack --ignore-scripts` in core -> `yarn workspace @octocodeai/config check:core-contract-sync:packed /abs/core.tgz`; post-publish `check:core-contract-sync:published` pre `dev build:publish` (catches presentation edits).
`tool_types.rs` keeps reachable native types only (regen on ref edits). Contract embedded (no runtime override). New field: core->regen->impl->effect (`dev test:dev -- field_effect_coverage::`). Public limits: core `limits`. Update `<repo>/docs/OCTOCODE_TOOLS.md`.
