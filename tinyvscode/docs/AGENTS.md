# Coding agents (MCP, ACP, and sandboxes)

`tinyeditor` gives coding agents live, revision-checked access to open tabs, multi-root workspaces, language servers, and plugin tools while keeping builds throttled and changesets reversible.

## Connect from Settings

Open **File → Settings**. Personal Settings writes to `~/.tinyeditor/config.toml` (Windows uses the user home directory, normally `%USERPROFILE%\.tinyeditor`). `TINYEDITOR_HOME` selects a different base and `--profile NAME` selects an isolated editor profile. The left menu has **Installed CLIs**, **API Providers & Models**, **MCP Servers** and **Credentials**. Select a profile in the right-hand agent panel to switch chats. **Open Chat as Editor** moves a structured chat into an editor tab and preserves the draft and connection. Terminal profiles open the vendor CLI in a PTY tab. Saving a profile or opening its history sends no model request.

The chat tab shows the conversation title. Press Enter for a new line and Cmd+Enter (Ctrl+Enter on Windows and Linux) to send. **Stop** interrupts the active response. **Copy** beneath a reply copies its Markdown. In a main workspace chat, the **+** inside the composer inserts a reference to an open file. You can edit the reference before sending. In an empty chat, a suggested question opens as a draft.

Open **Sessions** to search the selected provider’s history. Choose a title to return to the chat, **Archive** to move it out of Recent, or **Archived → Restore** to bring it back. The local state database remembers the last open chat and archive choices for this workspace and profile. The direct agent keeps its conversations in separate private journals. Returning to a chat or browsing its history uses zero model requests. If reopening fails, the chat shows the reason and recovers the draft. Choose a session or start a new one before sending.


While a turn is active, the chat shows **Working…** and keeps **Stop** available. Expand **Reasoning summary** when the provider supplies a public summary. Tool cards show progress, approval state and available output. The assistant answer renders Markdown with language-aware code fences. Supported Mermaid diagrams render locally in chat. Use **Show source** to inspect the diagram text. Unknown languages, incomplete fences and unsupported diagrams stay readable as source.

Open **Sessions** in a structured chat to search the active provider's history, start a new session or return to a previous conversation. A wide editor shows the list beside the conversation. A narrow dock keeps pending permissions and **Stop** available while it shows the list in place and returns to the conversation on selection. **Archive** hides a session from Recent for this profile and workspace. Open **Archived → Restore** to put it back. Archiving keeps the provider transcript. **Connect** starts a selected profile that is offline.

| Connection | Choose in Settings | How it runs |
|---|---|---|
| Claude Code, Codex, Cursor or Gemini CLI | Installed CLIs → terminal, with the vendor executable | Use the vendor's interactive sign-in and terminal. Reopen the profile to return to its terminal. |
| Antigravity, Cursor, FreeHand or another ACP CLI | Installed CLIs → ACP, with the executable and one argument per line | For example, use `agy` with argument `acp`. The installed executable must successfully negotiate ACP. Session listing and resume follow the capabilities it advertises. If the provider requests authentication, choose its sign-in method in chat. Tinyeditor retries the session after the provider confirms authentication. |
| Codex native chat with an OpenAI API key | Installed CLIs → Codex app-server | Save the profile, bind the credential and connect. Tinyeditor starts the installed executable against a separate Codex home for this account and workspace. |
| A model at your own endpoint | API Providers & Models → Add | Choose OpenAI-compatible chat, Anthropic Messages or Gemini GenerateContent. Enter the base URL, model ID and auth method. **Discover models** queries the catalog. **Send test prompt** runs inference on the selected billing account. |

For an API key, choose **Add API Provider**, enter the base URL and model IDs, and save the keychain-backed profile. The host field is masked until you select **Show host**. Credentials opens the masked key field for a new profile. Choose **Store API key**. You can also return to **Credentials** to replace a key later. The base URL is ordinary personal configuration, so keep tokens out of it. The settings file contains a reference. A named process environment variable is also supported for headless launches. Remote credentials require HTTPS. Unauthenticated HTTP uses a loopback IP. For example, an OpenAI-compatible local server can use this personal configuration:

```toml
[agent]
default_profile = "local"

[agent.profiles.local]
kind = "api"
wire = "openai-chat"
base_url = "http://127.0.0.1:11434/v1"
auth = "none"
models = ["your-installed-model"]
default_model = "your-installed-model"
```

