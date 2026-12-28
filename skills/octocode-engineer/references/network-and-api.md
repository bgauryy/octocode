Load when designing or auditing HTTP/REST APIs, SSE/WebSocket channels, TLS/DNS/connection pools, cookies, CORS, or browser security headers.

# Network, HTTP/SSE/WebSockets, APIs and browser security

## HTTP semantics and additive API evolution

- **Methods, status & caching:** Keep `GET`/`HEAD` side-effect free; retry `POST`/`PATCH` only with an idempotency key; never return `200` with an error body (`4xx` caller, `409`/`412` CAS `ETag`/`If-Match` conflict, `429`/`503` + `Retry-After`). Mark personalized responses `Cache-Control: private` or `no-store` (or set `Vary`) so shared caches never cross-serve user data; use `307`/`308` when preserving method/body across redirects, and strip `Authorization` on cross-origin redirects.
- **API contracts:** Evolve additively (optional fields, new endpoints; upcast old stored records on read), return RFC 9457 Problem Details (`code`, `message`, `field`, retryability), paginate with opaque cursors over a unique tie-broken sort key, and cap request body, header size, and slow-read timeouts; reject CR/LF in headers and ambiguous `Content-Length` + `Transfer-Encoding` framing.

## SSE, WebSockets, TLS, DNS and connection pools

- **SSE vs WebSocket:** Prefer **SSE** (`text/event-stream`, `Last-Event-ID` resume, proxy buffering off) for one-way server push; use **WebSocket** for bidirectional low-latency messaging — validate `Origin` + auth at upgrade (browsers attach cookies without CORS!), avoid long-lived tokens in URLs, send ping/pong inside proxy idle windows, and bound per-socket outbound queues.
- **Pools, timeouts & SSRF:** Reuse keep-alive/HTTP2 pools sized by Little's law with **client idle timeout shorter than server/proxy timeouts**; set separate DNS, connect, TLS, TTFB, and chunk-idle timeouts (never one total timeout on a stream). Verify TLS chains/hostnames always; defeat **DNS rebinding/SSRF** by resolving once, checking every resolved IP against private/link-local deny lists, and connecting to that pinned IP.
- **Quick probe:** `curl -sS -o /dev/null -w 'dns %{time_namelookup} tcp %{time_connect} tls %{time_appconnect} ttfb %{time_starttransfer} total %{time_total}\n' "$url"`.

## Cookies, sessions and browser security headers

- **Session cookies:** Default to `__Host-` prefix (`Secure; HttpOnly; SameSite=Lax; Path=/`, no `Domain`), rotate session IDs on login/privilege change, keep payloads small (`<= 4 KiB`), and enforce anti-CSRF tokens or `Origin`/`Sec-Fetch-Site` checks on all state-changing routes.
- **Headers:** `CORS` allowlist explicit origins (`Vary: Origin`, never `*` or reflected arbitrary `Origin` with `Access-Control-Allow-Credentials: true`, reject `null` origin); `Content-Security-Policy` with script nonces/hashes + `frame-ancestors`; `Strict-Transport-Security`; `X-Content-Type-Options: nosniff`; `Referrer-Policy`.
