# Coding agents (MCP, ACP, and sandboxes)

`tinyeditor` gives coding agents live, revision-checked access to open tabs, multi-root workspaces, language servers, and plugin tools while throttling builds and keeping changesets reversible.

## Connect from Settings

Open **File → Settings** (`~/.tinyeditor/config.toml`; `%USERPROFILE%\.tinyeditor` on Windows; override with `TINYEDITOR_HOME` or `--profile NAME`). Configure **Providers**, **API Providers & Models**, **MCP Servers**, and **Credentials**, then select a profile in the right-hand agent panel (**Open Chat as Editor** moves structured chat into a tab). Saving a profile or browsing history sends zero model requests. Known Claude, Gemini, Cursor, Codex, Google (`agy`) and OpenCode executables show their provider marks; first-party Anthropic, Google, OpenAI, xAI and OpenCode Console API endpoints also show a mark. The **OpenCode Console** API provider is OpenAI Chat at `https://opencode.ai/inference/openai/v1` with a Console key ([OpenCode Zen](https://opencode.ai/docs/zen)).

Composer and transcript controls:
- **Send, queue and interrupt:** Press `Enter` to send and `Shift+Enter` for a newline. `Cmd/Ctrl+Enter` also sends; an open command or file picker consumes plain Enter first. While the agent responds, connects, configures or compacts, the message waits above the composer (up to `32`): click one to edit it, remove it, or **Send now** to stop the response and send it next. When a turn ends normally every waiting message goes as one prompt, joined with blank lines; a slash command (`/compact`, `/fork`, a skill) always goes alone. After **Stop** or an error the queue pauses until **Resume**. Each session keeps its own queue, and a chat that cannot reopen returns it to the draft. **Stop** cancels the active turn; **Copy** / **Copy partial reply** copies Markdown at any point. An idle, empty composer offers **/skills** and **@file**.
- **Attachments and skills:** Click **+** or run **Agent: Add Editor Context to Chat** in an editor, image/PDF viewer (`png`, `jpg`, `webp`, `gif`, `pdf`, `<= 8 MiB`; xAI reads no `gif`, so a `gif` sent to `api.x.ai` is refused with the formats it reads), or diff to stage selections, buffers, or native Vision/PDF blocks. Type **`/`** to search local skills (`.agent/skills`, `.agents/skills`, `skills`, `~/.claude/skills`, `~/.cursor/skills`, `~/.codex/skills`); activation validates YAML frontmatter and asks before loading `SKILL.md` or supporting files.
- **Progress, reasoning, and plans:** Labeled wait indicators track connection, model switch, compaction, and **Waiting for approval** (`TINYEDITOR_REDUCE_MOTION=1` disables motion). Provider-supplied public thinking summaries open by default with **Copy**. **Thinking…** shows its violet wave and elapsed time; once done the row reads **Thought for 12s** (or **Reasoning summary** for a reopened chat). Click the header to collapse or reopen it; the choice persists as new chunks arrive and the turn completes. Click **Show source** on Mermaid diagrams, and a tool card to reveal its **Request** / **Output** and file links. Tool cards show the provider's tool name and any supplied goal or reason from the public request, and distinguish **Pending** from **In progress** when the provider reports those states. Output stays behind its own disclosure; expanded details show the first 12 lines (at most 4 KiB) with **Show all · N lines · size**, which opens the whole text in place and lays out only the rows in view; **Copy** always copies the full received text. Two or more finished calls share an **N tool calls** group, expanded by default with a collapse control; a running or failed call stays on its own, and a failed one opens to show its error. An edit's diff shows in its card with `+N −M` and **Open diff**; a `swarm` call lists its subagents (status, role, mode, last action, rounds, time, tokens) under a summary of their states. Under the transcript, the turn's line gives its time, tokens, requests and subagents, and an amber banner counts down while the agent waits to retry a provider. An interrupted turn reads as an amber banner and an agent error as a red one; token usage lives in the context meter and the turn's line, not in the conversation. A settled turn ends with **N files changed** cards (**View Changes**, **Hunks**, **Revert**) while the agent's edits can still be reviewed. A reply's **Copy** shows under the pointer or keyboard focus (a partial reply keeps it on show); a long message folds after 40 lines with **Show more**. A swarm row opens on the worker's brief and latest calls. Tool cards animate their height when opened or closed; reduced motion snaps directly to the requested state. Tool titles stay still while the running mark animates with a tapered color trail; pending approvals pause that animation. Multi-step plans render pending, active, completed, and **Unfinished** items. The built-in agent states a `goal` with every tool call and a `reason` with the ones that change files, run commands or leave the workspace: the goal names the running call (`Edit file · Cover the flag with a test`) in its card and in the status under the conversation, the reason stands on the approval card after what is asked, marked as the agent's own words, and both open the card's **Request**.
- **Rich replies:** Markdown prose, tables and highlighted code render as text arrives. Incomplete Mermaid fences remain source; a closed supported diagram renders with **Show source** available. Local and inline PNG/JPEG images decode on a worker and can be clicked to enlarge the preview. Remote image references remain explicit links.
- **Shell output:** Execute cards expose their received output through the **Output** disclosure. The Codex bridge forwards command output before completion, shows the public command and directory, and treats a nonzero exit code as failure. Output is kept per call and credentials are redacted even when split between chunks.
- **Sessions and archiving:** Open **Sessions** to search Recent or Archived conversations by title, and the open chat's messages (other chats' messages too when the agent advertises `tinyeditor/sessionSearch`; hits show a snippet). Search snippets are selectable. Right-click a session to **Copy title**, **Rename** it (kept by the agent with `tinyeditor/sessionRename`, otherwise in this window's store) or to **Export** the open chat as Markdown or JSON. Rows show **running**, **waiting for approval** and **queued N** beneath the title without moving the click targets. Switching or creating a chat preserves history visibility and panel width. **Session actions** contains **Fork current session** when supported and export options. **Archive** / **Restore** per workspace, or **Connect** an offline profile. A click that cannot switch chats (a handshake in progress, a split view, a closed session) keeps the list open and says why; a running chat is shown again rather than reconnected. The composer and other text fields take **Cut/Copy/Paste/Select All** from a right-click and the **Edit** menu, through the system clipboard.
- **Notifications:** A chat that finishes a turn, fails or needs an approval while it is not on show tells the notification center; while the window is in the background it tells the system's notifications instead (`[agent] notify_when_unfocused`, on by default; **Settings → Providers → Notify when the window is in the background**). **New Chat** in a connected root-workspace chat keeps the previous agent running on its own connection, including its draft, queue, transcript and pending approvals. Locally open chats appear above history with Running, Ready or Needs your decision status, including providers without history listing. Switching chats does not approve or cancel anything; **Stop** affects the selected chat. Worktree session replacement remains idle-only. Each open chat owns an agent process.
- **Chat tabs:** With two or more chats open in the root workspace, a tab row above the conversation lists them in the order they were opened, sharing the dock's width. Click a tab to show that chat, **×** (or middle-click) to close an idle one and end its agent, **+** for a new chat. A dot marks a chat that is replying or waiting on a decision; such a chat, or one running worktree agents, refuses to close and says why. Closing the chat on show shows its neighbour. The split dock and worktree tabs keep their own navigation.

| Connection | Choose in Settings | How it runs |
|---|---|---|
| Claude Code, Codex, Cursor, or Gemini CLI | Providers → terminal | Runs the vendor CLI in a persistent PTY tab with `TINYEDITOR_SOCKET` and workspace skill servers injected. |
| Antigravity, Cursor, FreeHand, or Gemini ACP (`gemini --acp`) | Providers → ACP | Negotiates ACP v1 over stdio ([Gemini ACP mode](https://geminicli.com/docs/cli/acp-mode/)); supports inline auth, session listing, and resume. |
| Codex native chat with an OpenAI API key | Providers → Codex app-server | Runs the installed executable against an isolated Codex home for the account and workspace. |
| Direct API endpoint | API Providers & Models → Add API Provider (saved to [`models.json`](CONFIGURATION.md#modelsjson-tinyeditors-own-model-catalog)) | Speaks OpenAI Chat Completions, OpenAI Responses, Anthropic Messages, or Gemini GenerateContent. The **OpenAI** provider starts on Responses (`POST /responses`, stateless `store: false`): each tool round's reasoning items, with their `encrypted_content`, go back unchanged, so a reasoning model keeps its reasoning between tool calls; Chat Completions stays for OpenAI-compatible servers (xAI, gateways, local models), and saved Chat profiles keep their dialect. **List models** reads the provider catalog (`GET /models`; on `api.x.ai`, `GET /language-models`, which leaves out image and video models, with `/models` as the fallback). A Gemini finish other than `STOP` says why: a `MAX_TOKENS` answer keeps its text and ends with a cut-off line (its tool calls do not run); `SAFETY`, `RECITATION`, `PROHIBITED_CONTENT`, `BLOCKLIST`, `SPII`, `MALFORMED_FUNCTION_CALL` and `MISSING_THOUGHT_SIGNATURE` end the turn with what stopped it. Remote credentials live in the OS credential store and require HTTPS; unauthenticated HTTP requires a loopback IP. |

API providers live in tinyeditor's own [`~/.tinyeditor/models.json`](CONFIGURATION.md#modelsjson-tinyeditors-own-model-catalog) (Pi's schema; its `apiKey` is `keychain:<ref>` or `env:<NAME>`, never a key). **Move all to models.json** on API Providers & Models moves the `config.toml` API profiles the file can hold, keeping their names and stored keys. The chat profile picker lists `config.toml` profiles first (tag `config`), then one group per provider with its mark and a tag naming its file (`tinyeditor`, `file`, `pi`). `config.toml` API profiles keep working, and one that `models.json` cannot hold (hooks, MCP servers, turn limits, reasoning) stays there. Example `config.toml` API profile:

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
# reasoning = "high"              # optional: low | medium | high | xhigh | max (unset: model default)
# max_output_tokens = 32000       # optional output-token ceiling per request
```

In **MCP Servers**, add a stdio executable (absolute path) or Streamable HTTP URL, bind secrets in **Credentials**, test, and enable it in the profile's checklist.

### Work with Tiny Agent

Direct API profiles run Tiny Agent ([architecture and tool catalog](../crates/tiny-agent/TINY_AGENT.md#direct-agent-tools)):
- **Workspace edits and permissions:** `search` reads files and unsaved tabs; `edit` requires the current `revision` (or creates new files only when `revision` is omitted). The built-in agent always runs as the agent: it edits workspace files without asking, and in a trusted workspace it also runs `bash`, codemods, skills and external MCP calls without asking (an untrusted folder asks first). Guarded paths (dotfiles, `mcp.json`, key files, `guard_glob`), `deny_glob` and plugin tools that write always ask or refuse. There is no permission-mode picker; approvals arrive as cards in the transcript.
- **Delegation, swarms, and A2A coordination:** Enter `/delegate <task>` for a tool-free advisor, `/subagent <task>` for a 1-step warm-KV subagent, `/fork` to branch a session, or **Open another chat in Right Panel** for dual panes. Inside turns, `swarm` runs `1..=4` parallel subagents (`{plan, goals, kpis, references}`, optional profile `model`, in `research`, `context`, or isolated CoW `worktree` mode returning unified diff `patch`es) and `a2a` coordinates peers, inbox mail, and the shared task DAG across worktrees and CLI clients.
- **Instructions, memory, and journals:** Trusted workspaces load root `AGENTS.md` (`<= 32 KiB`) and expose hybrid BM25+vector `memory` with live `path:line` citation checks. Transcripts (including multimodal attachments and streamed reasoning summaries) persist under `~/.tinyeditor/agent-history/` (`0700`/`0600`), compressing completed journals older than 7 days to `.json.gz` when smaller.
- **[Wasm tool hooks](AGENT_HOOKS.md):** Configure pure checks in **Settings → API Providers & Models → profile → Tiny Agent hooks**, using workspace files or installed plugin assets. They run before/after dispatched tools, including swarm workers. External CLI profiles do not use them. Before-hooks can refuse calls; after-hooks add reports without undoing tool effects. Existing permissions still apply.
- **Codemods (`codemod`):** Runs pure `wasmi` modules (`memory`, `alloc`, `eval`) in-process, or Python/Node JSON transforms in platform-specific OS/container sandboxes. See [the exact isolation boundaries](isolation.md), including the macOS read-access limitation.
- **Context meter.** The composer shows the last model request’s input against its reported context window. A new API chat starts at `0 / max` when the selected model in a linked `models.json` declares a positive `contextWindow`. With usage and an unknown limit, the meter shows the number used. Hover for exact occupancy, input, output and available cache counters. A CLI reporting only conversation totals exposes those in the turn footer. Subsequent totals are compared with the previous turn in that conversation. CLI sign-in sessions omit per-token cost.
- **Prompt cache and budgets:** `short`, `hybrid`, or `long` cache tiers, plus optional per-profile `max_turn_input_tokens` and `max_turn_requests` circuit breakers. Per-profile `reasoning` and `max_output_tokens` map to each dialect's own fields ([mapping](CONFIGURATION.md#agentprofilesid)). Images, PDF, and audio travel on the prompt and on tool results. The turn reports input, output, reasoning, 1h/5m cache writes, rate limits, and latency. The tier table is in [Tiny Agent](../crates/tiny-agent/TINY_AGENT.md).
- **Compaction and spillover:** Tool outputs above `48 KiB` spill to `.octocode/tmp/tool-outputs/` (`0600`) with `headPreview`/`tailPreview` and `search(action="read")` continuations. Enter `/compact SUMMARY` (or call `agent_session_compact`) to checkpoint context bytes manually; sent during a turn, it runs when the turn ends. When a turn exceeds `75%` of the model's context window (a Gemini model's `inputTokenLimit` from its catalog row; otherwise `1M` for Gemini and `200k` for other models), the next request or tool result cannot fit, or the provider refuses the context size, Tiny Agent checkpoints earlier history, prunes stale tool rounds and continues the same turn, keeping full history readable through `agent_session_load`. A failed turn leaves a reply naming the error.

### Import Pi models and declare workspace servers

Tinyeditor links compatible models from `~/.pi/agent/models.json` (or `$PI_CODING_AGENT_DIR/models.json`), after its own `~/.tinyeditor/models.json`: a provider ID both declare is taken from tinyeditor's file and listed as shadowed. Manage discovery or run a one-time import in **Settings → API Providers & Models** or from the CLI:

| Headless command | Effect |
|---|---|
| `tinyeditor --agents pi-source [on\|off\|default\|set /abs/models.json]` | Inspect, toggle, reset, or set the linked Pi model file. |
| `tinyeditor --agents import-pi /path/to/models.json` | Import `openai-completions`, `openai-responses`, `anthropic-messages`, and `google-generative-ai` profiles (secrets excluded). |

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

### Retrieve plans and tool artifacts

Use `plan` with `action: get` to recover the saved chat plan after restart. Chat plan steps can link repository shared tasks through `taskRef`; shared owners/dependencies remain in A2A. Saved chats display plan progress, and Home displays the current chat's plan. Pending work stays pending when a turn ends. `search(action: context)` → `tasks` lists runnable commands, not this plan.

OCR returns immutable paged snapshots: follow its complete `next` arguments. The card shows the source image path, recognition engine/language and returned line range. Reusable codemods have explicit list/inspect/save/run operations and digest checks. See [tool contracts](../crates/tiny-agent/TINY_AGENT.md#scoped-workers-saved-plans-and-reusable-transforms) and the [workflow skill](../skills/editor-tools/SKILL.md).

## Choose an agent mode (**Agent: Open**)

Configure `[agent]` in `~/.tinyeditor/config.toml` and run **Agent: Open** (`Ctrl+Cmd+I` on macOS, `Ctrl+Alt+I` on Windows and Linux):

```toml
[agent]
mcp = true                      # serve window socket for `tinyeditor --mcp`
command = "claude"              # command started by Agent: Open
protocol = "terminal"           # "terminal" (PTY tab) or "acp" (native right-hand panel)
max_concurrent_builds = 2       # 1..=8 heavy build slots across agent commands
exec_idle_timeout_secs = 120    # >= 5 s stall watchdog for non-PTY commands
notify_when_unfocused = true    # system notification when a chat finishes, fails or needs approval while the window is in the background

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
| `lsp` | Yes | Runs `action = "symbols"` (works without a running server) or headless `definition`, `typeDefinition`, `implementation`, `declaration`, `hover`, `references`, `documentSymbols`, `inlayHints`, and `diagnostics`. Read-only refactoring previews: `rename(path,line,column,newName)`, `formatting(path,tabSize,insertSpaces)`, `codeActions(path,line,column)`. Positions are 1-based UTF-16; previews never apply edits. |
| `open` | No | Opens a file at `line` or its Git diff (`diff: true`) in a background tab without stealing focus. |
| `ask` | Yes | Asks an unresolved multiple-choice decision (`question`, `title`, `options`) and returns the chosen option, custom reply, or `cancelled`. |
| `wasm_eval` | Yes | Evaluates a zero-import WebAssembly module (`oneOf`: `wasmBase64` XOR `wasmPath`, `inputJson`; optional `pluginId` selects an installed package asset) in a `200M`-fuel, `64 MiB` sandbox. |
| `ocr` | Yes | macOS and Windows 10+ only (absent from `tools/list` elsewhere, or on Windows without an OCR language): returns the text lines in a workspace image (`path`, optional `languages`, `offset`, `limit`) as `{text, confidence, box}` recognized by the OS (Apple Vision, `Windows.Media.Ocr`) in a separate worker process, inside `<untrusted_content level="untrusted" source="ocr content">`. Allowed in restricted folders. |
| `a2a` | No | Coordinates repo-shared peers, structured messages (`request` requires `goals`+`kpis`), `inbox`, `reply`, and persistent task DAGs across main checkouts and CoW worktrees. |
| `plugin__<id>__<tool>` | Per tool | Invokes enabled plugin tools (`[[agent.tool]]`); non-`read_only` tools are blocked in restricted folders. |

### Refactoring previews

Use `lsp` to preview a rename, formatting, or text-edit code action. Inspect the returned `changes` and read the affected files before applying edits with `expectedRevision`. A preview does not reserve revisions: verify its ranges against current text. Code actions expose text edits only; commands, resolve-only actions and file create/rename/delete operations are unsupported.

ACP connections reject unsupported protocol versions. Image, audio and embedded-resource prompts require the agent's advertised capabilities; PDF `document` blocks require the `tinyeditor/document` prompt capability extension. Unsupported attachments remain unsent with an explanation.

## Edit safety, build throttling (`ExecGovernor`), and CoW sandboxes

- **CAS revisions and Revert:** Pass `expectedRevision` from `read` to `edit` and `write`. Every mutation records pre-edit snapshots (`<= 256 KiB` inline, larger spilled to `0600` files) and `60 s` path leases in **Activity**, with one-click **Revert** per agent client.
- **`ExecGovernor`:** Runs ACP `terminal/*` commands with `CI=1`, idle-stall group termination (`exec_idle_timeout_secs`), a window-wide `BuildSemaphore` (`max_concurrent_builds` shared across active, warm, and worktree slots), and background QoS (`taskpolicy -b` on macOS, `ionice`/`nice` on Linux) for heavy build tools (`cargo`, `rustc`, `npm`, `pnpm`, `yarn`, `bun`, `tsc`, `pytest`, `go`, `gradle`, `mvn`, `next`, `vite`, `webpack`).
- **Copy-on-Write sandboxes (`--sandbox`):** Creates up to four isolated `git worktree` sandboxes per repository under `~/.tinyeditor/sandboxes/` with zero-copy CoW clones (`cp -c` on APFS, `cp --reflink=always` on Linux) of `node_modules`, `.venv`, `.pnpm-store`, and `target/`, plus isolated `TMPDIR`, `CARGO_TARGET_DIR`, and `PORT_BASE`:

```bash
tinyeditor --sandbox create --name feat-auth
tinyeditor --sandbox list
tinyeditor --sandbox remove feat-auth
```


## External CLI AI chat

The right panel has one switch at its top: **Tiny Agent | CLI**. **Tiny Agent** is tinyeditor's own harness: it calls a model API with an API profile's key (or drives an ACP/Codex profile) and owns its tools, approvals and transcript. **CLI** runs an installed agent CLI headless in the workspace; the CLI owns its login, tools and conversation. Switching sides leaves the other side's sessions running. **Sessions** (the list button in the same row) shows every chat of every kind in one list, over either side: **Open** first (headless CLI sessions, the Tiny Agent chat on show, its other open chats and other profiles' live chats; what needs your decision first, then what runs, then the rest), then **Recent** (this folder's saved CLI conversations, newest first, and a link to the profile's own chat history), then **Archived** (folded). Each row shows the provider's mark, the first prompt as its title, a kind tag (CLI, API, ACP, Codex), the CLI or profile, its status (Running, Thinking…, Needs your decision, Ready, Failed) and its age. Click a row to show it (the switch follows); its arrow archives or restores it; its menu offers **Close tab**, **Archive** and, for an archived conversation, **Delete permanently**. **+** in the list starts a session on any installed CLI or any API/ACP profile; nothing that runs is stopped by opening or starting another. The filter matches title, CLI or profile, and kind. The top-right speech bubble and `Cmd+L` (`Ctrl+L` elsewhere) open the CLI side. Opening it or its provider menu discovers executables on PATH and common local installation paths in a worker. Refresh rescans; missing CLIs are disabled. Installed does not mean authenticated.

Saved CLI conversations belong to their workspace folder. Reopening one restores the retained prompts and replies and the vendor's resume ID. The local store keeps up to 200 conversations across workspaces and up to 256 KiB per entry. Older turns drop first, and a long prompt or reply ends in an ellipsis. Raw CLI events and stderr stay out of history. If no history store is available, an archive attempt keeps the conversation open.

Claude (`claude`), Cursor (`cursor-agent`), Google Antigravity (`agy`), Codex (`codex`) and OpenCode (`opencode`) run directly in headless JSON mode in the trusted workspace. Google's CLI here is Antigravity; the Gemini CLI is not offered, since Antigravity replaces it. Every finished CLI turn saves its conversation (prompts, replies, how each turn ended, the CLI's resume id, the folder it ran in; never its credential, usage or stderr) to the `cli_history` table of `state.redb` from a writer thread: at most 200 conversations per store (the oldest unarchived go first), 256 KiB per conversation (its oldest turns go first) and 64 KiB per prompt or reply. A closed, evicted or restarted CLI session is a **Recent** row; opening it brings back its turns and resumes the CLI's conversation on the next send. Up to 8 CLI sessions are open at once, one tab each (an idle one makes room for a new one and stays in Recent); each keeps its own CLI, draft, turns, process and resume ID, so a Claude session and a Codex session run side by side. **+** opens a new session on any installed CLI; a session's CLI can change only while it is empty. A top-bar CLI icon shows that CLI's latest session. Enter or Cmd/Ctrl+Enter sends, Shift+Enter breaks the line, and **Stop** (or Escape while the composer is focused) terminates the turn's process group. Enter and Escape remain with an active input-method composition. A headless CLI streams no reasoning, so while a turn runs the panel shows what it can: **Thinking…** until the CLI answers, **Working · <step>…** when it reports a tool, command or edit, then **Responding…** while the reply streams, with the seconds elapsed. A finished turn shows how it ended (failed, stopped), its time and step count. Each turn's footer also shows the tokens the CLI reported (input with its cached part, output), its cost estimate when it runs on an API key, and which credential it used (**plan sign-in** or **API key**). OpenCode reports each model step; the footer adds them up. Its allowed actions follow `[cli_chat] access` (below).

**Accounts.** Open **Settings → Providers**. Each vendor card shows the CLI path and version when available. **Set up … API** opens the API profile for that vendor, or a new catalog entry with its endpoint and protocol filled in. For an installed CLI, the card includes **Show in the agent panel** (off hides it from the panel and the top bar), and what it runs on. **Subscription sign-in** (the default) passes no API key, so a plan is never billed per token by mistake; **Sign in…** opens a terminal tab running the vendor's own command, and the CLI keeps what it gets in its own store; tinyeditor never reads it. Each row shows **Signed in · <account> (<plan>)**, **Signed out**, or, when the status command is missing or prints something unrecognized, **Sign in from a terminal: `<command>`**. The state comes from the vendor's own status command, run off the UI thread with the environment a subscription launch gets, stdin closed and a 15 s bound, after each lookup (page open, Refresh) and, once a sign-in or sign-out ran from the page, whenever the window or the page comes back into view. Only the state, account label and plan are taken from its output; nothing is logged. **Sign out** (shown unless signed out) runs the vendor's sign-out in a terminal tab. **API key** passes one key under the variable that CLI reads; **Store key** keeps it in the OS keychain (`[cli_chat.keys]` holds only its reference), and without a stored key the environment's is used:

| CLI | Sign in… runs | State read from | Sign out runs | API key reaches it as |
|---|---|---|---|---|
| Claude | `claude auth login` | `claude auth status --json` (`loggedIn`, `email`, `subscriptionType`) | `claude auth logout` | `ANTHROPIC_API_KEY` (Claude's `-p` prefers it over a sign-in whenever set: [authentication precedence](https://code.claude.com/docs/en/authentication#authentication-precedence)) |
| Codex | `codex login` | `codex login status` (`Logged in using ChatGPT`; a masked key is never read) | `codex logout` | `CODEX_API_KEY` (from a stored key, `CODEX_API_KEY` or `OPENAI_API_KEY`; `exec` reads only `CODEX_API_KEY`) |
| Cursor | `cursor-agent login` | `cursor-agent status --format json` (`isAuthenticated`, `userInfo.email`) | `cursor-agent logout` | `CURSOR_API_KEY` |
| Antigravity | `agy login` | `agy login --status` (exit code, `Signed in as <account> (<method>)`) | `agy logout` | `GEMINI_API_KEY`, with `--settings '{"modelProvider":"gemini"}'` |
| OpenCode | `opencode auth login` | `opencode auth list --format json --standalone` (integration names) | `opencode auth logout` | `OPENCODE_API_KEY` (stored), plus any of `OPENCODE_API_KEY`, `ANTHROPIC_API_KEY`, `OPENAI_API_KEY`, `GEMINI_API_KEY` set in the environment |

Claude and Codex receive per-launch editor and workspace-skills MCP overrides. Cursor receives a temporary plugin containing those servers. Antigravity uses its existing `.agents/mcp_config.json`/global MCP configuration because its installed CLI has no documented per-launch MCP override. OpenCode runs `opencode run --format json --standalone` with the prompt on standard input and gets its MCP servers (and, under `edit`, its edit permission) through `OPENCODE_CONFIG_CONTENT`, which a standalone server reads without touching your OpenCode files. Existing vendor skills and settings load through the vendor's normal workspace discovery. Personal and project configuration files are not rewritten.

Scroll back to read older CLI output without new chunks moving your position. Click **Follow latest** to return to the newest output.

Each turn's **Execution details** retains tool events, diagnostics and other JSON events. A failed turn shows the CLI's own reason: Claude's `errors`, Codex's `turn.failed`, Antigravity's non-`SUCCESS` status, or the last stderr line when the CLI says nothing else (Cursor's sign-in). Codex's unmarked `error` lines are retries it recovers from, so they do not fail a turn. Tools Claude's permission settings refused are listed after the turn.

Checked on 10 Dec 2026 against claude 2.1.332, codex-cli 0.167.1 (source tag `rust-v0.167.1`), cursor-agent 2026.06.26, and agy 1.5.28: argv, session ids, streamed text, tool names, resume and failures. Claude, Codex and Antigravity ran live turns including resume, and each ran a shell command under `full` access; Claude also called tinyeditor's own `read` tool from the app. Cursor accepts its flags and needs a fresh `cursor-agent login`. OpenCode 2.5.1 ran a two-turn session through tinyeditor's launcher: a `read` tool call, `--session` resume, and per-step tokens. A CLI that stops to ask a yes/no question (a sign-in consent, say) cannot be answered headless: the turn ends at once with that question as its reason instead of waiting. A CLI's allowed actions are set in **Settings → Providers** and saved as `[cli_chat]` in `config.toml`:

```toml
[cli_chat]
access = "full"      # "full" (default) · "edit" · "own"
mcp_servers = true   # also give CLIs the enabled servers of [mcp.servers]
[cli_chat.args]
claude = ["--model", "opus"]   # extra arguments per CLI, before tinyeditor's own
```

A headless CLI has no one to ask, so requests that need an answer are refused; the access level declares its allowed actions:

| Access | Claude | Codex | Cursor | Antigravity |
|---|---|---|---|---|
| `full`: edit, run commands, every tool | `--permission-mode bypassPermissions` | `--sandbox danger-full-access` | `--force --approve-mcps` | `--dangerously-skip-permissions` |
| `edit`: edit files, tinyeditor's tools | `--permission-mode acceptEdits --allowedTools mcp__<each launch server>` | `--sandbox workspace-write` | `--approve-mcps` | `--mode accept-edits` |
| `own` | nothing added | nothing added | nothing added | nothing added |

OpenCode: `full` adds `--auto`; `edit` grants `"permission": {"edit": "allow"}` in its launch config; `own` adds nothing.

Your MCP servers reach a CLI the way they reach Tiny Agent, through `tinyeditor --mcp-server <id>`, which reads their credentials itself: no key is written to a CLI's command line or settings.

References: [Claude CLI](https://code.claude.com/docs/en/cli-reference), [Antigravity headless](https://antigravity.google/docs/cli/headless/), [Antigravity MCP](https://antigravity.google/docs/mcp/). Cursor flags were checked against the installed `cursor-agent --help`; the public Cursor documentation redirects to a different product.

See [Configuration](CONFIGURATION.md) for personal settings, stack profiles, agent connections, MCP grants and plugin settings.
