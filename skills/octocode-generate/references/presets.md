Load after [requirements validation](requirements.md) to find stack candidates for research and starter comparison.

# Stack presets

These are starting candidates, not universal winners. The PRD, existing constraints and [starter comparison](boilerplates.md) decide; add auth, billing, databases or services only for required behavior. Resolve exact commands and compatible releases through the matching catalog and [research](research.md).

When two rows fit (a booking SaaS fits both "SaaS" and "bookings"), separate the frontend from the backend choice. Existing or named platforms lead; a booking feature alone does not select a hosted business platform. Without that requirement, take the general web preset matching the requested rendering and record the assumption. Ask only when the remaining backend choice materially changes cost or scope.

| Building | Starting candidate | Alternative → when |
|---|---|---|
| SaaS or full-stack web app | Next.js; choose data/auth/UI only for PRD gaps, or a [boilerplate](boilerplates.md) with matching required features | TanStack Start → typed routes/server functions; React Router → loaders/actions and a compatible deployment adapter; SvelteKit or Nuxt → Svelte or Vue |
| Store, bookings, events or CMS site | The general web preset matching its rendering needs, connected to an existing backend when supplied | Wix Headless on its official Next.js or Astro template → a requested managed business platform; Shopify Hydrogen → commerce on Shopify; Sanity or Contentful → hosted content |
| App on an existing backend platform | The platform's SDK in the matching frontend: Base44 (`@base44/sdk`), Firebase, Supabase | — |
| Web, API and mobile sharing code | Turborepo with Next.js and Expo apps and shared packages | Better-T-Stack → choose frontend, backend, ORM and auth in one command |
| Marketing site, blog, docs | Astro (Starlight for docs) | Next.js → the site becomes an app |
| SPA or dashboard on an existing API | Vite with the team's UI framework; add routing/query libraries for demonstrated needs | Angular → a team wanting an integrated framework |
| Batteries-included web monolith | The team's ecosystem: Rails, Laravel, Django or Phoenix | Loco → Rust conventions; compare database, auth, job and deployment assumptions |
| Mobile app (iOS and Android) | Expo with Expo Router; Firebase or Supabase when it needs a managed backend | Flutter → one Dart codebase that also targets desktop and web; SwiftUI or Jetpack Compose → platform APIs dominate; Capacitor → wrap an existing web app |
| Desktop app | Tauri for a web UI with Rust/native commands | Electron → Node APIs in the main process; Flutter → shared with mobile; .NET MAUI → a .NET team |
| Full-stack app with one runtime | Bun when its server/frontend facilities cover the required routes | A web framework → its rendering, routing or deployment conventions are needed |
| HTTP API or service | Existing language/runtime first; Hono or Fastify for a small TypeScript service | FastAPI → Python; Go `net/http` → standard-library service; ASP.NET Core → .NET; Spring Boot or Ktor → JVM; NestJS → modules and DI |
| Rust service | axum for a modular async service; [Rust catalog](stacks-rust.md) compares Actix Web and conventions | Loco → integrated app conventions; Poem/Salvo → their documented OpenAPI approach fits the contract |
| Edge function or worker | Cloudflare Workers through create-cloudflare, with Hono | Fresh on Deno → Deno Deploy |
| CLI tool | Team language and distribution target; standard library for a small command, otherwise [terminal catalog](stacks-terminal.md) | clap, Cobra, Typer or oclif for required parsing/subcommands; prove target packaging instead of assuming a portable static binary |
| Full-screen TUI or interactive terminal | Ratatui for Rust, Bubble Tea for Go, Textual for Python, Ink for React/TypeScript | Clack → short prompts only; a full-screen framework adds no value to a pipe-only command |
| Library or package | TypeScript with tsdown | `cargo new --lib`; `uv init --lib`; `swift package init --type library`; `dotnet new classlib` |
| Browser extension | WXT | — |
| AI app or agent | Next.js + AI SDK | Mastra → multi-step agents and workflows; Python → the team's ML stack |
| MCP server | Official TypeScript or Python SDK at a compatible released version | FastMCP → its higher-level abstractions fit; verify transport and SDK generation in [services](stacks-services.md) |
| Game | Phaser Vite TypeScript template (2D, web) | Bevy → Rust, 2D or 3D, native |
