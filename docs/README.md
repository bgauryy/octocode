# Octocode user guides

Start with a local file from your terminal or coding agent: [install Octocode and run your first read](../README.md#install), or walk through [worked agent examples](../README.md#how-an-agent-uses-octocode).

## Get started, connect, and configure

| Task | Guide |
|:--|:--|
| Connect a coding agent over MCP, choose presets, or troubleshoot startup | [MCP server](OCTOCODE_MCP.md) |
| Run tools, schemas, language servers, and skills from a terminal or script | [CLI](OCTOCODE_CLI.md) |
| Configure settings, `.octocoderc`, `.env` files, workspace trust, and presets | [Configuration](CONFIGURATION.md) |
| Sign in to GitHub, configure GitHub Enterprise, or wire MCP and registry tokens | [Authentication](AUTHENTICATION.md) · [GitHub token for MCP](CONFIGURATION.md#github-token-for-mcp) |
| Upgrade from v19, review breaking changes, and inspect v20 benchmarks | [Octocode 20](V20.md) · [v20 vs v19 and `gh`](GH_CLI_VS_OCTOCODE_V20.md) |

## Research tools and result contracts

| Task | Guide |
|:--|:--|
| Choose between text, AST, LSP, GitHub, history, package, and advisory tools | [Tool reference](OCTOCODE_TOOLS.md) |
| Build a repository graph and query callers, hubs, cycles, co-change, or impact | [Code graph](OCTOCODE_GRAPH.md) |
| Filter search results by meaning or evaluate questions over unread files | [Classification](OCTOCODE_CLASIFY.md) |
| Batch `queries`, follow `next` / `next.*` continuations, and handle `errorClass` | [Read tool results](TOOL_DATA_CONTRACT.md) |

## Autonomous research and multi-agent systems

| Task | Guide |
|:--|:--|
| Architect a multi-agent research system (gate, hub, worker lanes, caching, memory, verification) | [Autonomous research on Octocode](OCTOCODE_ORCHESTRATION.md) |
| Load a standalone context-engineering cheat sheet and thinking prompt for KV caching, MCP/skills, memory, topologies, safety, and evals | [Agentic systems cheat sheet](OCTOCODE_AGENTIC_CHEAT_SHEET.md) |
| Coordinate local coding-agent sessions with durable mail, shared docs, records, and path leases | [Agents communication](../packages/octocode-agents-communication/README.md) |
| Inspect live DOM, network/HAR traffic, console errors, and coverage in Chrome | [Browser tools](../packages/octocode-browser-tools/README.md) |
| Install reusable research, orchestration, workflow, review, and debugging skills | [Agent skills](../skills/README.md) |

## Storage, security, and privacy

| Task | Guide |
|:--|:--|
| Inspect `~/.octocode`, choose `disk` versus `memory` storage, or clear caches | [Storage and caches](STORAGE_AND_LIMITS.md) |
| Review file-access boundaries, secret redaction, LSP trust, and network egress | [Security](SECURITY.md) · [Privacy](../PRIVACY.md) |

## Languages, editor plugins, and benchmarks

- [Cold hover with 64 MCP clients](../packages/octocode-benchmark/results/lsp-latency/fleet.md) · [Shared servers and dependency caches](CONFIGURATION.md#language-servers-lsp-serversjson)

- **Language support:** [Supported grammars and features](../packages/octocode-native/docs/engine/SUPPORTED_LANGUAGES_AND_FEATURES.md) · [Language server setup](OCTOCODE_CLI.md#language-servers)
- **Editor and agent plugins:** [VS Code extension](../packages/octocode-vscode/README.md) · [Claude Code plugin](../packages/octocode-claude-plugin/README.md) · [Codex plugin](../packages/octocode-codex-plugin/README.md)
- [Octocode v20 benchmark](GH_CLI_VS_OCTOCODE_V20.md) · [Run the benchmark](../packages/octocode-benchmark/SKILL.md) · [Separate 20-question study](../packages/octocode-benchmark/results/README.md)
