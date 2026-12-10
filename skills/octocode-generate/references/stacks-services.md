# Service, library and AI stacks

Load for an API, server-rendered monolith, published library, AI service or MCP server. For Rust services, load [Rust choices](stacks-rust.md); terminal projects use [terminal choices](stacks-terminal.md).

These are candidate routes. Resolve a maintained release and inspect its generator parser, manifest and templates before choosing flags. Record runtime requirements, generated infrastructure and quality gaps; [research](research.md) and [starter selection](boilerplates.md) own that check.

## APIs and services

| Candidate | Official starting route | Fit / watch |
|---|---|---|
| Hono | [create-hono](https://github.com/honojs/create-hono): `npm create hono@latest` with an explicit runtime template | Small TypeScript HTTP service; match Node, Bun, Deno or Worker adapters to deployment. Inspect generated scripts before adding test/lint lanes. |
| Fastify | [fastify-cli](https://github.com/fastify/fastify-cli): `generate` with the selected release's TypeScript option | Node service with plugins/routes; generator and dependency installation are separate. Inspect tests and module format. |
| NestJS | [CLI / first steps](https://docs.nestjs.com/first-steps): `nest new` | Structured TypeScript application; explicitly select module system, package manager, Observe, skills, dependency installation and Git behavior from the chosen CLI's options. |
| Bun | [bun init](https://bun.sh/docs/runtime/templating/init): `bun init -y` | Bun runtime and built-in test/type/lint tooling; verify the installed release's `check`, `lint`, `fmt` and compile capabilities, generated assistant files, and deployment target. |
| Deno | [deno init](https://docs.deno.com/runtime/reference/cli/init/): choose server or library mode | Runtime-native HTTP and built-in gates; distinguish `--serve` from `--lib`, permissions and deployment assumptions. |
| FastAPI | [uv integration](https://docs.astral.sh/uv/guides/integration/fastapi/): unpackaged `uv init`, then add FastAPI's standard extra | Small Python API without a frontend/database by default. Create the application module; `fastapi dev` is a development route. See full-stack leads only when their extra features are required. |
| Go | [modules](https://go.dev/doc/modules/managing-dependencies) + [net/http](https://pkg.go.dev/net/http): `go mod init <module>` | Standard-library service; add routing, lifecycle, tests and only required persistence. Module initialization alone does not generate an API. |
| Rust | [Rust service choices](stacks-rust.md) | Compare minimal axum/Actix Web, Loco conventions and OpenAPI-focused Poem/Salvo before choosing a template. |
| ASP.NET Core | [SDK templates](https://learn.microsoft.com/en-us/dotnet/core/tools/dotnet-new-sdk-templates): `dotnet new webapi`, `web`, `worker` or `grpc` | Pick the application shape and SDK first; inspect template help, pin SDK with `global.json`, and keep tests beside application directories. |
| Spring Boot | [Initializr metadata](https://start.spring.io/metadata/client) → `starter.zip` | Explicit language, build DSL, Java target and required dependencies. Use an exact offered stable Boot ID; a wildcard such as `4.2.x` is not a selected release. |
| Ktor | [ktor-cli](https://github.com/ktorio/ktor-cli): `ktor new <name>`; [web generator](https://start.ktor.io) | Kotlin service with selected engine/plugins; generation calls a remote service. Inspect build/test files and add missing static checks. |

## Web monoliths

| Candidate | Official starting route | Fit / watch |
|---|---|---|
| Rails | [Rails generator](https://github.com/rails/rails/tree/main/railties/lib/rails/generators/rails): `rails new` | Integrated server-rendered application. Select database and deployment/CI additions explicitly; inspect generated security/lint checks and action pins at the selected release. |
| Laravel | [installer](https://github.com/laravel/installer): `laravel new` | PHP monolith with optional frontend starter kits. Choose database, tests, Boost and Node installation explicitly; add required static analysis. |
| Django | [official tutorial](https://docs.djangoproject.com/en/stable/intro/tutorial01/): uv environment + Django `startproject` | Python monolith/admin/ORM; select production server and test/static-analysis lanes. Read runtime compatibility for the chosen release. |
| Phoenix | [phx.new](https://github.com/phoenixframework/phoenix/blob/main/installer/lib/mix/tasks/phx.new.ex) | Elixir application; choose database/assets requirements and installation mode. Inspect generated precommit tasks and add missing lint. |

## Libraries, AI and MCP

| Candidate | Official starting route | Fit / watch |
|---|---|---|
| TypeScript library | [create-tsdown](https://github.com/rolldown/tsdown/tree/main/packages/create-tsdown): choose `default`, `minimal` or a framework template | Check the selected release's Node engines; validate exports, declarations, packed files and consumers with publint/Are the Types Wrong where applicable. |
| Other libraries | `cargo new --lib`; `uv init --lib`; Swift `package init` library mode; `dotnet new classlib`; `go mod init` | Use each toolchain's published-library workflow and native tests. Check VCS initialization, package metadata and distribution contents; no service framework is required. |
| AI SDK | [getting started](https://ai-sdk.dev/docs/getting-started) → existing web/backend framework example | Add only the needed UI/Core/provider packages. Next.js is one route; Node HTTP, Hono, Fastify and Nest examples are also available. Choose provider credentials and streaming deployment behavior explicitly. |
| Mastra | [create CLI source](https://github.com/mastra-ai/mastra/blob/main/packages/cli/src/commands/create/command.ts): `npm create mastra@latest` | TypeScript agents/workflows; choose empty/template/provider mode and inspect skill/Git/install/analytics behavior before running. |
| MCP TypeScript | [official SDK](https://github.com/modelcontextprotocol/typescript-sdk): selected release's first-server example | Match imports and packages to the SDK release; choose stdio or HTTP transport. Inspect framework middleware and schema compatibility instead of copying old SDK examples. |
| MCP Python | [official SDK](https://github.com/modelcontextprotocol/python-sdk) or separately evaluated FastMCP | Match `MCPServer`/FastMCP imports and CLI tooling to the installed SDK line. Choose transport; test tool schemas, failures, lifecycle and stdout discipline for stdio. |