In **MCP Servers**, add a stdio executable and its arguments or a Streamable HTTP URL. Test the saved definition, enable it, then select it in the structured profile's MCP server checklist. Use an absolute executable path when approving a managed stdio server. Bind its secret variables in **Credentials**. The agent receives a Tinyeditor connector. The broker delivers the key to its intended executable or HTTP origin. HTTP supports public or bearer-authenticated request/response servers, including SSE responses that finish with the request. OAuth enrollment and long-lived server-initiated streams are unsupported.

### Work with Tiny Agent

A direct API profile runs the built-in Rust agent. OpenAI Chat Completions, Anthropic Messages and Gemini GenerateContent share one tool loop. Attach it to a workspace to use the ten editor operations listed below. Reads see unsaved buffers. Managed edits require a revision from `read`. A managed whole-file write without a revision can only create a new file. The editor asks before mutations, Bash commands and external MCP calls. Web access goes through a configured connector. With no attached workspace or connector, the model can still answer a text question.

For a second opinion, ask Tiny Agent to delegate a specific question. The approval shows the model, task and exact context to share. The child can use a model from the same profile. It receives one question, a short role instruction and no tools. Its answer returns to the requesting conversation. To run two interactive agents, open the first structured chat as an editor, select **Open another chat in Right Panel**, then choose the second profile. Each pane owns its draft, connection and approvals. When the agent advertises model choices, use the model menu in the composer between turns. A Tiny Agent chat remembers its model for the next connection.

In an attached, trusted workspace, Tiny Agent reads the root `AGENTS.md` for each turn. The file must be regular UTF-8 text up to 32 KiB. Its project instructions apply within the user's request and existing permissions. A delegated child receives the exact task and context shown in its approval. To share a relevant project rule, include that rule in the delegated context.

In a trusted workspace, ask for available skills. The agent can page through names and descriptions from the workspace's `.agent/skills`, `.agents/skills` and `skills`, the personal Tinyeditor `skills` directory, and the user's `.agents/skills` and `.codex/skills`. Selecting a qualified ID and approving activation reads its current `SKILL.md`. The reader validates YAML frontmatter and checks the name against its directory. Use `read_skill_file` to request a named reference, script source or asset. Its approval names the skill and relative path. Binary files return base64 byte pages. Discovery and file reads do not execute scripts.

