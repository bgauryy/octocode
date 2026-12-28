# Web, edge and monorepo stacks

Load for browser apps, web servers, edge runtimes and JavaScript monorepos. These are candidate routes, not a ranking. Official docs and selected source spans were checked on 2026-12-04; no scaffold was executed. Read the selected release's CLI parser before constructing a non-interactive command: template, package manager, installation, Git, agent files and deployment are separate choices. `<dir>` is the target folder; [ways to create](boilerplates.md#ways-to-create) covers package managers.

## Application frameworks

| Candidate | Official starting route | Fit / watch |
|---|---|---|
| Next.js | [create-next-app](https://nextjs.org/docs/app/api-reference/cli/create-next-app): `npx -y create-next-app@latest <dir>` | React full stack. `--yes` can reuse saved preferences; select router, linter and other choices explicitly. Inspect generated scripts before adding gates. |
| React Router, framework mode | [Installation](https://reactrouter.com/start/framework/installation): `npx -y create-react-router@latest <dir>` | React routing with server rendering and ready-to-deploy template choices. Pick a template for the intended runtime; inspect its quality scripts. |
| TanStack Start | [Getting started and examples](https://tanstack.com/start/latest/docs/framework/react/getting-started): `npx -y @tanstack/cli@latest create <dir>` | Typed routing with server functions; official examples cover focused auth/data needs. Select toolchain and deployment add-ons. Check feature-specific stability separately from framework stability. |
| Nuxt | [create nuxt](https://nuxt.com/docs/4.x/api/commands/init): `npm create nuxt@latest <dir>` | Vue full stack with optional modules. `--gitInit` creates Git; `--no-gitInit` skips it. Select modules and package manager explicitly. |
| SvelteKit | [sv create](https://svelte.dev/docs/cli/sv-create): `npx -y sv create <dir>` | Svelte application with selected add-ons. Choose lint, format and test additions; package-manager selection can be separate from installation. |
| Solid / SolidStart | [create-solid source](https://github.com/solidjs-community/solid-cli/tree/main/packages/create): `npm create solid@latest <dir>` | Choose a Solid SPA, SolidStart app or library deliberately. Check the chosen generation's Node requirement and deployment plugins; do not mix SolidStart deployment instructions across generations. |
| Angular | [ng new](https://angular.dev/cli/new): `npx -y @angular/cli@latest new <name>` | Angular workspace and applications. Select SSR, styles and AI configuration; confirm the generated test runner and lint setup. |
| Better T Stack | [CLI source](https://github.com/AmanVarshney01/create-better-t-stack/tree/main/apps/cli): `npx -y create-better-t-stack@latest <dir>` | Compose frontend, backend, database and auth when those choices are required. Validate combination constraints; lint comes from selected add-ons. Published CLI telemetry is on by default; `BTS_TELEMETRY_DISABLED=1` opts out. |

## SPA and content sites

| Candidate | Official starting route | Fit / watch |
|---|---|---|
| Vite | [Getting started](https://vite.dev/guide/): `npm create vite@latest <dir>` | Browser app with a chosen UI framework or vanilla TypeScript. Select the template; inspect its scripts rather than assuming all templates share React's lint configuration. |
| Vite+ | [Create](https://www.viteplus.dev/guide/create): `npm create vite-plus@latest -- vite:application --directory <dir>` | Application/library/monorepo with a coordinated toolchain. First argument is the template. Review any dependency-build approvals and map its checks into project gates. |
| Astro | [Install](https://docs.astro.build/en/install-and-setup/): `npm create astro@latest <dir>` | Content sites with selected interactive UI integrations. Pick a content template or Starlight for docs; add the checks the template lacks. |

## Edge and extensions

| Candidate | Official starting route | Fit / watch |
|---|---|---|
| Cloudflare Workers | [C3 guide](https://developers.cloudflare.com/workers/get-started/guide/): `npm create cloudflare@latest -- <dir>` | Worker or framework app targeting Cloudflare. Keep deployment an explicit decision; browser opening applies after deployment. Template-specific scripts differ. |
| Hono | [Platform starters](https://hono.dev/docs/getting-started/basic); [service catalog](stacks-services.md#apis-and-services) | Web-standard API/router with an entry point for the chosen runtime; select Workers, Bun, Deno or Node intentionally. |
| Fresh | [Getting started](https://fresh.deno.dev/docs/getting-started): `deno run -Ar jsr:@fresh/init "$dir"` | Deno application with server rendering and islands. Set `dir` to the new project directory and review the broad permissions before running the initializer. |
| WXT | [Installation](https://wxt.dev/guide/installation.html): `npx -y wxt@latest init <dir>` | Browser extension with a chosen UI template. Confirm browser/manifest targets and add applicable lint/test gates. |

## Monorepos

| Candidate | Official starting route | Fit / watch |
|---|---|---|
| Turborepo | [create-turbo](https://turborepo.com/docs/reference/create-turbo): `npx -y create-turbo@latest <dir>` | Several JS packages sharing tasks. Choose the example before accepting its framework and Node requirements. |
| Nx | [create-nx-workspace](https://nx.dev/docs/reference/create-nx-workspace): `npx -y create-nx-workspace@latest <name>` | Workspace templates and project generators. Choose the template, quality tools, agent setup and Nx Cloud policy explicitly; `skip` is a Cloud choice. |

Run `verify-project.mjs` per app/package, or provide a root task covering all applicable packages. Superseded entry points: [boilerplates](boilerplates.md#superseded-do-not-start-new-projects-with-these).
