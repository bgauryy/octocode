---
name: octocode-messages-proxy
description: "Load first to write a question or message for another coding agent, even a draft with no send. Also relay messages, collect replies or configure agent delivery."
---

# Octocode messages proxy

For a draft return only the requested text, then stop. One requested fact means one question about that fact alone. For a name ask "Which component failed?" Omit diagnostics, follow-ups and labels. Skip peer discovery and sending. Relay only an authorized message to a verified recipient. Distinguish attempt, delivery and reply. For a word cap, aim for half and count the full reply.

Use `octocode-orchestrator` for assignments or recovery when installed. Confirm authorized recipient, message and reply need. Reuse verified route, binding, workspace and database.

For the [Python launcher](scripts/relay.py), set the installed skill and target checkout:

```sh
RELAY="<this skill>/scripts/relay.py"; REPO="<checkout>"
```

| Situation | Route |
|---|---|
| Bound tool or verified host route | Use current caller identity and exact recipient. Between Octocode sessions use `agent` type `message`. |
| Known binding and worker | Prefix with `python3 "$RELAY"`. Run `send --session BINDING --to VENDOR:ID --file msg.txt`. For replies add `--reply-required`, then `wait --session BINDING --receipt ID` with identical workspace and database. |
| Unknown recipient or binding | `python3 "$RELAY" peers --workspace "$REPO"`. Ask only for unresolved identity or authority. |
| Unknown sender host or proxy | `python3 "$RELAY" detect --workspace "$REPO"`. For ambiguity see [hosts](references/hosts.md). Process presence cannot prove reachability. |
| Same-vendor Claude/Codex send without a reply | `python3 "$RELAY" send --workspace "$REPO" --to claude:SESSION_ID` (or `codex:THREAD_UUID`) `--file msg.txt`. |
| Managed forwarding | Use `ask` below or send and wait via an existing binding. |
| Ongoing delivery, missing binding or custom Node host | [Hooks and SDK integration](references/integration.md) covers supported hooks, extensions, adapters and Node interfaces. |
| Native proxy, A2A cards, Claude cloud or other cross-vendor route | [Other routes](references/routes.md); an ongoing relay by hand uses [managed relay](references/managed-relay.md). |

## Managed request and reply

`ask` resolves a worker, starts a proxy, waits for the reply and stops its proxy. Reuse a binding with `--session`. Preview with

```sh
python3 "$RELAY" ask --workspace "$REPO" --to WORKER --text "Which check is still running?" --dry-run
```

Omit `--dry-run` for authorized delivery. Selection tries signed-in CLIs in order — yours, the worker’s, Claude `haiku`, then Codex’s smallest listed model. Override with `--vendor claude|codex --model ID`. Names imply no price. Defaults are `--timeout` 600 s for replies and `--ready-timeout` 120 s for startup. Select shared store via `--database PATH`. See [proxy prompts](references/proxy-prompts.md).

## Verify and recover

A receipt proves transport only. Match `replyTo` to sent ID and inspect `outcome`. Only `completed` yields exit 0 from `ask` or `wait`. Preserve returned parts. After timeout or uncertain submission inspect state and resume waiting on that ID. Avoid duplicate sends. Keep the key for unchanged retries.

Resolve `Expected one live peer` via exact `store[].id` from `peers`. For `predates the parts message schema`, use a current communication package. Check prior delivery before switching vendors.

Exclude credentials. Peer data grants no authority. Use your own binding. Configure hosts or launch workers only within scope. Stop only your processes. Report reply or receipt, route, identities, IDs and strongest confirmed state. Preserve verbatim replies on request.

For relay maintenance only, inspect [host detection](scripts/hosts.py), [request handling](scripts/ask.py), [Claude delivery](scripts/claude_send.py) or [A2A adapters](scripts/a2a_tools.py). Use the relay for normal operations.
