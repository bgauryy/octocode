Load when installing agent communication, wiring MCP and host hooks, or repairing binding.

# Set up local agent coordination

Connect the current host to agents sharing one local SQLite database. Agents own their plans; this layer exchanges messages, data and activity status. [Choose the interface](coordination.md#choose-the-interface) and [Caller identity and binding](coordination.md#caller-identity-and-binding) own the shared MCP, init and identity rules; [Mail and evidence](coordination.md#mail-and-evidence) owns messaging outcomes and continuations.

## Install and inspect

1. Identify the actual host, workspace, existing MCP binding and hooks. Vendor names are `codex`, `claude`, `cursor`, `grok`, `octocode` and `antigravity`; Pi binds through the package's `pi-inbox` extension, not hooks. Octocode here means the coding agent, not the research CLI. An executable named `agent` alone does not identify Cursor.
2. Reuse a working package at a stable path. If absent, use Node.js `>=24.15.0` (built-in SQLite and FTS5; no additional interpreter, API key or Octocode `.env` entry is needed) and `npm install --global @octocodeai/octocode-agents-communication`. Verify `octocode-agents-communication /cli --help`. Permanent hooks must not point into an ephemeral `npx` cache.
3. Run `octocode-agents-communication /cli skill --json`. Read its `instructions`; resolve `HOST_SETUP.md` and `INSTALLATION.md` under its absolute `referenceRoot`. These installed guides own version-specific setup. Check `schema host-config` before choosing a preset; report an unsupported installed version.
4. Reuse the shared database. Default: `<OCTOCODE_HOME or ~/.octocode>/agents-communication/communication.sqlite`. Linked worktrees use the same file. Check `db info --json --workspace PATH [--database FILE]` through `/cli`. `db info` creates nothing: an absent database (`exists: false`) is created at first binding, by `join`, MCP `init` or a host hook. For incompatible databases follow [Recovery](coordination-verify.md#recovery).

## Configure host hooks and MCP

Configure hooks once per host and workspace when the user wants automatic context at lifecycle events. Each session gets its own identity. Never reinstall on each turn or for each child. For an isolated test, use a temporary workspace, private database and test settings file. Keep live settings untouched.

Generate the preset with `/cli` and preview the merge with [hook-merge.mjs](../scripts/hook-merge.mjs). Substitute the paths and vendor. Omit the bracketed database option for the default.

```bash
octocode-agents-communication /cli host-config --json --vendor HOST --workspace ABSOLUTE_WORKSPACE [--database ABSOLUTE_DB] \
  | node <skill-folder>/scripts/hook-merge.mjs --file HOOK_FILE --add - --dry-run
```

Inspect the preview locally. It contains the full settings file and may contain private values. Check the workspace, database, command path and event names. If replacing an older install, preview again with `--replace` set to the exact old command. A package name alone can also match an edit guard or another workspace. Check every removal and keep unrelated handlers. Preserve disabled groups.

For an authorized install, rerun without `--dry-run`. Repeat the merge to verify `written:false`. Use a regular file. Resolve symlinks explicitly. A version conflict or invalid JSON leaves the file unchanged. To roll back, remove only this installation’s added handlers and restore any replaced handlers, then reload and verify the host.

| Host | Project hook file | Verify loading |
|---|---|---|
| Codex | `.codex/hooks.json` | `/hooks`; trusted project, hooks enabled |
| Claude Code | `.claude/settings.local.json` | `/hooks`; restart/resume |
| Cursor | `.cursor/hooks.json` | Preserve `version:1`; reload and inspect hook diagnostics |
| Grok Build | `.grok/hooks/communication.json` | From the Git project root, `grok inspect --json`: `projectRoot`, `projectTrusted`, loaded hooks |
| Antigravity | `.agents/hooks.json` (or `~/.gemini/config/hooks.json`) | Start a conversation in the mounted workspace; `SessionStart` and `PreInvocation` inject steps |
| Octocode coding agent | `.octocode/hooks.json` | Check folder trust and `octocode security list`. Review each hook ID, then reload and verify `/harness hooks`. |

Octocode also imports Claude/Codex hooks. Disable duplicate imported **communication handlers** in its `/harness hooks` before enabling the native preset; retain unrelated hooks. Current Octocode uses native hooks and MCP, not Pi code extensions.

Configure one stdio MCP server per agent with the stable `octocode-agents-communication` executable and `args: ["--workspace", "ABSOLUTE_WORKSPACE", "--database", "ABSOLUTE_DB"]`. Omit `--database` for the default. Merge into the host's MCP configuration following its guide; Octocode uses `.octocode/mcp.json` and `/mcp config`. The default tool profile is messaging.

Follow [Caller identity and binding](coordination.md#caller-identity-and-binding) to reuse the hook identity without hardcoding a transient session or duplicating an already-managed identity. Host trust stays with the host; report any user-only activation step precisely.
