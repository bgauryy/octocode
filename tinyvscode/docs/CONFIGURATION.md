# Configure tinyeditor

Open Settings with `Cmd+,` on macOS or `Ctrl+,` elsewhere. Personal settings live in `~/.tinyeditor/config.toml` (`%USERPROFILE%\.tinyeditor` on Windows). `TINYEDITOR_HOME` overrides that base directory. `tinyeditor --profile NAME` selects an isolated stack profile under `<base>/profiles/NAME/`, with its own configuration, plugin directory and state store. Stack profiles are separate from the agent connection profiles below.

The app watches the settings file. Valid edits apply when it next checks disk; invalid edits show an error and keep the previous settings active. Missing settings use defaults. Unknown top-level keys produce a warning. Settings that choose programs or connections affect subsequent launches; saving a configuration does not replace an already-running vendor CLI process.

## Editor, terminal and workspace settings

| Key / Table | Default | Effect |
|---|---|---|
| `theme` · `font_size` · `menu_bar` | system · `13.0` · `"auto"` | Color theme name, UI/editor/terminal text size (`8..=32`), and top menu mode (`"auto"`, `"top"`, `"compact"`, `"off"`). |
| `shell` · `scrollback` | login shell · `10000` | Terminal shell executable and retained scrollback lines per tab. |
| `autosave_ms` · `refresh_min_secs` | `1000` · `2` | Autosave delay (`0` = manual only) and minimum Git working-tree poll interval. |
| `startup_welcome` | `true` | Show the Welcome screen when launched without a target path. |
| `bracket_colorization` · `bracket_guides` · `linked_editing` · `sticky_scroll` · `inlay_hints` · `auto_closing_brackets` | `true` | Editor visual and structural editing aids; `inlay_hints` renders viewport-bounded LSP type/parameter pills without reflowing text; `auto_closing_brackets` closes brackets and the language's quotes as you type. |
| `error_lens` · `error_lens_max_problems` | `true` · `25` | Inline end-of-line diagnostic text and per-file cap (`1..=200`). |
| `update_imports_on_rename` | `true` | Request LSP `workspace/willRenameFiles` edits when renaming files. |
| `workspace_warm_lsp` · `workspace_lsp_idle_secs` · `lsp_max_rss_mb` | `2` · `600` · `4096` | Warm parked LSP slot cap (`0..=8`), idle stop timeout (`>= 30 s`), and per-server RSS ceiling (`256..=65536 MiB`). |
| `exclude_globs` | 17 build/cache globs | Glob patterns excluded from search, Quick Open, and indexing. |
| `[tasks]` · `[lsp]` · `[keys]` | `{}` | Named shell tasks, extension-to-server overrides, and shortcut overrides: a command title as the palette shows it (`"Edit: Toggle Line Comment" = "ctrl+shift+7"`, two presses as `"cmd+k cmd+s"`, `"none"` unbinds) or `"<plugin_id>.<command>"`. A user shortcut takes its chord from the command that had it; unknown names, unreadable chords and clashes are listed when the settings apply. **Preferences: Open Keyboard Shortcuts** lists every command and writes this table for you: click a command and press its new keys. |

`exclude_globs` replaces the default list when supplied. The current defaults exclude `node_modules`, `bower_components`, `target`, `venv`, `.venv`, `.next`, `.nuxt`, `.svelte-kit`, `.turbo`, `.parcel-cache`, `.yarn`, `.gradle`, `dist`, `coverage`, `.cache`, `.octocode/tmp`, and `__pycache__` at any depth. Numeric limits in the table are clamped during parsing; they are not independent performance promises.

For example, this configuration disables autosave, limits parked language servers and adds a named task. Run commands and tasks only in a trusted workspace.

```toml
autosave_ms = 0
workspace_warm_lsp = 1

[tasks]
check = "cargo check"

[keys]
"Edit: Toggle Line Comment" = "ctrl+shift+7"
```

## Choose the agent mechanism

| Surface | Configuration owner | Launch |
|---|---|---|
| Tiny Agent with direct API models | `[agent.profiles.<id>]`, credentials and selected MCP servers | Select an API profile in Tiny Agent |
| Structured ACP or Codex app-server | Named ACP/Codex profile | Select that profile in Tiny Agent |
| Configured terminal agent | Named terminal profile, or legacy `agent.command` / `agent.protocol` | Coding-agent command |
| External CLI chat | Installed vendor executable and its login; `[cli_chat]` for access, MCP servers and arguments | Top-right speech bubble or `Cmd/Ctrl+L`, then **CLI** |

CLI chat discovers Claude, Cursor, Antigravity and Codex; it does not use a Tiny Agent API profile's credentials or Wasm hooks. It supports up to eight independent open sessions. See [CLI chat](AGENTS.md#external-cli-ai-chat) for launch overlays, authentication and current validation limits.

