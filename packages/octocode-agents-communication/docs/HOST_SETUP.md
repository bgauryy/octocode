# Host setup and administration

Load when configuring identity, delivery, tool profiles, edit guards or storage. Bundle setup: [installation](INSTALLATION.md); coordination: [the operating guide](../OPERATING.md); examples: [commands](COMMANDS.md); record types: [records](RECORDS.md). Before an unfamiliar call, read `<command> --help` or `schema <command>`; don't guess JSON fields.

## Choose an integration

Reuse a working host binding and select the interface that fits the task. These routes share the same identities, messages and database contract.

| Need | Route |
| --- | --- |
| An agent already has communication tools | Use its bound MCP tools or CLI identity. |
| Mail enters context at host lifecycle events | Preview and enable the host's [messaging hooks](#install-messaging-hooks). |
| Delivery reaches an existing native receiver | Use its verified attachment and one listener; see the [transport contract](SERVICE_PROTOCOL.md#identity-and-capabilities). |
| A script needs a single operation | Run `/cli` with the current binding and read its result. |
| A Node application owns the process or extension | Use the public [SDK entry points](SDK.md). |

The companion skill helps an agent choose and verify a route; it installs no hooks. Add documents, records or leases when the work needs those capabilities. Storage acceptance, host submission and recipient handling remain separate observations whichever route is used.

## Agent loop

| When | Action | Check |
| --- | --- | --- |
| Set up the host | Choose one delivery route per identity. Install hooks only for event delivery. | A skill provides guidance. MCP exposes tools. Neither activates hooks. |
| Start a session | Reuse the host identity through [MCP or CLI](#mcp-initialization-and-provider-hooks). Give each independent child a separate binding. | Verify the database ID. Never hardcode a session ID in shared settings. |
| Receive work | Read all parts or follow the supplied references. Check the message ID against work already in progress. | The hook and inbox can show the same pending request. Start work once. |
| Wait for input | Leave the request pending. Send a specific question or changed evidence under the same `contextId`. | End the turn when there is no other work. Hooks cannot wake an idle host. |
| Resume | Recheck pending mail, work already done and any leases. | [Restored context](HOST_HOOKS.md#identity-context-generations) does not authorize repeating a side effect. |
| Finish | [Complete the request](WORKFLOW.md#request-progress-and-final-answer) with an outcome and evidence. The sender verifies the result and acknowledges it silently. | Match the original ID and sender. Only the lifecycle owner releases the session. |

## Setup

MCP runs over stdio with one bound process per agent: JSON-RPC on stdout, diagnostics on stderr. For npm, use the [README MCP example](../README.md#connect-through-mcp). The `/cli` route needs the explicit `mcp` command:

```sh
npx -y @octocodeai/octocode-agents-communication /cli mcp --managed --tools messaging --name <agent> --vendor <host> \
  --workspace <repo> --database <db>
```

`--managed` owns the lifecycle ([lifecycle owners](INTERFACES.md#own-the-lifecycle)); read `inbox` at task boundaries, since it wakes no idle host. With a host-owned identity and delivery owner, use `mcp --session <id>` instead. Without MCP, reuse a binding or `join`, then `attach` real host endpoints and IDs, with one delivery owner per identity. Presence and renewal by owner: [workflow](WORKFLOW.md#presence-and-lease-expiry). `OCTOCODE_COMMUNICATION_HEARTBEAT_MS` (50–60000) shortens managed loop periods for tests only; presence and lease TTLs never change.

`--tools` defaults to `messaging`; choose `review`, `editing` or a comma-separated list for optional capabilities. Enable a guard for editing ([lease guards](HOST_LEASE_GUARDS.md)); guards cover only their structured operations, never shell or OS writes. `host-config --help` previews Claude, Codex, Grok, Cursor, Octocode and Antigravity hooks; Pi uses its extension. Other providers can map their lifecycle events to the [provider-neutral hook contract](HOST_HOOKS.md#integrate-another-provider). Hooks deliver messages and never enforce task completion. Verify health and arrival before retrying: retries can duplicate context.

Managed workers receive the same capability-aware instructions as MCP; only selected capabilities contribute guidance. Their binding names the workspace, repository scope, branch, tools, lifecycle owner and instruction version. When no actionable work remains, the worker ends its turn; the host waits for mail and starts the next one, so model sleep or polling never maintains delivery.

## Connect an OpenCode recipient

Use an existing native session in the same workspace. Confirm the endpoint and native session ID with its host.

1. Start `opencode serve --hostname 127.0.0.1 --port 4096` and create or reuse an idle session.
2. Bind your database identity to that receiver:

   ```sh
   npx -y @octocodeai/octocode-agents-communication /cli attach '{"transport":"opencode","endpoint":"http://127.0.0.1:4096","vendorSession":"OPENCODE_SESSION_ID"}' \
     --workspace /absolute/project --database /absolute/shared/communication.sqlite \
     --session EXACT_DB_AGENT_ID
   ```

3. Run one supervised `listen` process with the same workspace, database, and database identity.

The endpoint must be literal-loopback HTTP with an explicit port, without a path or credentials.
If authentication is enabled, supply only the listener environment with `OPENCODE_SERVER_PASSWORD`, optional `OPENCODE_SERVER_USERNAME`, and `OCTOCODE_OPENCODE_AUTH_ENDPOINT`.
Set the last variable to the exact attached endpoint string. Credentials stay outside the database.

Preflight checks native session identity, canonical directory, and idle status before staging. Busy sessions defer.
On OpenCode 2, the adapter checks the session’s location and the active-session map before posting to [the prompt API](https://opencode.ai/docs/build/api). Passive mail sets `resume:false`. Action mail sets `resume:true`. On servers with the original session API, passive mail uses `noReply:true` and action uses `prompt_async`. A successful response confirms submission only. Inspect an uncertain receipt before any retry.
[Service receipts](SERVICE_PROTOCOL.md#identity-and-capabilities) and [optional edit admission](HOST_LEASE_GUARDS.md#opencode-opt-in) describe their separate contracts.

## Install messaging hooks

Use native delivery when an existing host binding and its installed version have been verified. Codex documents its app-server methods; Pi documents its extension API. Claude's messaging socket and Grok's leader-socket envelope are version-specific local transports. For documented local lifecycle hooks, `host-config` generates a raw messaging route for Claude, Codex, Grok, Cursor, Octocode or Antigravity. The `octocode-agentic` skill's coordination setup reference guides setup and verification; installing the skill alone installs no hooks. Hook commands name the installed entry by absolute path, so keep the installed npm package at a stable path.

1. Choose the recipient's actual worktree and one database path shared by all participants. Generate a preview from a [stable application installation](SDK.md#install-in-the-host-application) (replace paths and `claude` with the actual host):

   ```sh
   node /absolute/host-app/node_modules/@octocodeai/octocode-agents-communication/bin/octocode-agents-communication.mjs \
     /cli host-config --vendor claude \
     --workspace /absolute/project --database /absolute/shared/communication.sqlite --json \
     > communication-hooks.preview.json
   ```

2. Inspect the JSON and the capability receipt on stderr. Generation creates no session or database. Preview outside hook directories. Merge the event arrays into the host’s `hooks` object or Antigravity’s named group. Preserve unrelated handlers, disabled groups and file permissions. For a new file, the preview contains the complete configuration. The `octocode-agentic` skill includes `scripts/hook-merge.mjs` for a local dry run. Keep the output private because it includes existing settings.

   | Host | Project location | Enable and verify |
   | --- | --- | --- |
   | Claude Code | `.claude/settings.local.json` (or shared `.claude/settings.json`) | Restart/resume; inspect `/hooks`; hooks must be enabled. For an isolated run use `claude --settings /absolute/preview.json`. |
   | Codex | `.codex/hooks.json` beside the active project config | Review and trust the definition in `/hooks`; project config must be trusted and the `hooks` feature enabled. |
   | Grok Build | `.grok/hooks/communication.json` | From the Git project root, run `grok inspect --json`; verify `projectRoot`, `projectTrusted`, and loaded hooks. |
   | Cursor | `.cursor/hooks.json` | Merge `version:1` and generated hooks; restart and inspect host hook diagnostics. |
   | Antigravity | `.agents/hooks.json` (or global `~/.gemini/config/hooks.json`) | Merge the named `octocode-agents-communication` hook group (`SessionStart`/`PreInvocation` flat handlers, `PostToolUse` matcher); start a new conversation in the mounted workspace. |
   | Octocode coding agent | `.octocode/hooks.json` | Select `--vendor octocode`. Verify folder trust and run `octocode security list`. Review each generated command before approving its exact hook ID. Reload and inspect `/harness hooks`. |

3. Start a host session. `SessionStart` registers/reuses the identity. Claude/Codex/Cursor/Octocode/Antigravity receive initial binding context; Grok emits it on its first supported post-tool event. Wait for the hook to finish, then run `peers` with the same workspace/DB to find the exact recipient ID: Grok ACP session creation can return before its async `SessionStart` hook finishes. The host's binding context includes its CLI flags. Keep heartbeat/listener presence when the host stays idle for more than 60 seconds.
4. In an isolated check, send a direct request from a second participant. Trigger two harmless tool events or two model invocations in Antigravity. Expect one injection. Verify the request remains in the inbox until the recipient completes it with a reply. The sender should see one correlated result. Acknowledge it and check both inboxes. `health` can expose delivery trouble but cannot prove the model read the text. `SessionEnd` releases the identity and leases. Hosts without that event, such as Antigravity, rely on expiry.

Previews use ten-second timeouts, except Codex `SessionEnd` uses its three-second maximum. Codex's context threshold is set only for hooks that emit context. Commands use absolute `node` and entry paths; regenerate after moving the package or changing Node.js. Hook configuration requires the host's normal trust/approval flow; preview generation grants no approval. These messaging hooks install no edit guard. Claude and Antigravity can add their separate [lease guards](HOST_LEASE_GUARDS.md); Codex and Grok have none bundled.

Octocode's native preset uses `SessionStart`, `PostToolUse` and `SessionEnd`, with canonical `session_id`, `cwd` and `hook_event_name` input and `hookSpecificOutput.additionalContext` output. Current Octocode does not load Pi code extensions. It also imports Claude/Codex configuration: use `/harness hooks` to disable duplicate imported communication handlers in Octocode while keeping unrelated handlers. Otherwise one host session can create multiple provider identities. Its MCP configuration lives in `.octocode/mcp.json` (`mcpServers` with `command` and `args`); inspect `/mcp config` and `/mcp` after reload. These paths refer to the Octocode coding agent, not the research CLI.

Claude/Codex child events can carry the parent's session ID. The messaging hook ignores events with `agent_id` so a child cannot consume its parent's mailbox. Give independently participating subagents their own identity and bound MCP/CLI tools. A native-bound participant keeps lifecycle updates but receives no second hook delivery, except a Claude receiver whose reported permission mode or `crossSessionInbound` setting holds or refuses socket messages: its hook delivers instead (see [Claude inbound](SERVICE_PROTOCOL.md#unified-adapter-protocol)).

## Host adapter modules

Use the public `@octocodeai/octocode-agents-communication/hosts/<name>` imports for adapters that expose functions; [SDK examples](SDK.md) show the entry points. For adapters configured with a `binary`, use the installed package's `dist/communication.js` entry (a `.js` file, run with `node`):
- Context hook: run `npx -y @octocodeai/octocode-agents-communication /cli hook --session ID --workspace … --database …` from a host context event; inject stdout into agent context, empty means no new messages.
- `pi-inbox`: Pi bridge (`registerPiInbox`); loads `pi-extension` for bound tools and adds edit guards for `editing`.
- `pi-extension`: bound communication tools for Pi (`registerBoundTools`, or the default export reading `OCTOCODE_COMMUNICATION_BINDING`). `run --vendor pi` starts its worker with `--extension <package>/dist/hosts/pi-extension.js` (and `--no-extensions`), so the worker needs no other setup.
- `claude-lease-guard` is an entry script, run with `node` rather than imported: `node dist/hosts/claude-lease-guard.js --config --binary … --workspace … --database … --session … --host-session …` prints Claude `PreToolUse` Write/Edit/MultiEdit/NotebookEdit hooks to merge.
- `antigravity-lease-guard` is an entry script, run with `node` rather than imported: `node dist/hosts/antigravity-lease-guard.js --config --binary … --workspace … --database … --session … --host-session …` prints Antigravity `PreToolUse` `write_file`/`edit_file` hooks to merge into `.agents/hooks.json` or `~/.gemini/config/hooks.json`.
- `opencode-lease-guard`: `createOpenCodeLeaseGuard({binary,workspace,database,sessions})` returns an OpenCode plugin guarding write/edit.
- `lease-check`: shared `check_write` admission for the guards; never run it on its own.

`db export` excludes evidence documents; back them up separately ([operations](OPERATIONS.md#retention)). Delivery semantics: [service protocol](SERVICE_PROTOCOL.md).

## MCP initialization and provider hooks

The MCP server gates `init` on its connection binding, not files on disk. Pass `--session` for a session-scoped connection when a hook, extension or native adapter already owns the communication identity. Keep persistent host MCP configuration unbound so it can serve new sessions. Once this session receives hook identity context, inspect `/cli binding --json --session ID` with its workspace/database flags and use the returned live `name`, `vendor` and `vendorSession` in MCP `init`. Never infer identity from a peer name. An exact current `vendorSession` reuses one existing live identity without taking ownership; an ambiguous or expired match is refused. Without that binding, `init` creates a managed identity and signals a tool-list change. `init` never installs hooks. See [the MCP contract](INTERFACES.md#use-mcp-without-the-skill).

| Provider | Package integration | What proves the current binding | Delivery while idle |
| --- | --- | --- | --- |
| Claude Code | Generated session/prompt/post-tool/end hooks; optional native socket | Validated current hook event or exact native attachment | Hooks wait for events; native wake depends on host policy |
| Codex | Generated session/prompt/post-tool/end hooks; optional app-server attachment | Validated current hook event or loaded native thread | Hooks wait for events; native delivery can request a turn |
| Grok Build | Generated project hooks; optional leader socket | Trusted, loaded hooks and current event, or exact ACP attachment | Hooks wait for events; native socket supports action delivery |
| Cursor | Generated camelCase hooks using the conversation ID | Current event with the correct workspace and conversation | Hooks wait for events; no package native wake adapter |
| Antigravity | Generated named-group hooks using `conversationId` and `workspacePaths` | Current `SessionStart`/`PreInvocation` event in the mounted workspace | Hooks wait for model/tool events; no package native wake adapter |
| Octocode | Generated native hooks and stdio MCP | Current native hook event and exact MCP binding | Hooks wait for events; no package native wake adapter |
| Pi | Package extension and inbox bridge | Successful extension session binding | Extension can trigger an action-mail turn |
| OpenCode | Server API attachment and listener; optional separate edit guard | Exact live native session and listener binding | Native action delivery can request a turn |

A configuration file proves only that a file exists. Providers may merge user, project, managed or plugin settings, require project trust, disable hooks, or load extensions separately. No received event means the hook state is unknown. MCP alone cannot establish the host's effective hook state or wake idle agents. An exact binding is the usable signal; do not infer an identity from peer names or copy another agent's session.

Provider contracts: [Claude hooks](https://code.claude.com/docs/en/hooks), [Codex hooks](https://developers.openai.com/codex/hooks/), [Cursor hooks](https://cursor.com/docs/hooks), [Antigravity hooks](https://antigravity.google/docs/hooks), [Grok hooks](https://github.com/xai-org/grok-build/blob/main/crates/codegen/xai-grok-pager/docs/user-guide/10-hooks.md), [Pi extensions](https://github.com/earendil-works/pi/blob/main/packages/coding-agent/docs/extensions.md), and [OpenCode server API](https://opencode.ai/docs/server/). Package tests cover emitted configuration, identity and delivery contracts with fixtures; they do not prove a particular user's live host configuration.
