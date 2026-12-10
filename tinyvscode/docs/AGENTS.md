# Coding agents (MCP, ACP, and sandboxes)

`tinyeditor` gives coding agents live, revision-checked access to open tabs, multi-root workspaces, language servers, and plugin tools while throttling builds and keeping changesets reversible.

## Connect from Settings

Open **File → Settings** (`~/.tinyeditor/config.toml`; `%USERPROFILE%\.tinyeditor` on Windows; override with `TINYEDITOR_HOME` or `--profile NAME`). Configure **Installed CLIs**, **API Providers & Models**, **MCP Servers**, and **Credentials**, then select a profile in the right-hand agent panel (**Open Chat as Editor** moves structured chat into a tab). Saving a profile or browsing history sends zero model requests.

Composer and transcript controls:
- **Send, queue and interrupt:** Press `Enter` for a newline and `Cmd/Ctrl+Enter` to send, in every state. While the agent responds, connects, configures or compacts, the message waits above the composer (up to `32`): click one to edit it, remove it, or **Send now** to stop the response and send it next. When a turn ends normally every waiting message goes as one prompt, joined with blank lines; a slash command (`/compact`, `/fork`, a skill) always goes alone. After **Stop** or an error the queue pauses until **Resume**. Each session keeps its own queue, and a chat that cannot reopen returns it to the draft. **Stop** cancels the active turn; **Copy** / **Copy partial reply** copies Markdown at any point. An idle, empty composer offers **/skills** and **@file**.
- **Attachments and skills:** Click **+** or press `Cmd/Ctrl+L` in an editor, image/PDF viewer (`png`, `jpg`, `webp`, `gif`, `pdf`, `<= 8 MiB`), or diff to stage selections, buffers, or native Vision/PDF blocks. Type **`/`** to search local skills (`.agent/skills`, `.agents/skills`, `skills`, `~/.claude/skills`, `~/.cursor/skills`, `~/.codex/skills`); activation validates YAML frontmatter and asks before loading `SKILL.md` or supporting files.
- **Progress, reasoning, and plans:** Labeled wait indicators track connection, model switch, compaction, and **Waiting for approval** (`TINYEDITOR_REDUCE_MOTION=1` disables motion). Click **Thinking…** / **Reasoning summary** to inspect public reasoning, **Show source** on Mermaid diagrams, and **Request** / **Output** on tool cards. Collapsed output shows a short **Latest output** tail; expanded details retain the full received text and a **Copy** action. Tool titles stay still while the running mark animates; pending approvals pause that animation. Multi-step plans render pending, active, completed, and **Unfinished** items. The built-in agent states a `goal` with every tool call and a `reason` with the ones that change files, run commands or leave the workspace: the goal names the running call (`Edit file · Cover the flag with a test`) in its card and in the status under the conversation, the reason stands on the approval card after what is asked, marked as the agent's own words, and both open the card's **Request**.
- **Sessions and archiving:** Open **Sessions** to search Recent or Archived conversations, **Archive** / **Restore** per workspace, or **Connect** an offline profile. **New Chat** in a connected root-workspace chat keeps the previous agent running on its own connection, including its draft, queue, transcript and pending approvals. Locally open chats appear above history with Running, Ready or Needs your decision status, including providers without history listing. Switching chats does not approve or cancel anything; **Stop** affects the selected chat. Worktree session replacement remains idle-only. Each open chat owns an agent process.