### `[agent]`

| Field | Default | Meaning |
|---|---|---|
| `mcp` | `true` | Allow coding agents to reach the window through its MCP integration. |
| `command` | unset | Legacy agent command; named profiles provide explicit executable/argument settings. |
| `protocol` | `"terminal"` | Legacy connection mode: `"terminal"` or `"acp"`. Does not select the separate CLI chat. |
| `default_profile` | unset | Named agent profile selected by default: a `config.toml` profile or one a `models.json` links. A name no file links any more is dropped when the files are read. |
| `max_concurrent_builds` | `2` | Shared build concurrency, clamped to `1..=8`. |
| `exec_idle_timeout_secs` | `120` | Execution idle timeout, clamped to at least 5 seconds. |
| `notify_when_unfocused` | `true` | System notifications for background chat completion, failure or approval requests. |
| `profiles` | empty | Named connections, described below. |
| `pi_models` | enabled, default path | Linked Pi configuration, described below. |

### `[agent.profiles.<id>]`

Use **Settings → Providers** to sign in to a vendor CLI or open the vendor's API setup. **API Providers & Models** also accepts custom hosts and lists saved profiles. IDs contain 1–32 ASCII letters, digits, `_` or `-`. The fields belong to the selected kind; mixing CLI and API fields fails validation.

| Fields | Use |
|---|---|
| `kind` | `"api"`, `"acp"`, `"codex"` or `"terminal"` (default). |
| `program`, `args` | Executable and separate arguments for terminal/ACP. Codex uses `codex` unless a program is supplied and does not accept custom `args`. API profiles cannot set these. |
| `wire`, `base_url` | Required for API: `"openai-chat"` (Chat Completions, for OpenAI-compatible servers), `"openai-responses"` (the Responses API, for `api.openai.com` reasoning models), `"anthropic-messages"` or `"gemini-generate-content"`, plus the endpoint. The **OpenAI** provider button starts a profile on `"openai-responses"`; a profile saved with `"openai-chat"` keeps it. |
| `auth`, `api_key_env`, `credential_ref` | Authentication source and its matching reference, as described below. |
| `models`, `default_model` | Model IDs and optional default for API/Codex. IDs must be unique; the default must be in the list. |
| `mcp_servers` | IDs of explicitly enabled personal MCP servers granted to this profile; empty by default. |
| `adaptive_thinking` | Default `false`; API profiles using Anthropic Messages only. |
| `anthropic_cache_one_hour` | Default `false`; Anthropic Messages at `https://api.anthropic.com` only. |
| `max_turn_input_tokens` | Optional positive input-token budget for a Tiny Agent turn. |
| `max_turn_requests` | Optional Tiny Agent request budget, `1..=64`. |
| `reasoning` | Optional API-profile reasoning depth: `"low"`, `"medium"`, `"high"`, `"xhigh"` or `"max"`. Unset sends no setting, so each model keeps its own default. Mapping per dialect is below. |
| `max_output_tokens` | Optional positive output-token ceiling per request (API profiles). Thinking counts toward it on Anthropic and Gemini. |
| `hooks` | Empty by default; before/after Wasm tool checks for API profiles only. See [hook configuration](AGENT_HOOKS.md). |

`reasoning` and `max_output_tokens` (**Settings → API Providers & Models → profile → Reasoning**) are written onto every Tiny Agent request in the dialect's own fields:

| `reasoning` | Anthropic Messages `output_config.effort` | OpenAI Chat `reasoning_effort` | OpenAI Responses `reasoning.effort` | Gemini 3+ `thinkingLevel` | Gemini 2.5 `thinkingBudget` |
|---|---|---|---|---|---|
| unset | not sent (model default) | not sent | not sent | not sent | not sent |
| `low` | `low` | `low` | `low` | `low` | `1024` |
| `medium` | `medium` | `medium` | `medium` | `medium` | `8192` |
| `high` | `high` | `high` | `high` | `high` | `24576` |
| `xhigh` | `xhigh` | `xhigh` | `xhigh` | `high` | `24576` |
| `max` | `max` | `xhigh` | `xhigh` | `high` | `24576` |

