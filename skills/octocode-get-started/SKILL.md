---
name: octocode-get-started
description: "Load first for Octocode setup, installing the CLI or bundled skills, GitHub login or connecting an MCP client. Use even for brief advice."
metadata:
  excluded-hosts: "octocode-code"
---

# Get started with Octocode

For one setup step give the command and success signal. Count capped replies. Run requested setup in the target project. Local CLI reads need no login. For full setup verify CLI, sign in, then connect MCP. Use the named client or inspect project configuration before asking which client. Keep sign-in codes out of chat.

## Try the CLI
Run `octocode-mcp` bare for MCP. npm and `install` entries require Node.js 24.15+. The standalone binary runs independently. In a project with a README run

```sh
npx -y @octocodeai/octocode-mcp --version
npx -y @octocodeai/octocode-mcp localFetch '{"queries":[{"path":"README.md","ranges":[{"startLine":1,"endLine":1}]}]}'
```

The reply should contain the first line. For a global CLI, `npm install -g @octocodeai/octocode-mcp`, then drop `npx -y`. [CLI guide](https://github.com/bgauryy/octocode/blob/main/docs/OCTOCODE_CLI.md)

## Sign in to GitHub
Code search and private repositories need login. On the Octocode machine, use an interactive terminal.

```sh
npx -y @octocodeai/octocode-mcp auth login
npx -y @octocodeai/octocode-mcp auth status --json
```

Follow [sign-in steps](https://github.com/bgauryy/octocode/blob/main/docs/AUTHENTICATION.md#oauth-device-login). Verify `verification: "verified"`, `hostname` and `username`. Device login uses `tokenSource: "octocode-storage"`. Restart MCP with matching Octocode home and GitHub host. For CI, GitHub CLI or Enterprise see [credential selection](references/configure.md#github-credential-selection).

## Connect an MCP client
1. List clients with `npx -y @octocodeai/octocode-mcp install --list`. Check existing entries and plugins with `npx -y @octocodeai/octocode-mcp install --ide <client-id> --check`.
2. Add missing entries via `npx -y @octocodeai/octocode-mcp install --ide <client-id> --enable-local true`. Preview with `--dry-run`. Prefer supported `--scope workspace`. A `--preset full|local|github` overrides individual settings.
3. Restart the client in the project. Ask Octocode to read README.md’s first line; verify `localFetch` matches the CLI.

Client PATH needs Node.js 24.15+ and `npx` (or `--method bunx` or `pnpm`). Without Node or a supported ID use [manual stdio](references/configure.md#manual-mcp-configuration). Native entries run bare `octocode-mcp`. Config checks cannot verify the runner.

Missing tools? Inspect `--check`, startup log, `OCTOCODE_ENABLE_LOCAL=true` and `OCTOCODE_TOOLS_PRESET`. Use authorized `--force` or `--preset full` corrections. For wrong paths check cwd or `WORKSPACE_ROOT`. Restart and retry.

## Configure settings or add skills

| Need | Action | Check |
|---|---|---|
| Choose a tool | [First tool calls](references/tools-and-keys.md#choose-a-tool) | `npx -y @octocodeai/octocode-mcp schema` or the client’s tool list |
| Change settings or enable tools | [Precedence](references/configure.md#configuration-and-folders), [optional tools](references/tools-and-keys.md#optional-tools); restart MCP after | `npx -y @octocodeai/octocode-mcp config list` |
| Add a provider key | [Key setup](references/tools-and-keys.md#add-and-configure-keys); the user enters the secret on stdin | `npx -y @octocodeai/octocode-mcp config check <KEY>` (exit 0 when set) |
| Install a bundled skill | `npx -y @octocodeai/octocode-mcp skill list`, then `npx -y @octocodeai/octocode-mcp skill install <name> --platform <platform> --project-dir .` (or `--global`) | `npx -y @octocodeai/octocode-mcp skill check <name>` |

Report interface, project and passing checks, or the failing command, error and affected setup. Omit tokens and device codes.
