# Adding configuration to Octocode

Docs: `<repo>/docs/{CONFIGURATION,AUTHENTICATION}.md`. Paths under `packages/octocode-config/` unless `crates/` (`packages/octocode-native/crates/`). See [CONFIG_ENVIRONMENT.md](CONFIG_ENVIRONMENT.md), [CONFIG_CREDENTIALS.md](CONFIG_CREDENTIALS.md).

## Architecture
Sole decl: Zod in `scripts/config-contract/declaration/{sections,environment}.ts` (schema: `scripts/config-contract/schema.ts`) -> `config-contract{.json,.schema.json}`:
- TS: `src/config/contract.generated.ts` + `<repo>/docs/CONFIGURATION.md` table;
- Rust: `crates/runtime-base/build.rs`->`$OUT_DIR/config_contract.rs` (manifest-relative, native-only, fails closed). Generic Rust resolver/validator is sole resolver.

No hand-edits to generated files, Rust structs (`resolver.rs`/`validation.rs`), or doc defaults/ranges. Set `displayDefault` if `null` has meaning. TS never resolves (`octocode-mcp config` prints native). `.`=Node builtins; `src/{home,dotenv}.ts` & `src/config` skip core (`./schema`/`./mcp` re-export).

## What is a setting
User choices only (creds/endpoints/switches/tool lists/scopes/storage/model/presentation). Internal limits (timeouts/retries/pages/TTLs/concurrency/spend/RAM)=code constants (no number type): shared `RuntimeLimits::DEFAULT` (`crates/runtime-base/src/execution/limits.rs`; tests:`ToolRuntime::with_limits`), single-use beside use w/ doc comment (`IDLE_EXIT`, `crates/cli/src/cli/serve.rs`). Disclose evidence-bounding limits; link constants.
Retire: delete decl/consumers/tests+regen (no tombstones). Rename: everywhere+regen (no aliases).

## Add a setting
Edit `declaration/sections.ts`, run `yarn workspace @octocodeai/config generate:config-contract`. Example `output.compact` in `output` section's `fields`:
`"compact":{"type":"boolean","default":false,"description":"Render compact text content.","env":{"name":"OCTOCODE_OUTPUT_COMPACT"}}`.
Gen updates TS/Rust/env/validation/unknown-keys/`config list`/docs. Test downstream behavior only.
- Types: `boolean`/`string`/`url`(HTTP(S))/`path`(abs/home)+`default`; `stringArray`+`default`, opt `itemFormat:"path"`; `enum`+`values`(1st=default), opt `typeName`. `null` input=unset; `null` default=opt str/nullable array.
- Sections: `"cache":{"title":"Cache","fields":{}}` (`sections.ts`; enter `.octocoderc`/`ResolvedConfig` except creds; nested `parent.child` needs parents).
- Rust: `config.resolved.<section>.<field>` (`config.resolved.tools.enable_clone`), `config.env_value("OCTOCODE_TYPESAFE_KEY")`.

## Checks
```bash
yarn workspace @octocodeai/config generate:config-contract
yarn workspace @octocodeai/config test
node skills-dev/octocode-dev/scripts/dev.mjs test:dev --crate runtime-base -- config::
```
Verify `octocode-mcp config --json` + 1 MCP session/setting.