- **Output ceiling:** `max_output_tokens` becomes Anthropic `max_tokens`, OpenAI Chat `max_completion_tokens`, OpenAI Responses `max_output_tokens` and Gemini `generationConfig.maxOutputTokens`. Unset, Anthropic gets `64000` on streamed requests with `adaptive_thinking` (`16384` buffered, `8192` without adaptive thinking) and the other dialects send nothing.
- **Gemini thinking models** (`gemini-2.5-*`, `gemini-3*` and later, `gemini-*-latest`) always get `thinkingConfig.includeThoughts = true`, so thought summaries stream as reasoning; other Gemini ids (`gemini-2.0-*`, unknown ids) get no `thinkingConfig`, which they reject.
- **OpenAI Responses** requests are stateless (`store: false`) and always ask for `reasoning.summary: "auto"` (shown as reasoning) and `include: ["reasoning.encrypted_content"]`; each round's reasoning items go back unchanged, so the model keeps its reasoning across tool calls.
- **Refused fields:** when a model or compatible server answers `400` naming `reasoning_effort`, `effort`, `output_config`, `reasoning.*`, `include` or a thinking field, the request is retried without the reasoning fields and later requests of that turn leave them out. On Responses a refused `reasoning.summary` (an organization not verified for summaries) goes alone first, keeping the effort and the encrypted reasoning.
- Anthropic never receives `thinking: {type: "disabled"}` or `budget_tokens` (both are refused by Claude Opus 5.5, Sonnet 5.5 and Fable); `adaptive_thinking` only adds `thinking: {type: "adaptive", display: "summarized"}`.

API profiles accept `auth = "env"` with `api_key_env`, `"keychain"` with an optional `credential_ref`, or `"none"` for an IP-loopback endpoint. HTTP is permitted only for explicitly unauthenticated loopback connections; remote endpoints require HTTPS. URLs cannot contain embedded credentials, a query or a fragment. A hostname such as `localhost` is not the IP-loopback exception: use `127.0.0.1` or `[::1]`.

