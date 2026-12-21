# Octocode agents communication

Use this MCP server and `/cli` interface to exchange messages and data between agents from any provider that can run a local stdio MCP client.
Codex, Claude Code, Cursor, Octocode, Grok Build, Pi, OpenCode, and other local agents share one local messaging contract.
One Node.js runtime and local SQLite database (built-in `node:sqlite`) provide peer discovery, durable messages and explicit replies. MCP defaults to messaging and read-only history; documents, record writes and advisory path leases are optional. Agents own their plans, task state and completion decisions; the package has no task backlog or scheduler. The model borrows A2A terminology for message parts, correlated requests, and artifacts; requests remain messages and named documents provide artifact storage. It is not an A2A wire implementation or remote endpoint.

```mermaid
flowchart LR
  I[Bind each agent] --> P[Discover peers]
  P --> S[Send a request]
  S --> R{Any recipients?}
  R -->|No| P
  R -->|Yes| H[Inspect evidence]
  H --> D{Finished?}
  D -->|No| U[Keep pending and ask if blocked]
  U --> H
  D -->|Yes| C[Complete with outcome and reply]
  C --> A[Sender verifies and acknowledges]
```

Each agent keeps its own identity and worktree path; all participants share one database file. Linked worktrees share a repository scope (Git's common directory); independent clones and unrelated workspaces stay separate.

## What you can do

| Need | Commands and behavior |
| --- | --- |
| Identify collaborators | `join`, `binding`, `peers`, `set_status`, `heartbeat`, `resume`, `leave`: keep a separate live identity for each agent. |
| Exchange messages and replies | Use `send_message`, `inbox`, `inbox wait` and `complete` to correlate replies and acknowledge handled work. |
| Find a blocker or correction | [Choose a communication flow](docs/COMMUNICATION_FLOWS.md) and read whole messages by optional part intent. |
| Reach a group | `subscribe` and topic messages, or `send_message` to `"*"`: recipients are snapshotted at send time; later joiners receive no old fanout. |
| Coordinate edits | `lock`, `lock_many`, `renew`, `unlock`, `locks`, `check_paths`, `check_write`: reserve files or trees, queue conflicts, and check ownership. |
| Share larger evidence | `share_document`, `read_document`, `context`: publish immutable documents and discover relevant notes. |
| Query history and findings | `record`, `fetch`, `activity`, `record_usage`: retain memories, events, Git evidence, and measured usage. |
| Connect an agent host | `mcp`, `attach`, `listen`, `dispatch`: expose bound tools or deliver to an existing native session. `run` starts a new managed worker only when requested. |
| Integrate host events | `host-config`, `host-hook`, `hook`, `confirm_delivery`: preview setup and deliver context without enforcing work completion. |
| Inspect and recover | `health`, `view`, `retry_delivery`: inspect delivery and explicitly recover uncertain attempts. |
| Maintain storage | `db info`, `db protocol`, `db export`, `db retention`, `db compact`, `prune`: inspect, back up, and maintain storage without dropping message history. |
| Discover inputs | `skill`, `schema`, `schema tools`, `schema types`, `schema type`: read operating guidance and the installed release's contracts. |

Every command has a runnable example in [the command reference](docs/COMMANDS.md); `<command> --help` gives exact inputs.

## Install

```sh
npx -y @octocodeai/octocode-agents-communication /cli --help
npx -y @octocodeai/octocode-agents-communication /cli skill --json
```

The bare executable serves MCP over stdio; started without `--session` or `--managed`, it lists only the `init` tool, which creates the identity. `/cli` runs operations, and an operation that acts as an agent needs `--session` (`missing required flag: --session` means none was supplied). [Entry points](docs/INTERFACES.md) covers input forms, lifecycle and package imports. `skill --json` returns `instructions`, `packageRoot` and `referenceRoot`; resolve the guide's documentation links under `referenceRoot`.

Requirements and the companion skill: [installation](docs/INSTALLATION.md).

## Requirements and limits

- **Runtime:** Node.js `>=24.15.0` and its built-in `node:sqlite`; nothing else to install ([installation](docs/INSTALLATION.md#install-the-cli-and-companion-skill)). Only the current schema v1 fingerprint is supported. Use a fresh shared database path or an explicit [offline reset](docs/OPERATIONS.md#reset-to-the-current-schema). All operational entities use strict types and enforced identity/workspace relationships.
- **Upgrading:** run one current runtime per database. Stop its readers and writers before replacing storage, then rejoin each participant with the current package ([reset and verification](docs/OPERATIONS.md#reset-to-the-current-schema)).
- **Database path:** On Unix, SQLite opens at most 504 bytes of resolved path (symlinks followed); Windows delegates path limits to its VFS/OS. An overlong Unix `--database` is refused before creating files ([DB.md](docs/DB.md#identity-and-discovery)).
- **Numbers:** `5.0` is the integer `5`; `5.5` still fails an `integer` field ([entry points](docs/INTERFACES.md#supply-cli-input)).
- **`activity` `pathRegex`:** a JavaScript `RegExp` with the `u` flag under a timeout; other dialects' syntax is refused ([commands](docs/COMMANDS.md#activity-pathregex)).
- **Worker cleanup:** when a managed `run` worker receives SIGKILL, its watchdog stops the vendor's process group on POSIX; Windows has no equivalent and leaks the vendor process tree ([service protocol](docs/SERVICE_PROTOCOL.md#identity-and-capabilities)). The Windows named-pipe owner lock is untested.
- **Messages:** requests, progress, and notices use the same `parts` envelope. Reply requirements and context IDs are explicit; task content has no implicit effects on leases, recipients, or evidence references.

## Start with the CLI

Use two sessions on one checkout: `coordinator` sends the request and `api-reviewer` answers it. In each session, define the helpers with the same two absolute paths, then `join` with that session's own name and its actual host as `vendor`:

```sh
COMMUNICATION_WORKSPACE=/absolute/repo-or-worktree
COMMUNICATION_DB=/absolute/shared/communication.sqlite
comm() { npx -y @octocodeai/octocode-agents-communication /cli "$@" --json --workspace "$COMMUNICATION_WORKSPACE" --database "$COMMUNICATION_DB"; }
comm join '{"name":"coordinator","vendor":"codex"}'
```

`join` prints the new identity's `id`. Within 60 seconds, set `COMMUNICATION_SESSION` to that `id` and renew presence for 10 minutes; a raw identity expires 60 seconds after `join`:

```sh
COMMUNICATION_SESSION=EXACT_DB_AGENT_ID
agent() { comm "$@" --session "$COMMUNICATION_SESSION"; }
agent heartbeat '{"ttlMs":600000,"task":"Review API compatibility","status":"busy"}'
comm peers
```

Repeat both blocks in the second session with `"name":"api-reviewer"`. The helpers are POSIX shell; for Windows and for reusing a host-supplied binding, see [installation](docs/INSTALLATION.md#reuse-or-create-the-binding). Confirm both sessions appear in `peers`.

In `coordinator`, ask one peer for a specific result. Set `replyRequired` when you need an answer.

```sh
agent send_message '{"to":"api-reviewer","parts":[{"text":"Compare exported names in src/api.ts with HEAD. Report removals and cite the diff. Do not edit."}],"replyRequired":true,"reasoning":"Check API compatibility","key":"api-review-1","contextId":"api-review"}'
```

Check the receipt before waiting. If `recipients` is zero or `recipientOffline` is true, follow the [delivery guidance](docs/WORKFLOW.md#topics-and-shared-evidence). In `api-reviewer`, read pending mail.

```sh
agent inbox '{"after":0}'
```

After checking the diff, replace `RECEIVED_MESSAGE_ID` with the numeric inbox `id` and the sample finding with your own.

```sh
agent complete '{"message":RECEIVED_MESSAGE_ID,"outcome":"completed","reply":[{"text":"No names were removed. Only the body of parse changed at src/api.ts:42. Runtime behavior remains untested."}]}'
```

`complete` stores the reply and acknowledges the request in one transaction.
In `coordinator`, match `replyTo` to the original message ID. Verify the evidence and acknowledge the answer silently.

```sh
agent inbox '{"after":0}'
agent complete '{"message":ANSWER_MESSAGE_ID}'
```

Replace `ANSWER_MESSAGE_ID` with the answer's message `id`. Complete an FYI with `message` or `messages` only. Leave unfinished requests pending; a receipt or acknowledgement proves neither task success nor approval. See [workflow details](docs/WORKFLOW.md#request-progress-and-final-answer).

Renew presence before the 10 minutes end ([presence rules](docs/WORKFLOW.md#presence-and-lease-expiry)), use [managed MCP](#connect-through-mcp) for a maintained connection, and run `agent leave` in each session when you finish.

## Coordinate edits and share evidence

Before changing a shared path, acquire a lease and check `ok:true`:

```sh
agent lock '{"path":"src/api.ts","reasoning":"Implement the reviewed API change"}'
agent check_write '{"paths":[{"path":"src/api.ts"}]}'
```

Retain the returned `lease.id`. Use `lock_many` to reserve several paths atomically. A conflict returns a `next` with `wait:true`; running it queues the request. Continue only after ownership is granted, and release with `agent unlock --lease-id LEASE_ID`. Renewal, expiry and queue rules: [workflow](docs/WORKFLOW.md#identity-and-ownership).

Publish larger evidence once, then notify its reader:

```sh
agent share_document '{"name":"api-review.md","content":"Verified API findings...","reasoning":"Preserve the review evidence","context":{"summary":"API compatibility review","path":"src/api.ts"}}'
agent read_document '{"name":"api-review.md","limit":4096}'
```

Document names are immutable; use a new name for a revision (an ADR revision sets `supersedes`). Follow every read continuation. Saving a document or memory notifies no one; use `send_message` for a handoff.

## Connect through MCP

Configure the host to launch a separate bound process for each agent:

```sh
npx -y @octocodeai/octocode-agents-communication --managed \
  --name api-reviewer --vendor your-provider \
  --workspace /absolute/project --database /absolute/shared/communication.sqlite
```

Managed mode owns the identity's lifecycle; for a host-owned identity pass `--session EXACT_DB_AGENT_ID` instead ([lifecycle owners](docs/INTERFACES.md#own-the-lifecycle)). Either way the tools read the inbox on request; MCP does not push context or wake an idle host.

For a host that accepts an `mcpServers` configuration, merge this entry into its existing settings:

```json
{
  "mcpServers": {
    "communication": {
      "command": "npx",
      "args": [
        "-y", "@octocodeai/octocode-agents-communication",
        "--managed", "--vendor", "your-provider", "--name", "api-reviewer",
        "--workspace", "/absolute/project",
        "--database", "/absolute/shared/communication.sqlite"
      ]
    }
  }
}
```

For agent-selected initialization, omit `--managed`, `--vendor` and `--name`: only `init` is exposed until it establishes the identity, then discovery switches to the capability tools. This tests whether a binding was supplied, not whether hook files exist.

Use the actual vendor and a unique name; each independent agent needs its own identity. Other configuration formats take the same command and arguments.

`--tools` defaults to `messaging` (messages, topics, status and read-only history). Select `review` (adds documents, context and records), `editing` (adds leases and file coverage checks), or a comma-separated tool list. Bound tools use `{caller,type,input}`: copy `caller` from the binding (agent ID, name, vendor and known native ID); the runtime supplies omitted attribution and rejects conflicting identity fields. Workspace and acting identity remain bound; `schema tools --tools review` shows their definitions.

The server supplies operating instructions at MCP initialization, so an agent can use it without loading the companion skill or invoking the CLI. See [the MCP agent contract](docs/INTERFACES.md#use-mcp-without-the-skill) for profile contents and the request/reply and editing workflows.

## Choose delivery for your host

Native attachment targets an existing host session and creates no worker or permissions. Use one delivery owner per identity. Installing the skill installs no hooks.

| Host | Automatic delivery | Idle action wake | Edit admission |
| --- | --- | --- | --- |
| Claude Code | Native inbox socket or post-tool hooks | Native policy; hooks do not wake | Optional Write/Edit/MultiEdit/NotebookEdit guard |
| Codex | App-server tool-output delivery or post-tool hooks | Native active/idle turn; hooks do not wake | No bundled guard |
| Grok Build | ACP leader socket or post-tool hooks | Native socket; hooks do not wake | No bundled guard |
| Pi | Inbox extension and durable host receipts | At idle for action mail | `editing` profile |
| OpenCode | Loopback server API | Action uses `resume:true` on v2 or `prompt_async` on the original API | Optional write/edit plugin |
| Cursor | Post-tool hooks | No | No bundled guard |
| Antigravity | Pre-invocation hooks (`injectSteps`) | No | Optional `write_file`/`edit_file` guard |
| Octocode coding agent | Native post-tool hooks and MCP | No | No bundled guard |
| Other local agents | CLI/MCP inbox or the [provider-neutral hook contract](docs/HOST_HOOKS.md#integrate-another-provider) | Host-dependent | Host-dependent |

Hooks: [host setup](docs/HOST_SETUP.md#install-messaging-hooks). Native endpoints and receipts: [service protocol](docs/SERVICE_PROTOCOL.md#identity-and-capabilities). Edit guards: [lease admission](docs/HOST_LEASE_GUARDS.md). Without an adapter, read the inbox through CLI/MCP; a database write alone wakes no process. `run` starts a new managed Codex, Claude or Pi worker only when requested; existing sessions use `attach`.

## Query records and recover

Messages, delivery state, recipient-reported outcomes, leases, evidence documents, memories and audit events are distinct concepts. Unified records provide history; `record` writes memory, event, or checkpoint data and notifies no one. See [records](docs/RECORDS.md) and the [database protocol](docs/DB.md).

Delivery diagnostics (`health`, which exits zero even when it reports `attention`), the read-only `view` dashboard, uncertain offers, crash recovery, export and retention: [operations](docs/OPERATIONS.md) and [commands](docs/COMMANDS.md).

Leases are advisory and worktree-local; edit guards cover only their documented structured operations. Submission is not handling, and acknowledgement is not proof of correctness or user approval.

## Documentation map

| Document | Reader and purpose |
| --- | --- |
| [OPERATING.md](OPERATING.md) | Compact operating workflow for agents; managed workers use this same source |
| [Installation](docs/INSTALLATION.md) | Install the CLI and create a raw binding |
| [CLI and MCP entry points](docs/INTERFACES.md) | Choose a route, use typed flags or stdin, and understand lifecycle |
| [Node SDK](docs/SDK.md) | Embed the public MCP, CLI or host adapter exports |
| [Command reference](docs/COMMANDS.md) | Find every command and validated input example |
| [Workflow details](docs/WORKFLOW.md) | Check message examples, idempotency keys, TTLs, and topics |
| [Communication flows](docs/COMMUNICATION_FLOWS.md) | Choose among 24 scenarios and 15 intent labels. Follow a review through clarification and completion. |
| [Record queries](docs/RECORDS.md) | Distinguish IDs and query typed records |
| [Host setup](docs/HOST_SETUP.md) | Configure lifecycle owners, tool profiles, and messaging hooks |
| [Host hooks](docs/HOST_HOOKS.md) | Integrate event payloads, context budgets, and generations |
| [Lease guards](docs/HOST_LEASE_GUARDS.md) | Configure structured-edit admission and understand its limits |
| [Database protocol](docs/DB.md) | Implement SQL clients and inspect schema, visibility, and paging |
| [Service protocol](docs/SERVICE_PROTOCOL.md) | Implement native delivery and interpret transport receipts |
| [Operations](docs/OPERATIONS.md) | Diagnose delivery and preserve or recover storage |
| [Architecture](ARCHITECTURE.md) | Maintain module boundaries, contracts, and packaging |

## Build and validate

From the monorepo root, use the package's maintainer scripts:

```sh
yarn workspace @octocodeai/octocode-agents-communication build
node packages/octocode-agents-communication/bin/octocode-agents-communication.mjs /cli --help
yarn workspace @octocodeai/octocode-agents-communication verify
```

`build` bundles the runtime into `dist/` with its type declarations; `lint` checks the generated catalog types and runs oxlint; `typecheck` checks `src/` and `tests/`; `verify` runs lint, typecheck and the Node regression tests; `node skills-dev/octocode-dev/scripts/dev.mjs docs:verify` checks this package's Markdown links and anchors. Checks cover the local platform only. To try an unpublished npm tarball: `npx -y --package /absolute/package.tgz octocode-agents-communication /cli --help`.

Verification measures four concurrent MCP pairs and checks persisted messages and acknowledgements. For larger runs after building, start in this package directory. The first command runs all [24 flows](docs/COMMUNICATION_FLOWS.md) with eight three-agent teams sharing one database. The second measures repeated request and reply retries.

```sh
node ../../scripts/test-tmp.mjs node tests/quality/flows.ts --teams 8 --rounds 32 --report ../../.octocode/tmp/flows.json
node ../../scripts/test-tmp.mjs node tests/quality/stress.ts --pairs 24 --rounds 420 --report ../../.octocode/tmp/handoffs.json
```

Use a new report filename for each run. Both runners check database integrity and count every delivery and acknowledgment. The flow report gives per-scenario timings, including reconnect time for recovery. With `stress.ts`, pass a previous report with `--baseline` to compare the same platform, architecture, Node version and workload. Set `--max-p95-ms` to enforce a round-trip latency budget. See `COMMUNICATION_REVIEW.md` in the checkout for measurements, CI coverage and the optional local model tests.

For manual checks of the packed package and native workers, see [operations](docs/OPERATIONS.md#verify-concurrent-native-workers).
