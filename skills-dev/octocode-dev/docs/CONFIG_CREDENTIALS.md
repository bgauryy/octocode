# Configuration credentials

Paths under `packages/octocode-config/` unless `crates/` (`packages/octocode-native/crates/`), per [ADDING_CONFIG.md](ADDING_CONFIG.md).

## Credentials
Excluded from `ResolvedConfig`/logs/diagnostics; read via `effective_env` (Rust) / `process.env` (TS).

**Env-only** (no `.octocoderc`): `{"environment":{"MY_SERVICE_API_KEY":{"dotenv":"all","description":"My Service API credential"}}}`. `never`=process-only; avoid `all` for protected infra. Read: `config.env_value("MY_SERVICE_API_KEY").filter(|v| !v.trim().is_empty())` / `process.env.MY_SERVICE_API_KEY?.trim() || undefined`.

GH tokens (`tokenPriority`, lower wins): `GH_TOKEN`(0), `GITHUB_TOKEN`(1). Gen derives `ENV_TOKEN_VARS`, source types, protected sets. Source>name (ws `GITHUB_TOKEN`>home `GH_TOKEN`); `tokenPriority` breaks ties.

**Env-first, `.octocoderc` fallback**: `credential: true` (`string`/`url`/`path`)+`dotenv`:
```json
"myService":{"title":"My Service","fields":{"key":{"type":"string","default":null,"credential":true,"description":"My Service API key fallback.","env":{"name":"MY_SERVICE_API_KEY","dotenv":"all","normalize":"trim"}}}}
```
Rust loads file fallback into `effective_env` (omitted from `ResolvedConfig`). Ref: `classification.{api,apiHost,model}` (`apiHost`: `dotenv:"home"`). Saving `url` rejects userinfo/query/fragment; bad file URL fails closed.

Tests (`crates/runtime-base/src/config/layering_tests.rs`): env>`.octocoderc`, ws>home, blank falls back while process opt-out holds, `Debug`/diagnostics/JSON/`get_config_value` omit secret; post-build [packaged checks](../../../packages/octocode-native/docs/GITHUB_AUTH_TESTS.md#packaged-checks).

**Skill/script keys & endpoints**: `declaration/environment.ts` (`type`,`displayDefault`,`group`,`docsUrl`); keys `credential:true`, endpoints `dotenv:'home'`. `tests/config-coverage.test.ts` blocks undeclared `OCTOCODE_*`/`*_API_KEY`/`*_BASE_URL` or ws-writable endpoints.

## API keys in skill scripts
`API_KEYS` resolve via `getKey` (process->home `.env`->ws `.octocode/.env`). Provider skills (`skills/<skill>/package.json`, devDep `@octocodeai/config: workspace:*`) re-export `getKey` in `src/keys.mjs`; `yarn build` runs `skills/common/bundle-skill.mjs`->`scripts/keys.mjs` (`yarn lint` checks). Import `./keys.mjs`, not `process.env`. Post `src/keys.ts` edit: rebuild config + skills.
