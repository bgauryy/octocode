# CDP proxy

`proxy` multiplexes one open browser (`--port`) across multiple simultaneous CDP clients (a second agent, custom debugger UI, or external script) while this package continues driving it.

```
proxy start  --port <browser port> [--listen-port <port>] [--log]
proxy status --port <browser port>
proxy stop   --port <browser port>
```

`start` spawns a background daemon and prints the secret WebSocket URL once (`status` never prints it; persisted mode `0600` in `<workspace>/.octocode/octocode-browser-tools/tmp/browser-state/cdp-proxy-<port>.json`):

```
ws://127.0.0.1:<listenPort>/<token>
```

## Guarantees

| Property | Behavior |
| --- | --- |
| Loopback binding | Binds `127.0.0.1` and `::1` only (`--listen-port` omitted selects a free port). |
| Token & origin gate | Requires the 128-bit URL-path token and rejects plain HTTP, non-loopback `Host`, or non-loopback `Origin` headers with `HTTP 403`. |
| ID & event routing | Remaps per-client message IDs transparently; routes `sessionId`-scoped events to owning clients and broadcasts browser-level events. |
| Lifecycle & `--log` | Survives individual client disconnects and exits on `proxy stop`, `cleanup`, or browser exit. `--log` writes `{ts, client, method, sessionId, ok, durationMs}` JSONL (never params/results) under `tmp/proxy-captures/` (mode `0600`). |

## Example

```bash
octocode-browser-tools /cli open --port 9222 --headless true
octocode-browser-tools /cli proxy --action start --port 9222 --log true   # prints the ws:// URL once
# any CDP client: connect to that URL, send {"id":1,"method":"Browser.getVersion"}
octocode-browser-tools /cli proxy --action status --port 9222
octocode-browser-tools /cli proxy --action stop --port 9222
```
