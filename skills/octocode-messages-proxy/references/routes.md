Load when resolving a missing store binding or selecting a native proxy, A2A Agent Cards, a Claude cloud proxy, or another cross-vendor route. Reuse an already verified route for a known peer. Ongoing host integration uses [hooks and SDK integration](integration.md); an ongoing relay by hand uses [managed relay](managed-relay.md).

# Other routes

## Bind a missing worker

Store messaging needs the worker's own host binding. A verified native route can still serve a supported one-off exchange. To establish ongoing store delivery, follow [integration](integration.md): generated lifecycle hooks, a host extension/native adapter, or the package's Node SDK, depending on what the host supports. The operator's identity is not the worker's identity.

Use the exact binding emitted by that host. If it is unknown, `python3 "$RELAY" peers --workspace "$REPO"` lists live store peers. A binding can send and wait directly; use `ask` when a forwarding model is needed. Start a new worker only when the task calls for one.

## Native, A2A and cloud

For a launcher failure, inspect the helper for the route that failed: [host detection](../scripts/hosts.py), [managed request and reply](../scripts/ask.py), [Claude direct send](../scripts/claude_send.py) or [A2A delivery](../scripts/a2a_tools.py). Run the relay launcher for normal use.

| Need | Run / check |
|---|---|
| Cross-vendor one-off send without a reply | `python3 "$RELAY" send --workspace "$REPO" --to VENDOR:ID --session "$OPERATOR" --file message.txt` (any store vendor; optional `--reply-required --context ID --key KEY`). |
| Ongoing same-vendor native proxy | `python3 "$RELAY" start --native --worker-vendor "$VENDOR" --workspace "$REPO" --task "$TASK"`. A separate session, not a member of the operator's team; use the managed route for durable reply correlation. |
| Native discovery | Claude: `claude agents --cwd "$REPO" --json`, then `ListAgents`/`SendMessage`. Codex: `codex agents` is an interactive roster; `codex queue --thread "$THREAD_ID" --message "$TEXT"` queues to a verified UUID with that thread's model. Octocode: `agent` type `coordinate` `list`. |
| A2A peers with operator-supplied Agent Cards | Needs `uv` and the official `a2a` CLI: `python3 "$RELAY" start --card "worker=$CARD_URL" --once --deliver worker message.txt`. Repeat `--card` per peer; use `--task "$TASK"` instead of `--deliver` for conversational routing; omit `--once` for an interactive relay. Keep returned task/context IDs and artifacts; inspect the existing task after an uncertain send. |
| Explicitly requested Claude cloud proxy | `python3 "$RELAY" start --cloud --vendor claude --workspace "$REPO" --task "$TASK"`; the repository may be uploaded. Queue follow-ups with `claude -p --output-format json --cloud "$CLOUD_ID" "$FOLLOW_UP"`; inspect the session for the worker's reply. Codex cloud is not a relay interface here. |

For an unfamiliar or changed native/cloud interface, inspect the selected CLI's installed help. Keep local thread, cloud, Octocode and A2A task IDs distinct. Remote Control workers run on their original machine; use the account's remote tools for cross-machine discovery. Native queues and socket writes are receipts, not completion. Surface receiver permission or trusted-device holds; never bypass them. For protected A2A peers use the CLI's scoped credential helper; keep credentials out of messages and card URLs. Save a receipt only when requested, at the named destination or `<workspace>/.octocode/octocode-messages-proxy/`.
