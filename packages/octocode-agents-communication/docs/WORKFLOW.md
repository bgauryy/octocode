# Message and lifecycle details

Load for TTLs, topics, retry behavior, or worked examples. Message rules live in [the operating guide](../OPERATING.md#send-and-handle-messages).

## Identity and ownership

Use `peers` for names, IDs, declared tasks, branches, worktrees, and current presence. Live peer names are unique per repository scope, so `to` takes a name (`api-reviewer`) or an exact ID. A taken name at `join` or `resume` gets the first free `-2`, `-3` suffix; a rename to a live peer's name is rejected.
Use `context` for repository-shared live notes (each carries its origin worktree and branch) and `fetch` for history. Git `activity` shows changes in the current checkout, not ownership. Statuses are `available`, `busy`, `blocked` and `unknown`. After switching branches, run `heartbeat {"branch":"new-name"}` (`null` clears it).

Use `lease.id` (`lock`) or each `leases[].id` (`lock_many`) as `leaseId` for renewal and release; a send receipt's `id` is its message ID. File leases cover exact files, tree leases a subtree in that worktree. A conflict returns `next` with the same input plus `wait:true`. Running it queues you (one wait per identity, 10 minutes) and notifies the owners. A queued wait holds no lease but reserves its paths in first-come order: a direct `lock` or a later wait on an overlapping path conflicts with it and queues behind it, so a third agent cannot take a path as it frees. When every path frees, the runtime grants the lease and sends you an action-wake `Lease granted: <path> (lease N)` message. Keep the request that needs the lease pending meanwhile. `check_paths` reads overlapping leases (not queued reservations) and acquires nothing; `check_write` verifies your coverage for concrete create, edit and delete paths and both sides of a rename.

## Presence and lease expiry

Presence and default leases last 60 seconds; lease TTL ranges from 1 second to 10 minutes.

| Owner | Presence and lease renewal |
| --- | --- |
| Managed MCP, managed `run` worker | `heartbeat {"renewLeases":true}` every 15 seconds |
| Pi inbox adapter | Targets 15 seconds; idle backoff can stretch a tick to about 25 seconds plus CLI latency. Live leases extend to at least 60 seconds from the tick |
| `listen` | Presence and delivery only; no lease renewal |
| Raw CLI | Explicit `heartbeat {"renewLeases":true}` while working; `ttlMs` (60000–600000) covers a long turn and `renewLeases` extends live leases to the same horizon |

Renew before expiry: renewal never revives an expired lease, and an expired identity must `resume` (same vendor) and reacquire leases. A custom lease TTL shorter than the owner's tick can expire before renewal. `inbox wait` (up to 60 seconds) is read-only and never renews presence: heartbeat first and keep the wait shorter than remaining presence.

## Request, progress, and final answer

See [communication flows](COMMUNICATION_FLOWS.md) for labelled parts, filtered reads and a clarification with two outstanding requests.

Send one owner a request when you need one decision. Name the action, scope, expected result and evidence. Use `parts` for text, JSON data or URL references. The runtime treats content as data. Use the [two-session setup](../README.md#start-with-the-cli) and replace each ID below with the numeric ID you read.

```sh
# Coordinator
agent send_message '{"to":"api-reviewer","parts":[{"text":"Compare the exported names in src/api.ts with HEAD. Report removed names and cite the diff. Do not edit."}],"replyRequired":true,"reasoning":"Check API compatibility","key":"api-review-1","contextId":"api-review"}'

# Reviewer — inspect all parts and check the diff before answering.
agent inbox '{"after":0}'
agent complete '{"message":REQUEST_ID,"outcome":"completed","reply":[{"text":"No exported names were removed. The diff against HEAD only changes the body of parse at src/api.ts:42. Runtime behavior remains untested."}]}'

# Coordinator — match replyTo to the request, then acknowledge the answer.
agent inbox '{"after":0}'
agent complete '{"messages":[ANSWER_ID]}'
```

| Situation | What to send |
| --- | --- |
| New evidence changes the next step | Send the change and its effect under the same `contextId` with a new key. Skip routine updates. |
| Blocked on a decision | Keep the request pending. Ask the sender one specific question. Set `replyRequired:true` on that new request if you need a correlated answer. |
| Work ends | Use `complete` with one message ID, an outcome (`completed`, `failed`, `rejected` or `canceled`) and a reply. Give the finding, supporting evidence and limits. |
| Handled notices or answers | Batch their IDs in `messages`. An unanswered request rejects the entire batch. Separate the listed requests and retry only the handled notices and answers. |

Use `item.id` from `inbox` or `data.messageId` from `fetch`. For `{recordId:16,data:{messageId:1}}` use `message:1`. Match the final answer by `replyTo` and sender, since several requests can share one `contextId`.

A send receipt confirms storage. A transport receipt reports submission. An acknowledgement records handling. An outcome reports the recipient’s conclusion. Verify the evidence separately and obtain any required approval.

### Reuse evidence across hosts

- **Local review** — Include the worktree, branch, base commit, path and lines. For uncommitted changes, share the relevant diff or an immutable document when available. A second worktree cannot reconstruct those edits from a commit.
- **GitHub review** — Use a [permalink to the exact commit and lines](https://docs.github.com/en/repositories/working-with-files/using-files/getting-permanent-links-to-files). State what the receiver should verify. A URL part does not fetch content or grant access.
- **Interrupted work** — If record writes are enabled, save a checkpoint with the goal, completed work and next step. Notify the next owner directly. A checkpoint neither sends mail nor transfers a lease.

## Purpose, limits, and retries

`reasoning` is the purpose, up to 512 UTF-8 bytes; it is not private reasoning.
Message parts have no application-level size cap; host delivery can return a `contentOmitted` reference with a continuation when context exceeds its budget. Use an immutable document for reusable evidence with verified content hash and discovery metadata; URL parts are references and are never fetched automatically.
Message `ttlMs` ranges from 1 second to 1 day.
An idempotency `key` identifies unchanged input. Preserve payload, routing, and branch when retrying.
Use a new key for changed content. `contextId` connects progress and final replies.
If Pi reports a failed/timed-out send or record, retain its exposed idempotency key and inspect history; retry unchanged input with that key only when needed.
A committed write can produce a later error. A new tool-call ID creates a different automatic key.

## Topics and shared evidence

`subscribe {"topics":["api"]}` replaces subscriptions; `[]` clears them.
Send `{topic:"api",parts:[{text:"…"}],reasoning}` to current subscribers.
Use `send_message` with `to:"*"` for all current active peers, excluding the sender. Set `replyRequired:true` only when each recipient is expected to return a result.
Check `recipients` before waiting. A zero count means nobody can answer. A retry with the same key preserves the original audience. After confirming a peer is available, send a new request with a new key. If `recipientOffline` is true, the direct message already exists. Check presence and history before sending anything else.

`wake` controls scheduling. Requests default to `action`, notices to `passive`. Final replies use `action` and need no answer. Waking an idle host requires a capable adapter.
`share_document` accepts up to 1 MiB UTF-8; pass large JSON on stdin with `-`. Names are immutable: choose a new name for a revision; an ADR revision sets `supersedes` to the published document it replaces. Usage scopes (request, turn, cumulative) are alternatives, never summed; absent counts are unknown, not zero.

Command forms: [command reference](COMMANDS.md). Uncertain delivery and backups: [operations](OPERATIONS.md).
