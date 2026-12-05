# Creational CLIs and boilerplates

Load after the initial PRD to establish the base. Preserve a fixed compatible choice; compare candidates only when the choice is open. Select by outcomes and adaptation cost, not popularity or feature count.

1. Preserve a user-selected base and compatible workspace conventions. Find the matching official template/example or creational CLI through [web](stacks-web.md), [apps](stacks-apps.md), [services](stacks-services.md), [Rust services](stacks-rust.md) or [terminal](stacks-terminal.md); compare a maintained [boilerplate](boilerplate-catalog.md) when it meaningfully covers the PRD.
2. Read candidates with [Octocode](octocode-quality.md): implementation, manifest, lockfile, tests/CI, license, lifecycle scripts, auth/data assumptions, deployment runtime and required services. Map each Must feature to present, adapt or missing; estimate removal/migration cost as well as additions. A template's README or green badge is insufficient.
3. Choose the compatible base with the least justified work and risk. A richer starter wins when its features fit; a minimal official CLI wins when removing extras would cost more. A small direct-source program may need only the runtime's standard library and minimal project files; do not add a scaffolder/framework without a useful capability. Record the reason, gaps, effects and source/ref; a fixed choice needs no invented runner-up.
4. Before execution, verify the selected release's non-interactive flags, template/ref support, target-empty behavior and git/install/telemetry hooks. Read the manifest for required engines and deployment adapters; inspect migrations and experimental features that affect the PRD. Use an immutable source when supported; otherwise record the fetched revision and verify it before running hooks. Keep the target empty until approved creation. Never weaken a Must requirement to fit a template.

After creation, inspect what actually arrived and establish [baseline quality](build-quality.md#verify-in-order). Use this skill's templates and hand-written files only for gaps; do not replace working framework configs or add a second formatter/router/test runner by default. Preserve license and attribution when adapting source.

## Ways to create

| Form | Command | Note |
|---|---|---|
| A `create-<name>` package | `npm create <name>@latest <dir> -- <flags>`, `pnpm create <name>`, `yarn create <name>`, `bun create <name> <dir>` | `bun create <name>` runs `create-<name>`; npm needs `--` before flags |
| A framework example | `npx create-next-app@latest --example <example-name or github-url> <dir>` (also `bun create next-app --example …`) | Any public GitHub example works |
| A Turborepo example | `npx create-turbo@latest -e <example-name or github-url> <dir>` | |
| GitHub boilerplate | Use the chosen scaffolder's documented template/ref support or a verified source archive | Inspect hooks first; do not assume its default branch is the approved revision or delete an existing `.git` directory |
| One React component as an app | `bun create ./App.tsx` | Adds Tailwind and shadcn/ui when the component uses them; Bun calls it the Create React App successor |
| GitHub "Use this template" | Creates a repository on the user's account | An outward effect: ask first |

The commands above show invocation shapes, not approved version pins; resolve the chosen command and source in this run and include their effects in the plan.

## Superseded: do not start new projects with these

| Instead of | Use |
|---|---|
| `create-react-app` (deprecated: react.dev, 2025-02-14) | Vite (`react-ts`), a framework, or `bun create ./App.tsx` |
| Remix v2 `create-remix` | `create-react-router` (React Router's framework mode continues Remix v2) |
| `create-svelte` | `sv create` |
| `create-start-app` | `@tanstack/cli create` for a TanStack Start app |
| `create-tsrouter-app` | `@tanstack/cli create --router-only` to preserve a client-only router app |
| `@modelcontextprotocol/create-server` (registry-deprecated) | A released official MCP SDK; [service routes](stacks-services.md#libraries-ai-and-mcp) |
| `loco-cli` | Current [Loco generator](https://loco.rs/docs/reference/cli/): `cargo install loco` |
| `create-llama` ([repository archived](https://github.com/run-llama/create-llama)) | Follow LlamaIndex's current docs rather than treating the archived generator as maintained |
| Electron Forge `--template=vite-typescript` (removed in Forge 8) | `--template=vite --typescript` |
