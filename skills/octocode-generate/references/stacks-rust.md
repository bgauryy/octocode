# Rust service bases

Load when choosing a Rust HTTP service or application base. These are leads, not performance rankings. Resolve crate versions to released source before copying examples; [starter selection](boilerplates.md) owns license, maintenance and adaptation checks.

| Need | Candidate and official route | Fit / reject criteria |
|---|---|---|
| Small service; no framework conventions required | [Cargo](https://doc.rust-lang.org/cargo/commands/cargo-new.html) + [axum examples](https://github.com/tokio-rs/axum/tree/v0.8.x/examples): `cargo new`, then add axum/Tokio | Start from hello-world; add testing, graceful shutdown, tracing and only required integrations. Reject copying repository manifests unchanged: examples can use relative path dependencies. Match examples to the selected release, not moving main. |
| Service using Actix's application/server model | [Actix Web](https://github.com/actix/actix-web) + [official examples](https://github.com/actix/examples): `cargo new`, then add actix-web | Minimal HTTP server or targeted database/TLS examples. Compare API and middleware fit with axum; no database or SaaS framework is required by the minimal example. |
| CRUD/SaaS conventions, authentication, mailers or jobs | [Loco generator](https://github.com/loco-rs/loco/tree/master/loco-new): install `loco`, then `loco new` | Explicit database, background and asset selections. Database apps couple auth and mailers; no-DB mode omits them. Select in-process async or a durable queue according to requirements. Reject this base when its conventions/removal work exceed the needed features. |
| OpenAPI-focused service | [Poem](https://github.com/poem-web/poem) + [poem-openapi](https://github.com/poem-web/poem/tree/master/poem-openapi) | Separate OpenAPI crate and examples; select compatible released crate versions and only needed UI/features. Do not infer that a version shown on main is published. |
| OpenAPI, TLS or additional HTTP protocol needs | [Salvo](https://github.com/salvo-rs/salvo): minimal `cargo new` example or separately inspected `salvo-cli` | Inspect feature flags and target support for OpenAPI, TLS, HTTP/3 or WebTransport. Prefer the minimal example when a generator adds no required conventions. CLI installation is not required for the library route. |
| Repeatable organization-owned template | [cargo-generate](https://cargo-generate.github.io/cargo-generate/): pinned template repository/revision | A template expander, not a backend framework. Inspect `cargo-generate.toml`, placeholders, Rhai hooks, manifests and CI. Provide values for silent mode and select VCS behavior. Hooks may execute programs; inspect before allowing commands. |

## Compare before generation

- First decide API versus rendered application, persistence, authentication, job durability, OpenAPI/client needs, runtime and deployment target.
- For an open choice, compare a minimal `cargo new` base; preserve a fixed compatible choice. No database, queue, frontend, cloud adapter or orchestration platform is implied by “Rust backend.”
- Inspect the exact template manifest: toolchain/MSRV, features, workspace/path dependencies, native libraries, TLS backend and platform targets. Preserve licenses and required attribution.
- Check actual maintenance: published release/ref, applicable changes/issues and advisories. A recent push alone does not establish quality, compatibility or support.
- Deployment adapters (Lambda, containers or a hosted platform) are separate choices; only add a provider-specific base when that target is required.

## Generation and quality

- Use resolved package versions and release-matched examples. For axum, the minimal example plus official testing/graceful-shutdown/tracing examples are focused source routes, not a whole-repository starter.
- For Loco, inspect current parser choices for database, background and assets; a database-free in-process configuration is available, but it remains a Loco application.
- For templates, pin the source revision, supply explicit placeholders, inspect hooks and select whether to initialize Git. Verify the resulting files before dependency installation.
- Apply the Rust toolchain gates and [backend lifecycle checks](backend-quality.md): startup/config failure, request/response and error contracts, shutdown, timeouts/body limits, and persistence/queue behavior only when included.
- Verify the chosen deployment artifact on its target: binding/ports, configuration and secrets, migrations, signal handling, health/readiness and required native dependencies. Source inspection does not prove execution or latency.
