# Privacy policy

**Effective date:** January 18, 2026 (updated for Octocode 20)

## 1. Overview

Octocode ("we", "us", or "our") is an open-source project committed to protecting developer privacy. This policy explains how data is handled across the `octocode-mcp` CLI and MCP server, `@octocodeai/octocode-graph`, and the VS Code extension.

## 2. Data collection and classification

Octocode collects no remote telemetry or usage events from the CLI, MCP server, graph package, or VS Code extension.

### What stays on your machine
- **Local runtime state**: Settings (`.octocoderc`, `.env`), encrypted GitHub sign-ins (`credentials.json` and `.key`), cloned or materialized repositories, language-server workspaces and symbol outlines, cached provider replies, and resumable continuation state are stored locally under your Octocode home or workspace `.octocode/` directory.
- **Authentication data you provide**: Tokens and API keys you configure stay in your local environment, `.env` files, encrypted Octocode credential store, or OS keychain.

### What we do not collect
- **Source code**: Local tools read and index files on your machine and return the requested evidence only to your CLI caller or MCP client. When you enable `clasify`, selected evidence and questions are sent to your configured classification provider. [Classification egress](docs/SECURITY.md#classification-egress)
- **Secrets and environment variables**: Octocode maintainers never receive your API keys, tokens, or environment variables, and recognized secrets are redacted from text results before they reach the calling agent.
- **Personal information**: Octocode collects no names, email addresses, or analytics through product usage reporting.

## 3. Legal basis (GDPR and CCPA)

For users in the EEA, UK, and California, all runtime state remains on your machine unless you run a tool or skill that contacts an external service—such as GitHub, a package registry, OSV and deps.dev (`securityCheck`), your configured classification provider (`clasify`), or a search or scraping API key you configured for a skill. Those services process requests under their own terms and privacy policies. [Outbound requests](docs/SECURITY.md#what-leaves-your-machine)

## 4. Data retention

Octocode retains no remote usage records. Local credentials, settings, caches, clones, and graph snapshots have separate local lifetimes and cleanup commands (`octocode-mcp cache clear`, `octocode-mcp auth logout`). [Storage and caches](docs/STORAGE_AND_LIMITS.md)

## 5. Consent and data disputes

### External services
You control which credentials, endpoints, and optional tools are enabled. Preview supported outbound queries locally with `preview: true` before sending a live request. [Preview an outbound query](docs/SECURITY.md#preview-an-outbound-query)

### Right to contest
If you believe data has been handled in a way that violates this policy or applicable privacy law (such as GDPR or CCPA), you can contest our practices:

1. **Email:** Contact bgauryy@octocodeai.com with the subject "Privacy Contest."
2. **Details:** Describe the command, tool, or extension version involved.
3. **Resolution:** We acknowledge contests within 72 hours and provide a written resolution within 15 business days.

## 6. Your rights

Under applicable privacy laws, you have the right to:
- **Access and export**: Request information about any data you believe was shared with Octocode maintainers.
- **Deletion**: Request deletion of any data you believe was shared with Octocode maintainers, and clear local state on your machine at any time.
- **Provider control**: Remove configured credentials, switch to `storage.mode: "memory"`, or disable external tools at any time.

## 7. AI transparency

Octocode runs local and remote research tools for AI agents.
- **Model training:** Octocode maintainers do not collect prompts or source code or train models on your data.
- **External AI and API providers:** Your MCP host model and any optional provider you configure (such as TypeSafe for `clasify`, or search and scraping providers in skills) process requests under their own privacy policies. Octocode can cache classification answers and captured evidence locally to support paging and replay. [Storage controls](docs/STORAGE_AND_LIMITS.md#cache-storage-and-lifecycle)

## 8. Contact

To ask a privacy question or exercise your data rights, open an issue on the [Octocode GitHub repository](https://github.com/bgauryy/octocode/issues) or email bgauryy@octocodeai.com.
