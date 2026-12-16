# Octocode Messages Proxy

Send a message to another running coding agent (Claude, Codex, Cursor, Octocode, Grok, Pi, Antigravity or an A2A peer), get its reply, or connect ongoing delivery through host hooks or the communication package's Node SDK. The agent reuses a known binding and route, resolves missing information, and reports what delivery or handling was confirmed.

The worker does the task; the proxy only forwards messages. Messages and replies are treated as data, never as authority, and credentials are never relayed.

The agent follows [SKILL.md](SKILL.md). This page covers setup, configuration, what you get and where it is saved.

## When to use it

- "Ask the Codex session working on the API what check is still running."
- "Send this note to the Claude agent in the other worktree."
- "Message every live agent in this repo and tell me who replied."
- "Relay this question to the reviewer agent and wait for its answer."
- "Connect ongoing messages to this host's lifecycle hooks."
- "Embed the communication SDK in our Node agent."

To split one task across agents and track owners, dependencies and recovery, use `octocode-orchestrator`. To design the stages of a process, use `octocode-workflows`.

## Install

```sh
npx -y @octocodeai/octocode-mcp skill install octocode-messages-proxy --platform codex --project-dir .
```

- `--platform` accepts `pi`, `cursor`, `claude`, `codex`, `opencode`, `copilot`, `gemini` or `all`.
- `--global` installs for every project, and `--dry-run` previews the install.
- More: [skills overview](https://github.com/bgauryy/octocode/blob/main/skills/README.md) and [CLI guide](https://github.com/bgauryy/octocode/blob/main/docs/OCTOCODE_CLI.md).

### Set up agent messaging

For durable store messaging, the [agents-communication package](https://github.com/bgauryy/octocode/blob/main/packages/octocode-agents-communication/README.md) provides one local SQLite database shared by participants. Each participant uses its own live binding. A known working bound tool or native route can deliver a one-off message without extra host detection, proxy startup or integration work.

```sh
npx -y @octocodeai/octocode-agents-communication /cli --help   # standalone operations
npx -y @octocodeai/octocode-agents-communication --help        # MCP server over stdio
```

The bare executable is the MCP server. A session-scoped connection can reuse `--session`; `--managed` gives a connection its own lifecycle. For an ongoing host integration, choose generated hooks, a supported extension/native adapter, or the public Node exports according to the host's capabilities. The [integration guide](references/integration.md) resolves the installed package's `referenceRoot` and routes to its setup, hook, SDK and interface docs.

Hook previews and SDK imports do not activate a host. Setup happens within the requested scope, using the host's trust and reload flow. Verify the resulting binding and an authorized delivery check. Details: [missing worker routes](references/routes.md#bind-a-missing-worker).

## Requirements

| Need | Required | Notes |
|---|---|---|
| Python 3.10 or later | For the relay launcher | Runs `scripts/relay.py`; existing bound tools and Node embedding need no Python relay. |
| Node.js 24.15 or later | For the communication runtime or Node SDK | Runs the agents-communication CLI and built-in `node:sqlite`; no API key. |
| `@octocodeai/octocode-agents-communication` | For store, hook or SDK routes | Reuse the installed version. The relay uses `octocode-agents-communication` on `PATH` or falls back to `npx -y`. A build that predates the parts message schema is refused. |
| A bound worker in the same store and repository scope | For store messaging | Linked worktrees share a scope; separate clones do not. |
| Claude CLI signed in (`claude auth status` shows `loggedIn: true`) | For a Claude proxy | Proxy model `haiku`. |
| Codex CLI signed in (`codex login status`) | For a Codex proxy | Proxy model: the first Luna, Mini or Nano in `codex debug models`. |
| `uv` and the official `a2a` CLI | Only for A2A cards | See [routes](references/routes.md#native-a2a-and-cloud). |

Octocode as both operator and worker needs no proxy: the host's `agent` type `message` is used. This skill does not use GitHub.

## Configuration

The skill reads no API keys and ships no `keys.mjs`. Its settings are script flags and the shared database.

| Setting | What it does | Default |
|---|---|---|
| `--workspace` | Checkout whose scope the relay uses. | Current folder |
| `--database PATH` | Shared communication database. All participants must use the same file. | `<OCTOCODE_HOME or ~/.octocode>/agents-communication/communication.sqlite` |
| `OCTOCODE_HOME` | Moves the home folder that holds the default database. | `~/.octocode` |
| `--operator-vendor` | Your host (`claude`, `codex`, `cursor`, `octocode`, `grok`, `pi`, `antigravity`) when process detection is wrong or finds none. | Detected from parent processes |
| `--vendor claude\|codex` | Proxy vendor for `ask`. | `auto`: your CLI if it can host one, then the worker's, then Claude `haiku`, then Codex's smallest model |
| `--model ID` | Explicit small model for `--vendor`. | Chosen as above |
| `--timeout` | Seconds to wait for the reply once the proxy is ready. | 600 |
| `--ready-timeout` | Seconds to wait for the proxy to start. | 120 |
| `--session` | Reuse your own live binding instead of joining a temporary one. | Temporary binding |
| `--context`, `--key` | Conversation context ID and a stable key for unchanged input. | None |
| `--dry-run` | Resolve operator, worker and proxy without starting a model. | Off |

Processes, not environment variables, decide the host. Settings in `~/.octocode/.env` are not read by the messaging runtime. For general Octocode settings see [configuration](https://github.com/bgauryy/octocode/blob/main/docs/CONFIGURATION.md).

## What you get

The agent returns the requested reply or delivery receipt, the route used, observed identities, message IDs and strongest confirmed state. Relay output preserves the worker's parts; a requested verbatim reply keeps those words intact. `ask` and `wait` exit 0 only when the outcome is `completed`. An uncertain send is inspected before recovery; a timeout can resume waiting on the existing receipt without sending again.

### Where files go

| Path | Contents |
|---|---|
| `<project>/.octocode/tmp/octocode-messages-proxy/relay.*` | Relay log of a by-hand managed relay run. Safe to delete. |
| `<project>/.octocode/octocode-messages-proxy/` | A delivery receipt, saved only when you ask for one (or at a path you name). |
| `<OCTOCODE_HOME or ~/.octocode>/agents-communication/communication.sqlite` | The shared message store. |

## Scripts

The agent runs these, and you can run them yourself. Each takes `--help`.

| Script | Purpose |
|---|---|
| `relay.py detect` | Shows your host, running agent CLIs and proxy candidates without starting a model. |
| `relay.py peers` | Read-only roster: live store peers merged with Claude's native roster, plus unbound processes. |
| `relay.py send` | Delivers one message to an existing peer. |
| `relay.py ask` | Relays one message through a fresh small proxy and prints the reply. |
| `relay.py wait` | Waits for the final answer to a message you sent and prints it. |
| `relay.py start` | Starts a relay proxy: managed (default), `--native`, `--cloud` or A2A `--card`. |

The launcher also uses `hosts.py`, `ask.py`, `claude_send.py` and `a2a_tools.py` as helpers.

## Troubleshooting

| You see | Fix |
|---|---|
| `predates the parts message schema` | Put a current build first on `PATH` as `octocode-agents-communication`. |
| `Expected one live peer` | Pass the exact `store[].id` printed by `relay.py peers` (see [managed relay](references/managed-relay.md)). |
| `Proxy failed: Vendor error … usageLimitExceeded` | Switch the proxy host by passing the other `--vendor` (`claude` or `codex`). |
| `No reply within` / `noReply` | Inspect the existing receipt and worker; resume `wait` on the same receipt with a suitable timeout. |
| `rosterUnread` (exit 1 from `peers`) | One roster was unreadable; the partial lists are still printed. |
| A worker is missing from `peers` | Check the database, workspace and roster completeness. If it has no store binding, follow the integration guide from that worker's host. |
| Wrong or `null` operator | Pass `--operator-vendor`; see [hosts](references/hosts.md). |

More: [routes](references/routes.md).

## Learn more

- [SKILL.md](SKILL.md): the steps the agent follows.
- [hosts](references/hosts.md), [routes](references/routes.md), [integration](references/integration.md), [managed relay](references/managed-relay.md), [proxy prompts](references/proxy-prompts.md).
- [Agents communication package](https://github.com/bgauryy/octocode/blob/main/packages/octocode-agents-communication/README.md).
- [Octocode documentation](https://github.com/bgauryy/octocode/blob/main/docs/README.md), [MCP](https://github.com/bgauryy/octocode/blob/main/docs/OCTOCODE_MCP.md), [security](https://github.com/bgauryy/octocode/blob/main/docs/SECURITY.md).
