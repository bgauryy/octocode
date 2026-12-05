Load to find a candidate base matching the PRD. [Starter selection](boilerplates.md) owns comparison, source pinning and quality checks; this is a lead list, not an endorsement or ranking.

# Boilerplate candidates

Sources reviewed 2026-12-04. Every existing entry received an official docs/source check; no starter was installed or built. Resolve the chosen release, license, features, hooks and required services before execution. Prefer the minimal official base when removing extras costs more than adding required behavior.

| Building | Candidate / source | Fit and watch |
|---|---|---|
| Next.js SaaS | [nextjs/saas-starter](https://github.com/nextjs/saas-starter) | Postgres/Drizzle, Stripe, dashboard and cookie-based auth; inspect auth and configure required services. |
| Next.js SaaS | [ixartz/SaaS-Boilerplate](https://github.com/ixartz/SaaS-Boilerplate) | Clerk, teams/roles, i18n and tests; free source excludes Stripe. Distinguish source features from paid editions. |
| Enterprise SaaS | [boxyhq/saas-starter-kit](https://github.com/boxyhq/saas-starter-kit) | SAML/SCIM, audit logs and roles; choose when these requirements justify the integrations and operations. |
| Next.js SaaS | [mickasmt/next-saas-stripe-starter](https://github.com/mickasmt/next-saas-stripe-starter) | Better Auth, Drizzle/Neon and Stripe; confirm free versus paid team/billing modules. |
| Type-safe full stack | [Create T3 App](https://create.t3.gg/en/installation); [Better T Stack](https://github.com/AmanVarshney01/create-better-t-stack) | Select only required frontend/backend/ORM/auth pieces; inspect CLI compatibility and unattended flags. |
| Focused React full stack | [TanStack Start official examples](https://tanstack.com/start/latest/docs/framework/react/getting-started) | A small auth/data example can avoid unrelated features; an example is not a complete SaaS product. |
| Vue marketing/docs frontend | [Nuxt UI SaaS template](https://github.com/nuxt-ui-templates/saas) | Landing, pricing, docs and blog; login is a UI demonstration requiring an auth/backend implementation. |
| Web + mobile monorepo | [create-t3-turbo](https://github.com/t3-oss/create-t3-turbo) | Next.js or TanStack Start variant, Expo, tRPC, Drizzle and Better Auth; choose a web variant and configure its backend for mobile. |
| Web + mobile on managed services | [Convex/Clerk monorepo](https://github.com/convex/turbo-expo-nextjs-clerk-convex-monorepo) | Shared API/package conventions with explicit Convex and Clerk account/configuration needs. |
| React Native conventions | [Ignite](https://github.com/infinitered/ignite); [create-expo-stack / rn-new](https://github.com/roninoss/create-expo-stack); [Obytes](https://github.com/obytes/react-native-template-obytes) | Compare navigation, styling, backend and app workflows against PRD needs; verify unattended flags and SDK alignment. |
| Electron source base | [electron-react-boilerplate](https://github.com/electron-react-boilerplate/electron-react-boilerplate); [vite-electron-builder](https://github.com/cawa-93/vite-electron-builder) | Inspect current build tooling and IPC/preload boundaries. Security intent is not security proof; official electron-vite/Forge generators are in [apps](stacks-apps.md). |
| Tauri with Next.js static export | [tauri-nextjs-template](https://github.com/kvnxiao/tauri-nextjs-template) | Only when static Next.js is wanted; maintainer cautions about its complexity. Do not assume server rendering inside the webview. |
| Python full stack | [full-stack-fastapi-template](https://github.com/fastapi/full-stack-fastapi-template) | FastAPI, React, SQLModel/Postgres and auth; inspect frontend serving and Cloud versus self-hosted Compose. Minimal FastAPI fits a smaller API. |
| AI agent backend | [full-stack-ai-agent-template](https://github.com/vstorm-co/full-stack-ai-agent-template) | Inspect its fastapi-fullstack generator/preset; even minimal includes Postgres, while production adds substantial infrastructure. |
| Rust service/application | [Rust catalog](stacks-rust.md): axum, Actix Web, Loco, Poem, Salvo | Minimal examples versus application conventions or OpenAPI needs; match released crates and avoid workspace-relative manifests. |
| CLI, prompts or full-screen TUI | [Terminal catalog](stacks-terminal.md): clap/Ratatui, Cobra/Bubble Tea, Typer/Textual, Ink/Clack/oclif | Choose interaction and distribution first; a prompt library, parser and full-screen framework solve different needs. |
| Browser extension | [WXT](https://wxt.dev/guide/installation.html); [Plasmo](https://docs.plasmo.com/framework); [TypeScript source starter](https://github.com/chibat/chrome-extension-typescript-starter) | Framework or direct source ownership; inspect browser/manifest targets, permissions and generated quality gates. |
| Headless CMS | [Payload](https://payloadcms.com/docs/getting-started/installation); [Strapi](https://docs.strapi.io/cms/installation/cli) | Payload integrates with compatible Next.js; Strapi is a separate content API/admin. Choose database/hosting explicitly. |
| Commerce/business backend | [Medusa](https://docs.medusajs.com/resources/create-medusa-app); [Wix Headless templates](https://github.com/wix/headless-templates) | Medusa backend and optional storefront; Wix content/commerce/bookings. Distinguish self-managed frontend from [Wix-managed hosting restrictions](https://dev.wix.com/docs/go-headless/wix-managed-headless/about-supported-frameworks). |
| Documentation | [Starlight](https://starlight.astro.build/getting-started/); [Docusaurus](https://docusaurus.io/docs/installation); [VitePress](https://vitepress.dev/guide/getting-started); [Docus](https://github.com/nuxt-content/docus) | Match Astro, React, Vue or Nuxt conventions; VitePress installation precedes init. |
| Documentation app | [Fumadocs](https://www.fumadocs.dev/docs/cli/create-fumadocs-app) | Choose framework/static template and search backend; static templates exclude server-dependent features. |
| React UI source | [shadcn/ui CLI](https://ui.shadcn.com/docs/cli) | Components/configuration for existing or newly initialized apps; no implied auth/data backend. |
| React on Cloudflare | [RedwoodSDK](https://docs.rwsdk.com/getting-started/quick-start/) | Cloudflare target and React server capabilities; retain only when that runtime fits. |
| Resumable web app | [Qwik](https://qwik.dev/docs/getting-started/) | Current starter route; distinguish stable docs/packages from preview-generation examples. |
| Angular full stack | [Analog](https://analogjs.org/docs/getting-started) | SSR defaults and compatible Angular/runtime adapter must fit the app. |
| Composable SSR/SSG | [Vike scaffolder](https://vike.dev/new) and [guide](https://vike.dev/start) | Choose UI framework and integrations; use the command emitted by the official scaffolder. |
| Programmatic video | [Remotion](https://www.remotion.dev/docs) | React video project; check license for the intended commercial use. |

Preview lead: [HonoX](https://github.com/honojs/honox) offers Hono/Vite rendering and islands, but its README declares alpha and permits same-major breaking changes. Use only when that tradeoff is accepted.

## Judge a boilerplate

Map Must features to present/adapt/missing and inspect total addition/removal work, runtime, license, maintenance and required accounts. An active repo or green badge does not establish installability, compatibility or production readiness. No blanket retirement follows from age alone.

For other APIs, libraries and AI services use [services](stacks-services.md); native apps and games use [apps](stacks-apps.md). Follow [starter selection](boilerplates.md) to fetch the approved source without unsolicited repository creation, inspect callers before removing features, preserve attribution, and run applicable [quality checks](build-quality.md).
