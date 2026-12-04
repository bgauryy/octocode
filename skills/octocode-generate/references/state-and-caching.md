Load when the generated interface has reactive state, asynchronous data, mutations, realtime updates or caching. Use during design and implementation, then replay its failure cases during verification. Static content does not require a client store or query library.

# State, reactivity and caching

## Give each value an owner

| Kind | Decision and check |
|---|---|
| Local interaction state | Keep transient input, disclosure and selection near their consumers; lift only shared state. Derive computed values rather than synchronizing duplicate copies. |
| Navigation state | Put shareable filters, sort, pagination and resource identifiers in the route/URL when appropriate. Verify direct links, reload and history without exposing secrets in URLs. |
| Server data | Prefer the framework's data loading/mutation mechanism when it covers the flow. Add a query cache for a demonstrated need; do not mirror its records in a second global store. |
| Async operation state | Represent meaningful states such as idle, pending, success and failure. Preserve inputs and distinguish initial load from background refresh. Avoid contradictory flags and success messages before acknowledgement. |
| Derived view | Update all affected views after a mutation; decide whether to use its returned data, invalidate/refetch, or await a subscription. Trace list, detail, count and summary consumers. |

For React, consult [state structure](https://react.dev/learn/choosing-the-state-structure) and [Effects](https://react.dev/learn/you-might-not-need-an-effect). Derive view data during rendering, handle user actions in events, and reserve Effects for external synchronization with cleanup. Other frameworks use their equivalent reactive primitives; keep the same ownership and lifecycle decisions.

## Design the asynchronous journey

Specify what the user sees while work is pending, which actions remain available and how they recover. Prevent an older response from replacing newer results after rapid searches or navigation; cancel or ignore obsolete requests. Clean up subscriptions and timers. Keep typing and urgent feedback responsive while expensive rendering or background work proceeds.

Use optimistic updates only when failure can be reconciled: define rollback, conflict and final confirmation. Choose retry behavior from operation semantics; an uncertain mutation result is not permission to submit it again blindly. Address duplicate submissions at the server boundary when they could duplicate effects. If realtime behavior is required, specify ordering, reconnect/resync and conflict handling; otherwise do not introduce sockets or polling just to make a UI reactive.

## Cache policy by resource

Distinguish HTTP/browser/CDN, framework render/data/router caches, client query caches and optional service-worker storage. One cache setting does not control the others. For each resource, record owner, key/scope, freshness requirement, reuse policy, invalidation event and stale/offline behavior. Derive lifetimes from acceptable staleness and provider constraints; do not assign one guessed TTL to everything.

| Resource | Policy to decide | Prove |
|---|---|---|
| Versioned static assets | Long-lived reuse when content-addressed URLs change with the content. | Repeat visit reuses assets; a new build requests changed assets. |
| Public changing content | Cache or revalidate according to update frequency and freshness needs; name mutation/publish invalidation. | A change becomes visible within the declared policy; stale results have defined behavior. |
| Personalized/authenticated data | Explicit user/tenant scope and authorization; prevent unintended shared-cache reuse. Use HTTP `private` for browser-only storage, or `no-store` when storage is disallowed. | Different identities cannot see one another's cached data; logout/account switching clears or isolates relevant client caches. |
| Correctness-sensitive writes | The server validates current permissions, capacity/version and invariants; cached UI data cannot authorize the write. | Conflicts, duplicate attempts and failed responses have a safe outcome and consistent visible state. |

HTTP `no-cache` permits storage but requires revalidation before reuse; `no-store` prevents storing that response and does not erase existing application caches. Browser history restoration can reuse a page snapshot: test Back/Forward after mutations and account changes. Add a service worker only for an in-scope offline/PWA need, with an update and stale-data policy.

## Libraries and verification

Choose from [frontend libraries](libraries-frontend.md) only after identifying a gap. Record the framework/platform alternative, compatibility with server rendering and deployment runtime, accessibility where relevant, peer/license constraints, maintenance and client bundle cost. Re-read defaults at the selected version: freshness, garbage collection, retries, refetch triggers and hydration can change behavior. Then use the existing version/security checks.

Replay initial load, background refresh, rapid changes, error/retry, mutation propagation, logout/account switch and reconnect where applicable. Capture the UI and request/cache evidence; passing a component render alone does not establish data consistency.

Sources checked 2026-12-04: [MDN HTTP caching](https://developer.mozilla.org/en-US/docs/Web/HTTP/Guides/Caching); [TanStack Query defaults](https://tanstack.com/query/latest/docs/framework/react/guides/important-defaults); Next.js [caching](https://nextjs.org/docs/app/getting-started/caching) and [revalidating](https://nextjs.org/docs/app/getting-started/revalidating). Read the documentation matching the installed framework version and enabled cache model; do not transfer defaults between versions or cache layers.
