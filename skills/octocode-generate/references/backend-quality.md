Load for a service, API, background worker or persistent backend during design and artifact verification. Select only rows required by the PRD; a local stateless tool needs no database, queue, auth provider or observability service by default.

# Backend journeys and lifecycle

Trace caller → validated request/job → authorized state change → response/event → caller recovery. Include the operator's first start, configuration failure and shutdown. A successful route alone does not prove a usable service.

| Boundary | Decide before implementation | Prove against the delivered service |
|---|---|---|
| Contract | Inputs, limits, error/status shape, pagination/order and compatibility for real consumers; choose OpenAPI or another schema only when useful | Valid/invalid input, missing records, boundary values and the consumer's handling of failures; no internal stack traces or secrets in responses |
| Access | For protected operations, establish identity and check action/object/tenant permissions at the service boundary; UI visibility is not authorization | Unauthenticated and unauthorized requests, including another user's object, cannot read or change protected data |
| State change | Transaction/invariant boundary; concurrent edits; duplicate requests/jobs; what a retry means after an uncertain result | Relevant conflicts and retries cannot silently duplicate effects or lose accepted work; returned state matches persisted state |
| Dependencies | Connection/resource ownership, provider-derived limits, cancellation, timeout and retry policy; distinguish blocking work from async request handling | Dependency failure, cancellation and saturation have bounded, observable behavior; retry only operations whose semantics permit it |
| Startup/configuration | Required configuration, safe defaults, secret injection and actionable errors; readiness versus liveness when the host uses them | Fresh start with documented env; missing configuration fails clearly; readiness does not advertise an unusable dependency path |
| Shutdown/jobs | Stop accepting new work, signal cancellation, drain or checkpoint work and release resources within the host's shutdown contract | Send the supported termination signal during work; inspect completion/cancellation and resource cleanup. If jobs must survive process loss, test recovery after abrupt termination too |
| Persistent data | First-run schema/setup, migrations, compatibility during upgrades and a recovery path; backups/restore only when data durability is in scope | Empty-store setup, representative migration and the documented recovery behavior in disposable data; no production migration or destructive reset for a test |
| Operational evidence | Useful structured errors/logs with redaction and correlation; health or metrics only where needed | A failed request/job can be diagnosed without exposing credentials or sensitive payloads; no paid monitoring or telemetry added implicitly |

## Connect the whole flow

Build one real vertical slice before adding endpoints: caller request → domain rule → storage/provider if needed → response → caller feedback. Avoid a green health route standing in for product acceptance. For a UI-backed service, replay the same mutation through the UI and inspect all affected views/cache entries using [state and caching](state-and-caching.md).

Use the existing runtime's integration-test facilities and disposable local dependencies where authorized. Test actual request serialization, routing/middleware and persistence boundaries when those carry the risk; unit mocks alone do not prove wiring. Keep fixture data and secrets separate from the delivered artifact.

Run [build quality](build-quality.md), then start the built server/binary with documented configuration outside development-only helpers. Verify runtime assets, bind/port configuration and a representative failure. Record target, command and evidence; an unavailable database/provider remains unchecked scope, not a passing mock result.

## Source routes

- [OWASP REST Security](https://cheatsheetseries.owasp.org/cheatsheets/REST_Security_Cheat_Sheet.html): endpoint access checks, validation and safe error/log handling; use the sections relevant to the service.
- [Tokio graceful shutdown](https://tokio.rs/tokio/topics/shutdown): detect shutdown, notify participants and wait for them. Use the chosen runtime's equivalent on other stacks.
- [Twelve-Factor disposability](https://www.12factor.net/disposability): draining requests and reentrant jobs; graceful shutdown alone does not cover sudden process loss. Adapt to the actual host and workload rather than copying a universal timeout.

Sources inspected 2026-12-04. These are design/check routes, not a claim that every generated service implements every row.