For skills on a configured MCP server, enable that server for the chat profile and ask the agent to list its skills or look up a known descriptor URI. Discovery retrieves manifests only. The approval names the server, operation and arguments. Activation reads the descriptor from that server and checks its raw size, SHA-256 and full frontmatter. Reading each listed supporting file requires another approval and a fresh manifest check. A changed manifest requires a new activation. Dynamic manifests can be inspected. Activation requires a static file list. [Skills over MCP](https://modelcontextprotocol.io/extensions/skills/overview)


Direct chats save completed exchanges, including tool results, in the personal profile's `agent-history` directory. Listing a new-format journal reads its title and workspace. Continuing loads the transcript for the bound workspace and account. Reopening a chat never repeats a tool or a paid prompt. If a worker stops during a turn, reload the chat and check the workspace before repeating that operation. Terminal profiles use their vendor's own history.

The model receives a stable system instruction and deterministic tool declarations. Anthropic Messages marks the stable system prefix for ephemeral caching, including preceding tool definitions when present. OpenAI-compatible and Gemini requests leave prefix reuse to the endpoint. The direct ACP completion exposes optional provider-reported cache usage under `_meta["tinyeditor/cacheUsage"]`. Read and write counts each include the number of responses that supplied that measurement. The chat shows the reported cache-read total after a response and indicates partial coverage. Agent MCP returns the reported read counts and their coverage under `cacheUsage` on a completed prompt. A missing report means unknown.

### Import Pi models

Tinyeditor automatically reads compatible models from `~/.pi/agent/models.json`. If `PI_CODING_AGENT_DIR` is set, it uses `models.json` in that directory. Open **Settings → API Providers & Models → Pi model source…** to choose a different absolute path or a path starting with `~/`, or to turn linking off. Choose **Save model source**. The provider list marks linked profiles **Pi**. Selecting **Use as default profile** saves the selection in Tinyeditor. Edits to the linked file take effect on settings reload. Opening Settings and listing profiles perform no inference.

| Headless command | Effect |
|---|---|
| `tinyeditor --agents pi-source` | Show the active source, linked profiles and any read error. |
| `tinyeditor --agents pi-source set /absolute/path/models.json` | Save a custom file location. Use `pi-source on` to enable a disabled source. |
| `tinyeditor --agents pi-source off` | Disable discovery while retaining the custom path. |
| `tinyeditor --agents pi-source default` | Clear the path override and use normal Pi discovery when enabled. |

Linked profiles can resolve a supported literal API key from Pi for its original provider origin. Named environment references also work when eligible. Tinyeditor writes only its own source preference and defaults. Personal profiles win name collisions. A one-time import creates editable personal profiles and requires separate credential provisioning for literal keys.

In **Settings → API Providers & Models**, browse for Pi's `models.json` or enter its path, including paths starting with `~/`, choose **Preview Pi models**, inspect the host, dialect, model IDs and credential source, then choose **Import profiles**. The headless equivalent is `tinyeditor --agents import-pi /path/to/models.json`. Both paths use the same importer. Existing profiles and the active default are preserved.

The importer handles Pi's `openai-completions`, `anthropic-messages` and `google-generative-ai` entries with explicit endpoints. Model overrides can create separate profiles. A named environment reference can follow a model only within the provider's origin. Bind other credentials in **Credentials**. The import report identifies skipped dialects and configuration that needs attention. Subscription tokens, executable key commands and literal keys stay out of the imported profiles.

### Declare workspace MCP servers

Put MCP definitions in `mcp.json` or `.agent/mcp.json` at the workspace root. Both `mcpServers` and `servers` maps are accepted. The entry in `.agent/mcp.json` takes precedence for the same ID. For example, a project with its own stdio server can declare it like this.

```json
{"mcpServers":{"project-docs":{"command":"node","args":["./tools/docs-server.mjs"]}}}
```

Choose **Settings → MCP Servers → Inspect workspace servers** in a trusted folder, or run `tinyeditor --agents workspace-mcp` in the folder to inspect its declarations. In an attached, trusted Tiny Agent chat, ask for the server by name. The editor shows the command or URL for approval. A successful connection adds its tools to the next model request. Each call has a separate approval. A changed definition requires fresh review. Denying launch leaves the process unstarted. Configure credential-bearing servers under personal **MCP Servers** and **Credentials**. [Personal MCP setup](#connect-from-settings)

### Choose workspace models and review providers

In a structured chat, open the model menu in the composer between turns. A direct API profile offers its configured model IDs. An ACP CLI supplies its own choices when it supports model selection. A terminal profile uses the vendor's picker. The native Codex adapter reads the app-server catalog and respects the configured model allowlist. Catalog membership alone cannot confirm billing-account access.

A workspace can suggest IDs from a personal profile, or declare a new endpoint for review, in either MCP configuration file. These fields are Tinyeditor extensions. For example:

```json
{
  "tinyeditor": {
    "models": {"workspace-team": ["example-model"]},
    "providers": {
      "team": {
        "api": "anthropic-messages",
        "baseUrl": "https://gateway.example/v1",
        "models": [{"id": "example-model"}]
      }
    }
  }
}
```

Open **Settings → API Providers & Models → Review workspace providers…**. Review the host, protocol, credential source and model IDs, then choose **Import reviewed providers**. The new profile is stored in the personal configuration. Reopen the review if the definition changes. Provision the key in **Credentials**, select the saved profile in chat, and open its model menu to see matching **Workspace** suggestions. The headless flow is `tinyeditor --agents preview-workspace-providers`, followed by `tinyeditor --agents import-workspace-providers REVIEW_ID` from the same workspace.

An agent connected to `tinyeditor --agent-mcp PROFILE` can call `agent_session_models` for its loaded chat, then `agent_session_set_model` with `sessionId` and one advertised `model`. The change applies after the provider acknowledges it. The next prompt uses that model and other chats keep their selection. These two calls perform no inference.

### Compact a direct agent chat

In an idle Tiny Agent chat, enter `/compact SUMMARY`. Include completed decisions, open work, relevant file references and any denied operations. The harness can also call `agent_session_compact` with the loaded `sessionId` and a `summary`. The receipt reports the context size in bytes before and after the checkpoint. The operation uses the supplied text and makes zero model calls. Reopening the chat still shows the original conversation. The checkpoint affects subsequent model requests in that chat. The model can request the same operation with its built-in `compact` tool. Vendor-owned chats use the commands advertised by their provider.

When an agent requests `delegate`, the approval identifies the child model, task and excerpt it will receive. The advisory card shows the task and returned answer. The child receives only the approved task and context and has no tools.


### Share a local skill directory over MCP

Configure a stdio server in your MCP client with executable `tinyeditor` and arguments `--share-skills` and the absolute path to a directory of skill bundles. For example, a directory containing `review-code/SKILL.md` publishes `skill://local/review-code/SKILL.md`. This command grants the client read access to the regular files beneath each valid bundle, including scripts and assets. It runs independently of workspace trust and an open editor. The endpoint offers resources only. Keep private files outside the shared bundles.

Use `skills/list` to discover manifests and `skills/get` to refresh one by descriptor URI. Each manifest includes the full frontmatter, file sizes and SHA-256 digests. `resources/list` also exposes these files to ordinary resource browsers. A changed file requires a fresh manifest before `resources/read` returns it. Symlinks are excluded. Each resource can contain up to 8 MiB.

### Headless connections

Run these commands in the intended workspace. Put `--profile NAME` before the operation when using a named editor profile.

| Command | Result |
|---|---|
| `tinyeditor --agents list` | Print profile IDs, model IDs, the default profile and registered MCP servers as JSON. |
| `tinyeditor --agents save-profile ID < profile.json` | Validate and save a JSON profile with the same fields as the TOML profile table. Select it with `tinyeditor --agents use ID`. |
| `tinyeditor --agents save-server ID < server.json` | Save a personal MCP definition through the same writer as Settings. |
| `tinyeditor --agents set-key profile ID` | Read a new key from a private stdin pipe, such as a secret manager's output, and put it in the OS credential store. For MCP use `set-key server ID` or `set-key server-env ID VARIABLE`. |
| `tinyeditor --agent-api ID` | Start the named Tiny API or Codex profile as an ACP stdio agent. Initialize and start or load a session for the current directory. |
| `tinyeditor --agent-mcp ID` | Expose the named Tiny API or Codex profile's chat tools over MCP stdio. |
| `tinyeditor --mcp-server ID` | Open the stdio transport to one enabled personal MCP server. |
| `tinyeditor --headless FOLDER` | Explicitly open a workspace host for editor MCP operations. Use `tinyeditor --mcp` to attach to its tools. |

To give a standalone direct API chat the headless host's workspace tools, launch the host with `TINYEDITOR_HEADLESS_READY=1 tinyeditor --headless FOLDER`. It prints its socket path to stderr. Start `tinyeditor --agent-api ID` in that folder with `TINYEDITOR_SOCKET` set to the printed path. The ACP client handles tool-approval requests. A client that advertises terminal support must also implement the ACP terminal methods to run Bash.

Start `--agent-mcp ID` in the workspace root to describe the profile, create, list or resume a chat, or send and cancel a prompt. Discovery and transcript pagination do not run inference. A prompt can incur provider charges. If a Tinyeditor host is running in the same workspace, direct API chats can use its workspace operations. Approve changes and external calls in the editor. Headless hosts decline those requests. This interface exposes external MCP tools only to the built-in agent and has no ACP terminal. Follow `responsePagination.next` on the same connection before starting another operation that returns a transcript. If a cursor expires, load the saved session to read it again without inference.

## Choose an agent mode (**Agent: Open**)

Configure `[agent]` in `~/.tinyeditor/config.toml` and run **Agent: Open** (`Ctrl+Cmd+I` on macOS, `Ctrl+Alt+I` on Windows and Linux):

```toml
[agent]
mcp = true                      # serve window socket for `tinyeditor --mcp`
command = "claude"              # command started by Agent: Open
protocol = "terminal"           # "terminal" (PTY tab) or "acp" (native right-hand panel)
max_concurrent_builds = 2       # 1..=8 heavy build slots across agent commands
exec_idle_timeout_secs = 120    # >= 5 s stall watchdog for non-PTY commands

[mcp.servers.github]            # optional external MCP servers passed to ACP sessions
command = "npx"
args = ["-y", "@modelcontextprotocol/server-github"]
```

| Mode | How it runs | Best for |
|---|---|---|
| `protocol = "terminal"` (default) | Launches `command` in a persistent PTY tab with `TINYEDITOR_SOCKET` set and opens the **Activity** view beside it. | Interactive CLI agents (`claude`, `codex`, `gemini`, custom shells). |
| `protocol = "acp"` | Speaks Agent Client Protocol v1 over stdio to the native **Agent** panel (streamed Markdown, clickable tool calls, session resume, inline permission prompts, non-PTY `terminal/*` execution) and injects `tinyeditor --mcp` ahead of `[mcp.servers.*]`. | Structured panel chat, background command governance, and multi-session switching. |

## Connect external MCP clients (`tinyeditor --mcp`)

In your project folder, run the command for your installed CLI to register the editor tools. Start Tinyeditor in that workspace before asking the CLI to read a file.

```bash
claude mcp add tinyeditor -- tinyeditor --mcp
codex mcp add tinyeditor -- tinyeditor --mcp
```

How routing works:
- `tinyeditor --mcp` supports legacy `initialize` and July 2026 `server/discover`. A connected host supplies its effective tool list. Before a host is reachable, the proxy can list built-ins and installed plugin metadata.
- Tool calls forward over `~/.tinyeditor/run/` (`0700` Unix socket, or hashed `/tmp` socket on long `$TINYEDITOR_HOME` paths) to the matching active or warm parked workspace (`3 s` connect budget).
- In multi-root workspaces, pass paths as `<root_name>/<relative_path>`; every path is checked against canonical symlink containment inside its root.

## Built-in and plugin MCP tools

| Tool | Read-only | Purpose and key parameters |
|---|---|---|
| `read` | Yes | Reads open unsaved tabs or streams closed disk files in `64 KiB` chunks (`path`, `line`, `limit`), returning `totalLines`, `nextLine`, `unsaved`, and a `<len>:<fnv1a64>` `revision` token. |
| `search` | Yes | Searches workspace roots and unsaved open buffers (`query`, `path`, `regex`, `caseSensitive`, `wholeWord`, `offset`, `limit`); carries `unreadBeyond: true` through the final page whenever hits exceed `5,000`. |
| `edit` | No | Replaces one exact occurrence of `oldText` with `newText` through the editor or confined disk lock; pass `expectedRevision` from `read` to prevent stale overwrites. |
| `write` | No | Creates or replaces a confined workspace file; refuses to overwrite an open tab with unsaved user edits unless `expectedRevision` matches. |
| `context` | Yes | Returns workspace root(s), open tabs, focused tab, selected Git change, restricted-mode flag, and active plugin context/skills. |
| `diagnostics` | Yes | Returns live LSP and plugin diagnostics (`path`, `severity`, `waitForDiagnosticsMs` `0..=5000`, `offset`, `limit`) without spawning a compiler. |
| `lsp` | Yes | Runs `action = "symbols"` (works even with zero LSP servers running) or headless `definition`, `hover`, `references`, and `documentSymbols`. |
| `open` | No | Opens a file at `line` or its Git diff (`diff: true`) in a background tab without stealing keyboard focus. |
| `notify` | No | Posts a toast with `buttons` and waits for the user's choice (`id` or `dismissed`); resolves cleanly even if toast overflow evicts the prompt. |
| `wasm_eval` | Yes | Evaluates a pure WebAssembly module (`wasmBase64` or `wasmPath`, `inputJson`) in a fuel- and memory-bounded sandbox without host imports. |
| `plugin__<id>__<tool>` | Per tool | Invokes enabled plugin tools (`[[agent.tool]]`); non-`read_only` tools are blocked in restricted folders. |

## Edit safety, activity log, and rollback

- **Compare-and-swap (`expectedRevision`):** Always `read` before mutating and pass `expectedRevision` to `edit` or `write`. If the user or another agent edited the buffer meanwhile, the call fails cleanly without touching the file.
- **Per-client changesets and Revert:** Every `edit` and `write` records pre-edit snapshots in the **Activity** panel grouped by agent client, with soft path leases and one-click **Revert** to roll back an agent's changes across open tabs and disk.

## Build throttling (`ExecGovernor`) and CoW sandboxes

- **Headless command governance (`ExecGovernor`):** ACP `terminal/*` commands run outside interactive PTYs with `CI=1`, automatic pager suppression, idle-stall group termination (`exec_idle_timeout_secs`), shared build-slot throttling (`max_concurrent_builds`), and OS background scheduling (`taskpolicy -b` on macOS, `ionice -c 3 nice -n 10` on Linux) for heavy tools (`cargo`, `rustc`, `npm`, `pnpm`, `yarn`, `bun`, `tsc`, `pytest`, `go`, `gradle`, `mvn`, `next`, `vite`, `webpack`).
- **Ephemeral Copy-on-Write sandboxes (`--sandbox`):** Isolate parallel coding agents in up to four detached `git worktree` sandboxes per repository under `~/.tinyeditor/sandboxes/`, with zero-copy CoW clones (`cp -c` on APFS, `cp --reflink=always` on Linux) of `node_modules`, `.venv`, `.pnpm-store`, and `target/`, plus isolated `TMPDIR`, `CARGO_TARGET_DIR`, and `PORT_BASE` (`10100`, `10200`, `10300`, `10400`):

```bash
tinyeditor --sandbox create --name feat-auth
tinyeditor --sandbox list
tinyeditor --sandbox remove feat-auth
```