| Connection | Choose in Settings | How it runs |
|---|---|---|
| Claude Code, Codex, Cursor, or Gemini CLI | Installed CLIs → terminal | Runs the vendor CLI in a persistent PTY tab with `TINYEDITOR_SOCKET` and workspace skill servers injected. |
| Antigravity, Cursor, FreeHand, or Gemini ACP (`gemini --acp`) | Installed CLIs → ACP | Negotiates ACP v1 over stdio ([Gemini ACP mode](https://geminicli.com/docs/cli/acp-mode/)); supports inline auth, session listing, and resume. |
| Codex native chat with an OpenAI API key | Installed CLIs → Codex app-server | Runs the installed executable against an isolated Codex home for the account and workspace. |
| Direct API endpoint | API Providers & Models → Add | Speaks OpenAI Chat, Anthropic Messages, or Gemini GenerateContent. Remote credentials live in the OS credential store and require HTTPS; unauthenticated HTTP requires a loopback IP. |

Example local loopback API profile (`~/.tinyeditor/config.toml`):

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
# max_turn_input_tokens = 250000  # optional per-turn input-token circuit breaker
# max_turn_requests = 24          # optional per-turn model-request cap (1..=64)
```

In **MCP Servers**, add a stdio executable (absolute path) or Streamable HTTP URL, bind secrets in **Credentials**, test, and enable it in the profile's checklist.

### Work with Tiny Agent

Direct API profiles run Tiny Agent ([architecture and tool catalog](../crates/tiny-agent/TINY_AGENT.md#direct-agent-tools)):
- **Workspace edits and permissions:** `search` reads files and unsaved tabs; `edit` requires the current `revision` (or creates new files only when `revision` is omitted). The built-in agent always runs as the agent: it edits workspace files without asking, while guarded paths (dotfiles, `mcp.json`, key files, `guard_glob`), `bash`, skills, codemods and external MCP calls ask first. There is no permission-mode picker; approvals arrive as cards in the transcript.
- **Delegation, swarms, and A2A coordination:** Enter `/delegate <task>` for a tool-free advisor, `/subagent <task>` for a 1-step warm-KV subagent, `/fork` to branch a session, or **Open another chat in Right Panel** for dual panes. Inside turns, `swarm` runs `1..=4` parallel subagents (`{plan, goals, kpis, references}`, optional profile `model`, in `research`, `context`, or isolated CoW `worktree` mode returning unified diff `patch`es) and `a2a` coordinates peers, inbox mail, and the shared task DAG across worktrees and CLI clients.
- **Instructions, memory, and journals:** Trusted workspaces load root `AGENTS.md` (`<= 32 KiB`) and expose hybrid BM25+vector `memory` with live `path:line` citation checks. Transcripts (including multimodal attachments and streamed reasoning summaries) persist under `~/.tinyeditor/agent-history/` (`0700`/`0600`), compressing completed journals older than 7 days to `.json.gz` when smaller.
- **Codemods (`codemod`):** Runs pure `wasmi` modules (`memory`, `alloc`, `eval`) in-process, or Python/Node JSON transforms inside unprivileged read-only Docker containers (`python:3.13-slim-bookworm`, `node:22-bookworm-slim`) with networking disabled and zero workspace mounts.
- **Prompt cache and budgets:** `short`, `hybrid`, or `long` cache tiers, plus optional per-profile `max_turn_input_tokens` and `max_turn_requests` circuit breakers. Images, PDF, and audio travel on the prompt and on tool results. The turn reports input, output, reasoning, 1h/5m cache writes, rate limits, and latency. The tier table is in [Tiny Agent](../crates/tiny-agent/TINY_AGENT.md).
- **Compaction and spillover:** Tool outputs above `48 KiB` spill to `.octocode/tmp/tool-outputs/` (`0600`) with `headPreview`/`tailPreview` and `search(action="read")` continuations. Enter `/compact SUMMARY` (or call `agent_session_compact`) to checkpoint context bytes manually; sent during a turn, it runs when the turn ends. When a turn exceeds `75%` of the model's context window, the next request or tool result cannot fit, or the provider refuses the context size, Tiny Agent checkpoints earlier history, prunes stale tool rounds and continues the same turn, keeping full history readable through `agent_session_load`. A failed turn leaves a reply naming the error.

### Import Pi models and declare workspace servers

Tinyeditor links compatible models from `~/.pi/agent/models.json` (or `$PI_CODING_AGENT_DIR/models.json`). Manage discovery or run a one-time import in **Settings → API Providers & Models** or from the CLI:

| Headless command | Effect |
|---|---|
| `tinyeditor --agents pi-source [on\|off\|default\|set /abs/models.json]` | Inspect, toggle, reset, or set the linked Pi model file. |
| `tinyeditor --agents import-pi /path/to/models.json` | Import `openai-completions`, `anthropic-messages`, and `google-generative-ai` profiles (secrets excluded). |

Declare workspace MCP servers and optional model/provider suggestions in `mcp.json` or `.agent/mcp.json` (`.agent/mcp.json` wins collisions):

```json
{
  "mcpServers": { "project-docs": { "command": "node", "args": ["./tools/docs-server.mjs"] } },
  "tinyeditor": {
    "models": { "workspace-team": ["example-model"] },
    "providers": {
      "team": { "api": "anthropic-messages", "baseUrl": "https://gateway.example/v1", "models": [{ "id": "example-model" }] }
    }
  }
}
```

Inspect or import reviewed declarations in **Settings** or with `tinyeditor --agents workspace-mcp`, `preview-workspace-providers`, and `import-workspace-providers REVIEW_ID`.

### Share skills and run headless agent commands

Publish a folder of skill bundles as read-only MCP `skill://local/<id>/SKILL.md` resources (`<= 8 MiB` per file, symlinks excluded, SHA-256 verified; [Skills over MCP](https://modelcontextprotocol.io/extensions/skills/overview)) with `tinyeditor --share-skills /abs/skills`.

| Command | Result |
|---|---|
| `tinyeditor --agents list` | Print profiles, models, default profile, and MCP servers as JSON. |
| `tinyeditor --agents save-profile ID < profile.json` | Validate and save a profile (`tinyeditor --agents use ID` sets default). |
| `tinyeditor --agents save-server ID < server.json` | Validate and save a personal MCP server definition. |
| `tinyeditor --agents set-key profile\|server\|server-env ID [VAR]` | Store a secret from stdin into the OS credential store. |
| `tinyeditor --agent-api ID` | Serve the named API or Codex profile over ACP v1 stdio (`TINYEDITOR_SOCKET` attaches workspace tools). |
| `tinyeditor --agent-mcp ID` | Expose the profile's session/prompt/model/compaction tools over MCP stdio. |
| `tinyeditor --mcp-server ID` | Connect stdio to one enabled personal MCP server. |
| `tinyeditor --headless FOLDER` | Serve workspace MCP, LSP, and `v1` plugin tools without a GUI window (`TINYEDITOR_HEADLESS_READY=1` prints socket path). |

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
| `protocol = "terminal"` (default) | Starts `command` in a persistent PTY tab with `TINYEDITOR_SOCKET` set beside **Activity**. | Interactive CLI agents (`claude`, `codex`, `gemini`, custom shells). |
| `protocol = "acp"` | Connects over ACP v1 stdio to the native **Agent** panel and injects `tinyeditor --mcp` ahead of `[mcp.servers.*]`. | Structured panel chat, inline approvals, and multi-session switching. |

## Connect external MCP clients (`tinyeditor --mcp`)

```bash
claude mcp add tinyeditor -- tinyeditor --mcp
codex mcp add tinyeditor -- tinyeditor --mcp
```

`tinyeditor --mcp` answers `initialize` and `server/discover` immediately and forwards tool calls over `~/.tinyeditor/run/` (`0700` socket, `3 s` connect budget) to the matching active, warm parked, or `--headless` workspace. Multi-root paths use `<root_name>/<relative_path>`.

## Built-in and plugin MCP tools

| Tool | Read-only | Purpose and key parameters |
|---|---|---|
| `read` | Yes | Reads open unsaved tabs or streams closed disk files in `64 KiB` chunks (`path`, `line`, `limit`), returning `totalLines`, `nextLine`, `unsaved`, and a `<len>:<fnv1a64>` `revision` token. |
| `search` | Yes | Searches workspace roots and unsaved buffers (`text`, `path`, `regex`, `matchCase`, `wholeWord`, `offset`, `limit`); sets `unreadBeyond: true` past `5,000` hits. |
| `edit` | No | Replaces one exact occurrence of `oldText` with `newText`; pass `expectedRevision` from `read` to prevent stale overwrites. |
| `write` | No | Writes a confined workspace file; refuses to overwrite dirty tabs unless `expectedRevision` matches. |
| `context` | Yes | Returns workspace roots, open/active tabs, selected Git change, restricted flag, terminals, and active plugin context. |
| `diagnostics` | Yes | Returns live LSP and plugin diagnostics (`path`, `severity`, `waitForDiagnosticsMs` `0..=5000`, `offset`, `limit`). |
| `debug` | Mixed | Workspace debugger: `status`, `start`, breakpoints, stack/scopes/variables, output, stepping and stop; controls require current session/state IDs. [Debugger guide](DEBUGGING.md). |
| `lsp` | Yes | Runs `action = "symbols"` (works without a running server) or headless `definition`, `typeDefinition`, `implementation`, `declaration`, `hover`, `references`, `documentSymbols`, `inlayHints`, and `diagnostics`. |
| `open` | No | Opens a file at `line` or its Git diff (`diff: true`) in a background tab without stealing focus. |
| `ask` | Yes | Asks an unresolved multiple-choice decision (`question`, `title`, `options`) and returns the chosen option, custom reply, or `cancelled`. |
| `wasm_eval` | Yes | Evaluates a zero-import WebAssembly module (`oneOf`: `wasmBase64` XOR `wasmPath`, `inputJson`) in a `200M`-fuel, `64 MiB` sandbox. |
| `a2a` | No | Coordinates repo-shared peers, structured messages (`request` requires `goals`+`kpis`), `inbox`, `reply`, and persistent task DAGs across main checkouts and CoW worktrees. |
| `plugin__<id>__<tool>` | Per tool | Invokes enabled plugin tools (`[[agent.tool]]`); non-`read_only` tools are blocked in restricted folders. |

## Edit safety, build throttling (`ExecGovernor`), and CoW sandboxes

- **CAS revisions and Revert:** Pass `expectedRevision` from `read` to `edit` and `write`. Every mutation records pre-edit snapshots (`<= 256 KiB` inline, larger spilled to `0600` files) and `60 s` path leases in **Activity**, with one-click **Revert** per agent client.
- **`ExecGovernor`:** Runs ACP `terminal/*` commands with `CI=1`, idle-stall group termination (`exec_idle_timeout_secs`), a window-wide `BuildSemaphore` (`max_concurrent_builds` shared across active, warm, and worktree slots), and background QoS (`taskpolicy -b` on macOS, `ionice`/`nice` on Linux) for heavy build tools (`cargo`, `rustc`, `npm`, `pnpm`, `yarn`, `bun`, `tsc`, `pytest`, `go`, `gradle`, `mvn`, `next`, `vite`, `webpack`).
- **Copy-on-Write sandboxes (`--sandbox`):** Creates up to four isolated `git worktree` sandboxes per repository under `~/.tinyeditor/sandboxes/` with zero-copy CoW clones (`cp -c` on APFS, `cp --reflink=always` on Linux) of `node_modules`, `.venv`, `.pnpm-store`, and `target/`, plus isolated `TMPDIR`, `CARGO_TARGET_DIR`, and `PORT_BASE`:

```bash
tinyeditor --sandbox create --name feat-auth
tinyeditor --sandbox list
tinyeditor --sandbox remove feat-auth
```
