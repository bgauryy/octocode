# Coding agents (MCP, ACP, and sandboxes)

`tinyeditor` gives coding agents live, revision-checked access to open tabs, multi-root workspaces, language servers, and plugin tools while keeping builds throttled and changesets reversible.

## Connect from Settings

Open **File → Settings**. The left menu has **Installed CLIs**, **API Providers & Models**, **MCP Servers** and **Credentials**. Select a profile in the right-hand agent panel to switch chats. **Open Chat as Editor** moves a structured chat into an editor tab and preserves the draft and connection. Terminal profiles open the vendor CLI in a PTY tab. Saving a profile or opening its history sends no model request.

The chat tab shows the conversation title. Press Enter for a new line and Cmd+Enter (Ctrl+Enter on Windows and Linux) to send. **Stop** interrupts the active response. **Copy** beneath a reply copies its Markdown. In a main workspace chat, the **+** inside the composer inserts a reference to an open file. You can edit the reference before sending. In an empty chat, a suggested question opens as a draft.

Open **Sessions** in a structured chat to search the active provider’s history, start a new session or return to a previous conversation. A wide editor shows the list beside the conversation. A narrow dock opens the list in place and returns to the conversation on selection. **Archive** hides a session from Recent for this profile and workspace. Open **Archived → Restore** to put it back. Archiving keeps the provider transcript. **Connect** starts a selected profile that is currently offline.

| Connection | Choose in Settings | How it runs |
|---|---|---|
| Claude Code or Codex subscription | Installed CLIs → terminal, with the vendor executable | Use the vendor's interactive sign-in and terminal. Reopen the profile to return to its terminal. |
| Antigravity, Cursor, FreeHand or another ACP CLI | Installed CLIs → ACP, with the executable and one argument per line | For example, use `agy` with argument `acp`. The installed executable must successfully negotiate ACP. Session listing and resume follow the capabilities it advertises. If the provider requests authentication, choose its sign-in method in chat. Tinyeditor retries the session after the provider confirms authentication. |
| Codex native chat with an OpenAI API key | Installed CLIs → Codex app-server | Save the profile, bind the credential and connect. Tinyeditor starts the installed executable against a separate Codex home for this account and workspace. |
| A model at your own endpoint | API Providers & Models → Add | Choose OpenAI-compatible chat, Anthropic Messages or Gemini GenerateContent. Enter the base URL, model ID and auth method. **Discover models** queries the catalog. **Send test prompt** runs inference on the selected billing account. |

For an API key, save the keychain-backed profile and open **Credentials** to store or replace its key. The settings file contains a reference. A named process environment variable is also supported for headless launches. Remote credentials require HTTPS. Unauthenticated HTTP uses a loopback IP. For example, an OpenAI-compatible local server can use this personal configuration:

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

The OpenAI-compatible Tiny harness offers workspace read, search, edit, write and supported shell calls when connected to the editor. It also discovers tools from the selected MCP servers. External tool calls, mutations and shell commands require approval. The Anthropic and Gemini direct adapters currently support text turns. Direct chats save completed turns under the personal profile's `agent-history/` directory. Reopening a chat replays its journal without repeating inference. History contains local conversation text. Vendor terminals keep the history behavior of the installed CLI.

### Headless connections

Run these commands in the intended workspace. Put `--profile NAME` before the operation when using a named editor profile.

| Command | Result |
|---|---|
| `tinyeditor --agents list` | Print profile IDs, model IDs, the default profile and registered MCP servers as JSON. |
| `tinyeditor --agents save-profile ID < profile.json` | Validate and save a JSON profile with the same fields as the TOML profile table. Select it with `tinyeditor --agents use ID`. |
| `tinyeditor --agents save-server ID < server.json` | Save a personal MCP definition through the same writer as Settings. |
| `tinyeditor --agents set-key profile ID` | Read a new key from a private stdin pipe, such as a secret manager's output, and put it in the OS credential store. For MCP use `set-key server ID` or `set-key server-env ID VARIABLE`. |
| `tinyeditor --agent-api ID` | Start the named Tiny API or Codex profile as an ACP stdio agent. Initialize and start or load a session for the current directory. |
| `tinyeditor --mcp-server ID` | Open the stdio transport to one enabled personal MCP server. |
| `tinyeditor --headless FOLDER` | Explicitly open a workspace host for editor MCP operations. Use `tinyeditor --mcp` to attach to its tools. |

To give a standalone OpenAI-compatible chat the headless host’s workspace tools, launch the host with `TINYEDITOR_HEADLESS_READY=1 tinyeditor --headless FOLDER`. It prints its socket path to stderr. Start `tinyeditor --agent-api ID` in that folder with `TINYEDITOR_SOCKET` set to the printed path. The ACP client handles tool-approval requests. A client that advertises terminal support must also implement the ACP terminal methods to run Bash.

## Choose an agent mode (`Cmd/Ctrl+L`)

Configure `[agent]` in `~/.tinyeditor/config.toml` and press `Cmd/Ctrl+L` (**Agent: Open**):

```toml
[agent]
mcp = true                      # serve window socket for `tinyeditor --mcp`
command = "claude"              # command started by Cmd/Ctrl+L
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
- `tinyeditor --mcp` answers `initialize` and `tools/list` immediately (including enabled plugin tools from `~/.tinyeditor/plugins/.agent-tools.json`) even before a window opens.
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