Codex app-server profiles require an API key through `env` or `keychain`; they do not reuse the separate CLI chat's subscription login. Terminal/ACP profiles accept `external` or `none`, leaving login to the executable. Do not put secret values in `api_key_env`: it is an environment variable's **name**. Save secret values through the credentials UI or the [credential CLI](AGENTS.md#share-skills-and-run-headless-agent-commands). `approved_executable` is managed executable-approval metadata; `pi_source_id` is generated during projection, not a hand-authored setting.

### `[cli_chat]`

Set in **Settings → Providers**. Every key is optional.

| Key | Default | Meaning |
|---|---|---|
| `access` | `"full"` | What a CLI may do without asking. `"full"`: edit files, run shell commands and use every tool and MCP server. `"edit"`: edit files and use the launch's MCP tools; shell commands follow the CLI. `"own"`: tinyeditor adds no permission flags. Each level maps to the vendor's own flags; see [the table](AGENTS.md#external-cli-ai-chat). |
| `mcp_servers` | `true` | Also give CLI sessions every `[mcp.servers]` entry with `enabled = true`, launched through `tinyeditor --mcp-server` so credentials never reach the CLI's command line. |
| `args.<executable>` | none | Extra arguments for one CLI, e.g. `claude = ["--model", "opus"]`. They go before tinyeditor's own, so the prompt stays last. |
| `auth.<executable>` | `"subscription"` | What a CLI runs on. `"subscription"`: its own sign-in (your plan); no API key reaches it, even one set in tinyeditor's environment. `"api-key"`: the key stored for it in the OS keychain, else the environment's (see [the table](AGENTS.md#external-cli-ai-chat)). |
| `keys.<executable>` | none | Written by **Store key**: the keychain reference of a CLI's stored key, never the key. |
| `disabled` | `[]` | Executables left out of the agent panel and the top bar although installed, e.g. `["cursor-agent"]`. |

```toml
[cli_chat]
access = "edit"
mcp_servers = true

disabled = ["cursor-agent"]

[cli_chat.auth]
codex = "api-key"

[cli_chat.args]
codex = ["-c", "model=\"o3\""]
```

### `models.json` (tinyeditor's own model catalog)

New API providers live in `<home>/models.json` (`~/.tinyeditor/models.json`, or the home `TINYEDITOR_HOME` / `--profile` chose), in Pi's schema, edited on **Settings → API Providers & Models** (**Add API Provider**, or a provider's row): provider ID, host (base URL, HTTPS unless an unauthenticated loopback server), protocol, key and model IDs (typed, or **Discover models** once saved). The file is replaced atomically under the settings lock and kept `0600`; the window reloads it when it changes.

```json
{
  "providers": {
    "work": {
      "baseUrl": "https://llm.example.com/v1",
      "api": "openai-completions",
      "apiKey": "keychain:provider/work/3fT9…",
      "models": [{ "id": "chat" }, { "id": "code" }]
    },
    "lab": { "baseUrl": "https://lab.example.com/v1", "api": "openai-responses", "apiKey": "env:LAB_API_KEY", "models": [{ "id": "o-lab" }] },
    "local": { "baseUrl": "http://127.0.0.1:11434/v1", "api": "openai-completions", "models": [{ "id": "qwen" }] }
  }
}
```

| Field | Meaning |
|---|---|
| `api` | `openai-completions`, `openai-responses`, `anthropic-messages` or `google-generative-ai`. |
| `apiKey` | A reference, never a key: `keychain:<ref>` (Settings stores the key in the OS keychain, bound to this home, the provider ID, endpoint and protocol) or `env:<NAME>`; omitted for a loopback server. A literal key leaves its provider out, with an error naming it. |
| `models[]` | The model IDs; the first is the default. |

Each provider links as a read-only profile named by its ID (a second profile `<id>-2` when its models differ in endpoint or adaptive thinking). Files are read in this order: tinyeditor's, then the Pi source below (a picked file, else Pi's own); a provider ID an earlier file declares shadows the same ID in a later one, and the Pi status line names it. A `config.toml` profile of the same name wins over both. **Move all to models.json** moves every `config.toml` API profile the file can hold exactly into it, under the same name and with the same key reference (the stored key keeps working), and removes it from `config.toml` in one locked edit; a profile with hooks, MCP servers, turn limits or reasoning settings stays, with the reason. A Pi source pointed at `<home>/models.json` itself keeps reading it as a Pi file, and Settings does not edit it then.

### `[agent.pi_models]`

`enabled = true` by default. An optional absolute `path` (or `~/…`) chooses the personal `models.json`; relative paths are not resolved against a workspace. Without an override, discovery uses `$PI_CODING_AGENT_DIR/models.json`, then `~/.pi/agent/models.json`. See [supported dialects and import](AGENTS.md#import-pi-models-and-declare-workspace-servers); linking definitions does not run Pi extensions or import its OAuth sessions.

## `[mcp.servers.<name>]`

No personal servers are configured by default. Add servers in Settings, inspect their credentials and enable them before selecting their IDs in an agent profile's `mcp_servers`. `tinyeditor` is reserved for the editor's own server.

| Field | Meaning |
|---|---|
| `transport` | `"stdio"` (default) or `"streamable-http"`. |
| `command`, `args` | Stdio executable and separate argument array. |
| `env_refs` | Stdio environment names mapped to credential-store references. Requires an absolute executable path. |
| `env` | Legacy plaintext environment map. Explicitly enabling such a server fails until its values migrate to credential references. |
| `url` | Streamable HTTP endpoint; cannot be combined with stdio executable/environment fields. |
| `auth`, `api_key_env`, `credential_ref` | HTTP credential selection: `none`, `env`, `keychain` or `oauth`; set only the selected source's reference. |
| `enabled` | `false` blocks launch. Named profiles require explicit `true` **and** selection in `mcp_servers`; CLI chat requires explicit `true` (and `[cli_chat] mcp_servers`). The legacy launch path without a profile treats an omitted value as enabled. |
| `approved_executable` | Managed executable-approval metadata. |

Workspace `mcp.json` and `.agent/mcp.json` are declarations to inspect/import, separate from personal credentials. Their model/provider suggestions and collision rules are in [Coding agents](AGENTS.md#import-pi-models-and-declare-workspace-servers).

## Plugins and debugger configuration

`[plugins]` accepts `registry_url` (optional catalog override) and `trusted_keys` (additional base64 Ed25519 publisher public keys, empty by default). `[plugins.<id>]` contains settings read by that plugin through `config.get`. Those tables do not grant permissions or enable a plugin. Manage approval, enable/disable, updates and uninstall in the Plugins view; grants live in the selected stack profile's state store. See [plugin packages, capabilities and lifecycle](PLUGINS.md).

Debugger launch settings belong to **Run and Debug → Configure launch… → Adapter and launch JSON**, not an invented `[debugger]` table in `config.toml`. Select the adapter, program or attach target there. Enabled plugins can contribute adapter declarations. Node.js is required for the bundled JS/TS adapter; Python/debugpy and LLDB/CodeLLDB have separate setup. See [Debug a workspace](DEBUGGING.md) for commands, capabilities and limits.

## Source of truth and checks

The settings contract is [Configuration type and defaults](../crates/tiny-config/src/lib.rs), [profile validation](../crates/tiny-config/src/agents/mod.rs), [MCP validation](../crates/tiny-config/src/agents/mcp.rs), [Pi discovery](../crates/tiny-config/src/agents/pi_source.rs), and [default exclusions](../crates/tiny-config/src/profiles.rs). [Settings reload](../crates/tiny-app/src/app/settings.rs) keeps the previous configuration after a parse error; [MCP launch selection](../crates/tiny-agent/src/cli/launch.rs) enforces the profile grants.

[Behavioral validation](TESTING.md) and [the feature audit](FEATURE_AUDIT.md) distinguish deterministic checks from live provider, desktop and platform coverage. This reference describes code-backed behavior, not a new live-provider test result.
