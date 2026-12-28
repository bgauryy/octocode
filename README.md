# Octocode

<div align="center">
  <img src="https://github.com/bgauryy/octocode/raw/main/packages/octocode-mcp/assets/logo_white.png" width="400px" alt="Octocode Logo">

  [![MCP Community Server](https://img.shields.io/badge/Model_Context_Protocol-Official_Community_Server-blue?style=flat-square)](https://github.com/modelcontextprotocol/servers)
  [![Glama score](https://glama.ai/mcp/servers/bgauryy/octocode/badges/score.svg)](https://glama.ai/mcp/servers/bgauryy/octocode)

  [![Website](https://img.shields.io/badge/Website-007ACC?style=for-the-badge&logo=link&logoColor=white)](https://octocode.ai)
  [![YouTube](https://img.shields.io/badge/YouTube-FF0000?style=for-the-badge&logo=youtube&logoColor=white)](https://www.youtube.com/@Octocode-ai)

</div>

Octocode helps you answer questions about code and show where the answer came from. Trace a caller to its source line, find the pull request behind a change, or check whether an advisory affects the version in your lockfile. Use the same tools in your coding agent over MCP or from the terminal.

[Benchmark](#benchmark) · [Install](#install) · [Tools](#tools) · [Workflows](#how-an-agent-uses-octocode) · [Configuration](#configuration) · [Skills](#skills)

## Benchmark

Across 30 GitHub questions, the agent used **13.1% less uncached input with Octocode v20 than with GitHub CLI** and 23.2% less than with v19. All three averaged **9.9/10** for answer quality, rounded to one decimal. Each setup ran once.

Excluding Q26, a question about Zustand documentation, v20 used **7.5% more** uncached input than GitHub CLI.

For two reads of the same GitHub file, v20 took **36.9% less elapsed time** and **23.6% less CPU time** than default GitHub CLI. Both comparisons use 12-round medians. Cached GitHub CLI was faster in a separate test.

**Octocode v20 returned 58.1% fewer reply tokens than v19 across 11 code research workflows.** It made 39 calls versus 42.

[![Octocode v20 returned 19,196 reply tokens versus 45,851 for v19 across 11 workflows. In 30 GitHub questions v20 used 677,607 uncached input tokens, with mean answer quality of 9.9/10 in both comparisons.](docs/benchmark-comparison.svg)](docs/GH_CLI_VS_OCTOCODE_V20.md)

[Full benchmark and methods](docs/GH_CLI_VS_OCTOCODE_V20.md) · [Scores by question](docs/GH_CLI_VS_OCTOCODE_V20.md#new-results-by-question) · [Local tool timings](docs/GH_CLI_VS_OCTOCODE_V20.md#local-tools-by-task) · [Workflow results](docs/GH_CLI_VS_OCTOCODE_V20.md#workflow-results)

<details>
<summary>See the charts for local tools, all 11 workflows and GitHub reads</summary>

![First and repeat times for local reads, searches, directory trees and TypeScript references. v20 used 50–75% less memory at first reply.](docs/benchmark-local.svg)

![Reply tokens by workflow. Ten workflows returned fewer tokens on v20. The Rust syntax search workflow returned more.](docs/benchmark-workflows.svg)

![For two GitHub reads, v20 took 36.9% less elapsed time and 23.6% less CPU time than default GitHub CLI. Cached GitHub CLI was faster.](docs/benchmark-reads.svg)

</details>

## Install

The Rust binary runs both the MCP server and the CLI. Use `npx -y @octocodeai/octocode-mcp` with Node.js 24.15 or later, or run the standalone `octocode-mcp` binary without Node. Both accept `mcp` for the stdio server and `schema` for CLI discovery. Prebuilt binaries cover macOS on Apple Silicon or Intel, Linux on x64 or ARM64 (glibc, or musl such as Alpine), and Windows on x64 or ARM64. [Native installation](packages/octocode-native/README.md#install)

### Connect your agent over MCP

1. Add Octocode to your client: run `npx -y @octocodeai/octocode-mcp install --enable-local true` and choose a client, or name one, as in `npx -y @octocodeai/octocode-mcp install --ide cursor --enable-local true`. Without `--enable-local true`, the server lists only the GitHub and package tools. To pick a whole tool set instead, add `--preset full` (every tool), `--preset local` (local tools only) or `--preset github` (GitHub tools only). [Tool presets](docs/CONFIGURATION.md#tool-presets)
2. Sign in to GitHub: `npx -y @octocodeai/octocode-mcp auth login`. Without a token, the GitHub tools read public repositories only, at 60 requests an hour, and code search is refused. [What needs a token](docs/AUTHENTICATION.md#what-needs-a-token) · [Sign-in steps](docs/AUTHENTICATION.md#oauth-device-login) · [Other ways to add a token](docs/CONFIGURATION.md#github-token-for-mcp)
3. Restart the client. In a project with a README, ask "Use Octocode to read the first line of README.md." The answer quotes that line.

### Run the CLI

From a project with a README, run this command. The output includes the README's first line.

```bash
npx -y @octocodeai/octocode-mcp localFetch '{"queries":[{"path":"README.md","ranges":[{"startLine":1,"endLine":1}]}]}'
```

Run `npx -y @octocodeai/octocode-mcp --help` for every command. To sign in to GitHub, run `npx -y @octocodeai/octocode-mcp auth login`; `npx -y @octocodeai/octocode-mcp auth status` shows the account in use. [What needs a token](docs/AUTHENTICATION.md#what-needs-a-token)

### One-click installs

The IDE buttons (Cursor, VS Code, VS Code Insiders, Windsurf, Kiro) add the local tools with the GitHub and package tools: their server entry sets `OCTOCODE_ENABLE_LOCAL=true`. Goose and LM Studio are chat apps that open no project, so their buttons add the GitHub and package tools only; to add the local tools there, run `npx -y @octocodeai/octocode-mcp config set local.enabled true`. After any button, sign in with `npx -y @octocodeai/octocode-mcp auth login` and restart the client.

[<img src="https://cursor.com/deeplink/mcp-install-dark.svg" alt="Install in Cursor" height="20">](https://cursor.com/en/install-mcp?name=octocode&config=eyJjb21tYW5kIjoibnB4IiwidHlwZSI6InN0ZGlvIiwiYXJncyI6WyIteSIsIkBvY3RvY29kZWFpL29jdG9jb2RlLW1jcEBsYXRlc3QiXSwiZW52Ijp7Ik9DVE9DT0RFX0VOQUJMRV9MT0NBTCI6InRydWUifX0%3D) [<img src="https://img.shields.io/badge/VS_Code-Install_Server-0098FF?style=flat-square&logo=visualstudiocode&logoColor=white" alt="Install in VS Code">](https://insiders.vscode.dev/redirect/mcp/install?name=octocode&config=%7B%22command%22%3A%22npx%22%2C%22type%22%3A%22stdio%22%2C%22args%22%3A%5B%22-y%22%2C%22%40octocodeai%2Foctocode-mcp%40latest%22%5D%2C%22env%22%3A%7B%22OCTOCODE_ENABLE_LOCAL%22%3A%22true%22%7D%7D)

<details>
<summary>More one-click installs</summary>

[<img src="https://img.shields.io/badge/VS_Code_Insiders-Install_Server-24bfa5?style=flat-square&logo=visualstudiocode&logoColor=white" alt="Install in VS Code Insiders">](https://insiders.vscode.dev/redirect/mcp/install?name=octocode&config=%7B%22command%22%3A%22npx%22%2C%22type%22%3A%22stdio%22%2C%22args%22%3A%5B%22-y%22%2C%22%40octocodeai%2Foctocode-mcp%40latest%22%5D%2C%22env%22%3A%7B%22OCTOCODE_ENABLE_LOCAL%22%3A%22true%22%7D%7D&quality=insiders)
[<img src="https://img.shields.io/badge/Windsurf-Install_Server-1a1a1a?style=flat-square&logoColor=white" alt="Install in Windsurf">](windsurf://mcp/install?name=octocode&config=%7B%22command%22%3A%22npx%22%2C%22type%22%3A%22stdio%22%2C%22args%22%3A%5B%22-y%22%2C%22%40octocodeai%2Foctocode-mcp%40latest%22%5D%2C%22env%22%3A%7B%22OCTOCODE_ENABLE_LOCAL%22%3A%22true%22%7D%7D)
[<img src="https://kiro.dev/images/add-to-kiro.svg" alt="Install in Kiro" height="20">](https://kiro.dev/launch/mcp/add?name=octocode&config=%7B%22command%22%3A%22npx%22%2C%22type%22%3A%22stdio%22%2C%22args%22%3A%5B%22-y%22%2C%22%40octocodeai%2Foctocode-mcp%40latest%22%5D%2C%22env%22%3A%7B%22OCTOCODE_ENABLE_LOCAL%22%3A%22true%22%7D%7D)
[<img src="https://goose-docs.ai/img/extension-install-dark.svg" alt="Install in Goose" height="20">](https://goose-docs.ai/extension?cmd=npx&arg=-y&arg=%40octocodeai%2Foctocode-mcp%40latest&id=octocode&name=octocode&description=Evidence-first%20code%20research%20for%20AI%20agents)
[<img src="https://files.lmstudio.ai/deeplink/mcp-install-light.svg" alt="Install in LM Studio" height="20">](https://lmstudio.ai/install-mcp?name=octocode&config=eyJjb21tYW5kIjoibnB4IiwidHlwZSI6InN0ZGlvIiwiYXJncyI6WyIteSIsIkBvY3RvY29kZWFpL29jdG9jb2RlLW1jcEBsYXRlc3QiXX0%3D)

</details>

## Tools

**16 tools.** With default settings you get 7 tools over MCP and 13 in the CLI. Set `OCTOCODE_ENABLE_LOCAL=true` in the MCP server entry to add the local tools, or choose a whole set with `OCTOCODE_TOOLS_PRESET` (`full`, `local`, `github`), which then overrides every other tool setting. [Tool presets](docs/CONFIGURATION.md#tool-presets) Both interfaces use the same tool names and JSON inputs.

| Task | Tools | Availability |
|---|---|---|
| Find and read local code | `structureSearch` finds files, `localSearch` finds text, and `localFetch` reads the matching lines. | CLI default · MCP opt-in |
| Follow a symbol | `structureSearch` `match` finds code by syntax. `lspSearch` finds definitions, references and callers. | CLI default · MCP opt-in |
| Read GitHub code | `ghSearchRepo` finds repositories. `ghSearchCode` finds code on the default branch. `ghStructure` browses a tree at a ref, and `ghGetFileContent` reads a file there. | Default |
| Trace a change | `ghSearchHistory` finds commits, pull requests and issues. `ghGetHistoryItem` opens their patches or discussions and compares revisions. | Default |
| Look up a package | `artifactSearch` resolves a package version to registry metadata, dependencies and upstream source when available. | Default |
| Explore dependencies | `graphBuild` creates a snapshot. `graphQuery` finds importers, cycles and files a change can affect. | Graph package CLI; its MCP server serves six saved-graph tools (`build_graph`, `query_graph`, `refresh_graph`, `diff_graph`, `check_graph`, `link_graph`) |
| Search a GitHub repository locally | `ghCloneRepo` returns a checkout path for local tools. Requires Git and persistent storage. | CLI default · MCP opt-in |
| Check known vulnerabilities | `securityCheck` looks up advisories for a package version, repository or commit and reports affected ranges and known fixes. | CLI default · MCP opt-in |
| Read by meaning | `clasify` answers questions about files, images and web pages, or filters search results by meaning. | Provider key on both |

Run `npx -y @octocodeai/octocode-mcp schema` to list the tools available in your CLI. For a tool's inputs and examples, try `npx -y @octocodeai/octocode-mcp schema localFetch --view variants`. [Tool reference](docs/OCTOCODE_TOOLS.md)

## How an agent uses Octocode

| Ask your agent | How it can check the answer |
|---|---|
| "Who calls this function?" | Find its declaration with `localSearch` or `structureSearch` `symbols`. Give the file, line and symbol to `lspSearch`, then use `localFetch` to read a returned call site. |
| "What could break if we change this module?" | Run `graphBuild` on the project, then `graphQuery` on that snapshot for importers or impact. Read the affected code before deciding what to test. |
| "Which change introduced this behavior in our dependency?" | Give `artifactSearch` the locked version. For GitHub source, browse the release ref with `ghStructure`, read the file at the returned commit with `ghGetFileContent`, then follow `ghSearchHistory` to the patch in `ghGetHistoryItem`. |
| "Does this advisory affect the version we ship?" | Pass the package ecosystem, name and locked version to `securityCheck`. Check the advisory's affected range and any fixed version against the lockfile. |
| "Which docs or screenshots explain retries?" | Give `clasify` a `localFetch` or `ghGetFileContent` source for a file or image, a URL for a web page, or a supported search query with a predicate. Follow `next.read` when offered to inspect the evidence. |

The GitHub tools only read. To open a pull request, merge, file an issue or rerun CI, use the GitHub CLI. [Find with Octocode, act with `gh`](docs/OCTOCODE_TOOLS.md#find-with-octocode-act-with-gh)

For repeated searches across a remote repository, run `ghCloneRepo` once and give its returned path to local tools. For a paged result, follow the returned `next` call to reach the remaining evidence. [Graph examples](docs/OCTOCODE_GRAPH.md) · [Classification examples and request budgets](docs/OCTOCODE_CLASIFY.md) · [Reading paged results](docs/TOOL_DATA_CONTRACT.md#executable-continuations)

## Configuration

Run `npx -y @octocodeai/octocode-mcp config list` to see effective settings, defaults and sources. Octocode reads project settings from `.octocode/` in its launch directory. CLI and MCP share user settings in the Octocode home, normally `~/.octocode/`. Run `npx -y @octocodeai/octocode-mcp config home` to see its location.

| To enable | Do this once for your user |
|---|---|
| Local tools in MCP | `npx -y @octocodeai/octocode-mcp config set local.enabled true` |
| Graph tools in MCP | Add the [Octocode Graph](packages/octocode-graph/README.md) MCP server, with local tools on |
| Repository cloning in MCP | `npx -y @octocodeai/octocode-mcp config set tools.enableClone true`, with local tools on |
| Advisory lookups in MCP | `npx -y @octocodeai/octocode-mcp config set tools.enableSecurity true` |
| Classification in CLI and MCP | `npx -y @octocodeai/octocode-mcp config set OCTOCODE_TYPESAFE_KEY --stdin` |

Restart MCP after a settings change. [Settings, scopes and workspace permissions](docs/CONFIGURATION.md) · [Which GitHub token wins](docs/AUTHENTICATION.md#github-token-resolution)

## Security

Local tools enforce workspace path rules and redact recognized secrets from text. GitHub and registry lookups contact their respective services. Classification sends selected evidence, including supplied image pixels, to your configured provider. Fresh evaluations can incur charges. [Security and advisory requests](docs/SECURITY.md) · [Storage and caches](docs/STORAGE_AND_LIMITS.md) · [Privacy](PRIVACY.md)

## Skills

Skills give your agent a workflow for a task. Run `npx -y @octocodeai/octocode-mcp skill list` to see the bundled skills and their installation status. To add code research to a Codex project, run this from its root.

```bash
npx -y @octocodeai/octocode-mcp skill install octocode-research --platform codex --project-dir .
```

| What you want to do | Public skills |
|---|---|
| Get set up and investigate code | [octocode-get-started](skills/octocode-get-started/SKILL.md), [octocode-research](skills/octocode-research/SKILL.md), [octocode-debugging](skills/octocode-debugging/SKILL.md) |
| Explore dependencies and visualize a repository | [octocode-graph](packages/octocode-graph/skills/octocode-graph/SKILL.md) |
| Find research gaps, falsify claims and test hypotheses | [octocode-reasoning](skills/octocode-reasoning/SKILL.md), [octocode-critical-inquiry](skills/octocode-critical-inquiry/SKILL.md), [octocode-hypothesis](skills/octocode-hypothesis/SKILL.md) |
| Reconcile team decisions and check for consensus | [octocode-consensus](skills/octocode-consensus/SKILL.md) |
| Evaluate ideas and design changes | [octocode-brainstorming](skills/octocode-brainstorming/SKILL.md), [octocode-engineer](skills/octocode-engineer/SKILL.md), [octocode-rfc-generator](skills/octocode-rfc-generator/SKILL.md), [octocode-generate](skills/octocode-generate/SKILL.md) |
| Review, test and document code | [octocode-pr-review](skills/octocode-pr-review/SKILL.md), [octocode-test-plan](skills/octocode-test-plan/SKILL.md), [octocode-roast](skills/octocode-roast/SKILL.md), [octocode-documentation](skills/octocode-documentation/SKILL.md) |
| Research the web or operate a browser | [octocode-scraping](skills/octocode-scraping/SKILL.md), [octocode-browser-tools](packages/octocode-browser-tools/skills/octocode-browser-tools/SKILL.md) |
| Build agent workflows and coordinate work | [octocode-agentic](skills/octocode-agentic/SKILL.md), [octocode-skills](skills/octocode-skills/SKILL.md), [octocode-workflows](skills/octocode-workflows/SKILL.md), [octocode-orchestrator](skills/octocode-orchestrator/SKILL.md), [octocode-messages-proxy](skills/octocode-messages-proxy/SKILL.md) |

[Skill descriptions and installation options](skills/README.md)

## Documentation

[User guides and reference](docs/README.md) · [CLI](docs/OCTOCODE_CLI.md) · [MCP client setup](docs/OCTOCODE_MCP.md) · [Configuration](docs/CONFIGURATION.md) · [Tool catalog](docs/OCTOCODE_TOOLS.md) · [Autonomous research](docs/OCTOCODE_ORCHESTRATION.md) · [Language support](packages/octocode-native/docs/engine/SUPPORTED_LANGUAGES_AND_FEATURES.md)

[VS Code extension](packages/octocode-vscode/README.md) · [Claude Code plugin](packages/octocode-claude-plugin/README.md) · [Codex plugin](packages/octocode-codex-plugin/README.md) · [Benchmarks](packages/octocode-benchmark/README.md) · [Contributing](AGENTS.md) · [MIT license](LICENSE)
