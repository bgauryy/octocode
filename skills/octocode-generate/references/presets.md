Load after [requirements validation](requirements.md) to find stack candidates for research and starter comparison.

# Stack presets

Defaults are starting candidates. The PRD, existing constraints and [starter comparison](boilerplates.md) decide; do not add auth, billing, databases or services merely because a preset includes them. Take commands from the catalog and confirm them by [research](research.md) before planning.

When two rows fit (a booking SaaS fits both "SaaS" and "bookings"), separate the frontend from the backend choice. Existing or named platforms lead; a booking feature alone does not select a hosted business platform. Without that requirement, take the general web preset matching the requested rendering and record the assumption. Ask only when the remaining backend choice materially changes cost or scope.

| Building | Default | Alternative → when |
|---|---|---|
| SaaS or full-stack web app | Next.js (App Router, TypeScript, Tailwind) + Drizzle + Postgres + Better Auth, or a SaaS boilerplate that already has billing and teams ([boilerplates](boilerplates.md)) | TanStack Start → end-to-end typed routes and server functions; React Router → web-standard loaders on any host; SvelteKit or Nuxt → a Svelte or Vue team |
| Store, bookings, events or CMS site | The general web preset matching its rendering needs, connected to an existing backend when supplied | Wix Headless on its official Next.js or Astro template → a requested managed business platform; Shopify Hydrogen → commerce on Shopify; Sanity or Contentful → hosted content |
| App on an existing backend platform | The platform's SDK in the matching frontend: Base44 (`@base44/sdk`), Firebase, Supabase | — |
| Web, API and mobile sharing code | Turborepo with Next.js and Expo apps and shared packages | Better-T-Stack → choose frontend, backend, ORM and auth in one command |
| Marketing site, blog, docs | Astro (Starlight for docs) | Next.js → the site becomes an app |
| SPA or dashboard on an existing API | Vite `react-ts` + TanStack Router + TanStack Query | Angular → a large team wanting one opinionated framework |
| Batteries-included web monolith | Rails 8 | Laravel 13 → PHP; Django 6 → Python with an admin; Phoenix → realtime on Elixir |
| Mobile app (iOS and Android) | Expo with Expo Router; Firebase or Supabase when it needs a managed backend | Flutter → one Dart codebase that also targets desktop and web; SwiftUI or Jetpack Compose → platform APIs dominate; Capacitor → wrap an existing web app |
| Desktop app | Tauri 2 with a React TypeScript frontend | electron-vite → Node APIs in the main process; Flutter → shared with a mobile app; .NET MAUI → a .NET team |
| Full-stack app with one runtime | Bun: `bun init --react`, with `Bun.serve` routes for pages and API and built-in `sql` | Next.js → SSR, a framework ecosystem and hosting adapters |
| HTTP API or service | Hono on Node.js (the same code runs on Bun, Deno and Workers) | FastAPI → Python; Go `net/http` → one static binary; axum → Rust footprint and latency; ASP.NET Core → .NET; Spring Boot or Ktor → JVM; NestJS → a large TypeScript team wanting modules and DI |
| Edge function or worker | Cloudflare Workers through create-cloudflare, with Hono | Fresh on Deno → Deno Deploy |
| CLI tool | The team's language; otherwise Rust + clap (one static binary) | Go + cobra; Python + Typer; TypeScript on Bun → one executable with `bun build --compile`; TypeScript + tsdown → npm distribution |
| Library or package | TypeScript with tsdown | `cargo new --lib`; `uv init --lib`; `swift package init --type library`; `dotnet new classlib` |
| Browser extension | WXT | — |
| AI app or agent | Next.js + AI SDK | Mastra → multi-step agents and workflows; Python → the team's ML stack |
| MCP server | TypeScript with `@modelcontextprotocol/server` (SDK v2) | Python `mcp` SDK (`MCPServer`) or FastMCP |
| Game | Phaser Vite TypeScript template (2D, web) | Bevy → Rust, 2D or 3D, native |
