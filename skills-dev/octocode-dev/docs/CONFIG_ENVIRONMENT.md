# Configuration sources and environment bindings

Decl: [ADDING_CONFIG.md](ADDING_CONFIG.md). `crates/`=`packages/octocode-native/crates/`.

## Sources
Highest first/field: process/MCP `env`->ws `.octocode/.env`->home `.env`->ws `.octocode/.octocoderc`->home `.octocoderc`->default. Invalid/missing/blank falls through. Protected ws `.octocoderc` fields (`dotenv`!=`all`) skip w/ `workspace_config_protected` warning (like ws `.env`). CLI & MCP load both `.env`s; Node helpers load ws unless `trusted:false`. Native LSP trust is separate.

## Environment binding
<=1 `env` binding/setting (`{"name":"OCTOCODE_..."}`). All Octocode vars live in contract (source labeling, protection, docs, resolver). External vars (toolchains, `NPM_CONFIG_USERCONFIG`, `GIT_CONFIG_*`, `XDG_CONFIG_HOME`) aren't settings; `PROCESS_ENV` (`crates/engine/src/process_env.rs`) lists engine-read ones for warm-server keying. Invalid env values skip w/ warning.

|Property|Effect|
|---|---|
|`dotenv`|`all` (default: ws/home `.env`), `home` (home `.env`), `never` (shell/CI/MCP env; protected-key set)|
|`normalize`|`"trim"`, `"lower"` (trim+lowercase)|
|`workspaceNarrowsTo`|On `dotenv:"home"`, sole value ws may set (e.g. `storage.mode: memory`)|
