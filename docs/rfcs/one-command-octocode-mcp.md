---
status: Implemented
question: Should Octocode ship one npm package and one command, `octocode-mcp`, that is the MCP server when run bare and the CLI when given a command, instead of separate `octocode-mcp` and `octocode-cli` packages?
---

# One command: `octocode-mcp` is the MCP server and the CLI

Ship one npm package and one native binary, both named `octocode-mcp`. Run with no arguments by an MCP client, it serves MCP over stdio; run with a command (`npx -y octocode-mcp auth login`, `octocode-mcp localSearch '…'`), it is the CLI; run with no arguments in a terminal, it prints help. Remove `packages/octocode-cli`; its launcher pieces move into `octocode-mcp`. Every existing MCP configuration keeps working unchanged, because MCP clients already run `npx -y octocode-mcp@latest` with no arguments.

## Summary

Decision: one package, one binary, one name (D1, D2). The native binary already holds both surfaces; only the packaging splits them today.

- F1: a user installs once: `npx -y octocode-mcp auth login`, then the same package and version serve MCP.
- F2: MCP configurations do not change (`npx -y octocode-mcp@latest`, bare).
- F3: every CLI command runs as `octocode-mcp <command>`.
- F4: `octocode-mcp` typed bare in a terminal prints help instead of waiting on stdin.
- F5: the npm package, the Homebrew formula and a native MCP entry use the same name.
- F6: a release publishes one Node package fewer, with no CLI-versus-server version skew.

## Problem and context

The Rust binary serves both surfaces: `mcp` is a subcommand without arguments ([commands.rs][commands]), and every tool is also a CLI command. Two Node packages wrap the one binary:

- `octocode-mcp` runs the binary as `mcp` plus whatever arguments it received ([index.ts][mcpindex]); any argument makes `mcp` fail, so it is a server and nothing else.
- `octocode-cli` (renamed today from `octocode`, unpublished at 20.x) forwards its arguments, and its postinstall replaces its bin with the native binary so each command starts without Node ([native-install.ts][nativeinstall]). It also bundles the skills for `skill install`, builds the plugins' skill bundles ([build-plugin.mjs][buildplugin]) and exports `./native`, which the graph launcher imports ([lib.ts][graphlib]).

Costs of two packages: users learn two names; a login made with one version of `octocode-cli` meets an MCP server of another `octocode-mcp` version; every release publishes and checks two launchers; docs repeat both install paths. npm already holds `octocode` 20.1.0 and `octocode-cli` 16.3.0 from earlier names.

## Entities and flows

| Entity | What it is | Lives in | State |
|---|---|---|---|
| `octocode-mcp` (npm) | The one Node package: launcher, postinstall fast path, `./native` export, bundled skills and docs, `manifest.json`, `server.json` | `packages/octocode-mcp` | changed |
| `octocode-mcp` (binary) | The native binary; applies the entry rule | `packages/octocode-native/crates/cli`, staged as `npm/<platform>/octocode-mcp` | changed (renamed from `octocode-cli`) |
| `octocode-cli` (npm) | The separate CLI launcher | `packages/octocode-cli` | removed |
| `@octocodeai/octocode-graph` | The graph launcher | `packages/octocode-graph` | changed: depends on `octocode-mcp` |
| `@octocodeai/octocode-native-<platform>` | One binary per platform | `packages/octocode-native/npm/*` | changed: file `octocode-mcp` |

Current:

```mermaid
flowchart LR
  client["MCP client"] -->|"npx -y octocode-mcp"| mcpnpm["octocode-mcp (Node)"]
  user["user or script"] -->|"npx -y octocode-cli auth login"| clinpm["octocode-cli (Node, fast path)"]
  mcpnpm -->|"mcp"| bin["binary octocode-cli"]
  clinpm -->|"argv"| bin
  graph["octocode-graph"] -->|"octocode-cli/native"| clinpm
```

Proposed:

```mermaid
flowchart LR
  client["MCP client"] -->|"npx -y octocode-mcp (bare)"| pkg["octocode-mcp (npm, fast path)"]
  user["user or script"] -->|"npx -y octocode-mcp auth login"| pkg
  pkg -->|"argv unchanged"| bin["binary octocode-mcp"]
  bin -->|"bare, stdin piped"| server["MCP server"]
  bin -->|"bare, stdin a terminal"| help["help"]
  bin -->|"a command"| cli["CLI"]
  graph["octocode-graph"] -->|"octocode-mcp/native"| pkg
```

## Features

| F | Consumer | Before → after | Example | Accepted by |
|---|---|---|---|---|
| F1 | New user | Two packages to install → one | `npx -y octocode-mcp auth login`, then the client runs `npx -y octocode-mcp@latest` from the same npx cache | V3 |
| F2 | Every MCP user | Unchanged | `{"command":"npx","args":["-y","octocode-mcp@latest"]}` serves MCP | V1 |
| F3 | User, script, agent | `octocode-cli <command>` → `octocode-mcp <command>` | `octocode-mcp localSearch '{"queries":[{"matchString":["TODO"]}]}'` | V3 |
| F4 | Someone in a terminal | Bare `octocode-mcp` hung on stdin → help | `octocode-mcp` prints help and exits 0 | V2 |
| F5 | Homebrew and standalone users | Binary `octocode-cli` beside package `octocode-mcp` → one name | `"command": "octocode-mcp"` with no args is a valid native entry | V4 |
| F6 | Release owner | Two Node launchers → one | `$DEV build:publish` stages and checks one CLI package | V5 |

## Proposed design

- **Entry rule (F2, F4), in the binary.** `parse_args` maps an empty argument list to `Command::Mcp` when stdin is not a terminal, and to help when it is. `octocode-mcp mcp` stays as the explicit form and never checks the terminal. A first argument that is not a command keeps clap's error. The rule lives in the binary, so the Node launcher, the postinstall fast path (which execs the binary directly), Homebrew and a native MCP entry all behave the same.
- **Launcher (F1, F3, F6).** `packages/octocode-mcp/src/index.ts` forwards `process.argv.slice(2)` unchanged instead of prepending `mcp`. It takes over `native-delegate.ts`, `native-install.ts` and the postinstall from `packages/octocode-cli`, plus the `./native` export. Its bin becomes the native binary after install, as the CLI's does today.
- **Moved build pieces.** `build-plugin.mjs` and `stage-skills.mjs` move to `packages/octocode-mcp/scripts`; the plugin builds import them from there.
- **Name sources.** The binary name stays one constant (`NATIVE_BINARY` in [platform.cjs][platform]) and one function (`ToolPackage::cli()` in [tool_package.rs][toolpackage]); both become `octocode-mcp`. Core's `cliText` (`conceptRegistry.ts`) prints `octocode-mcp <tool>`.
- **Unchanged.** Platform package names, `OCTOCODE_*` variables, `~/.octocode`, the client configuration key `"octocode"`, the keychain service name, `octocode-graph` and its command.
- **Compatibility.** No published version uses `octocode-cli` 20.x, so nothing ships under that name. `octocode` 20.1.0 and `octocode-cli` 16.3.0 stay on npm, deprecated with "use `octocode-mcp <command>`"; no alias packages ship.

## Decisions and reasoning

**D1: one package and one command, `octocode-mcp`.** Evidence: MCP clients, the VS Code extension and both plugins already run `npx -y octocode-mcp@…` bare; the binary already serves both surfaces; `mcp` takes no arguments, so "bare means server" collides with no existing use. Reasoning: the only name every installation already depends on is `octocode-mcp`, so it is the one name that costs no migration. Rejected: two packages (two names, version skew, two launchers per release); one neutral package `octocode` with `octocode mcp` (every MCP configuration changes, and the owner dropped `octocode`); `octocode-cli` as the single package (the same configuration break). Reverses if: a large share of users run the CLI without MCP and find `-mcp` misleading; then publish a docs-only pointer, not a second launcher.

**D2: the binary, not the Node launcher, applies the entry rule.** Evidence: the postinstall fast path replaces the bin with the native binary, so after install no Node code runs. Reasoning: one rule in one place holds for npm, Homebrew and native entries. Rejected: a launcher-only rule, which the fast path and Homebrew skip. Reverses if: a client spawns servers with a terminal on stdin; then require `mcp` explicitly.

**D3: keep `octocode-mcp mcp` as the explicit server form.** Reasoning: it documents itself and works where a terminal check cannot (debugging a server by hand). It is the current subcommand, not a compatibility shim.

## Risks and mitigations

- A person who types `npx octocode-mcp` to watch the server gets help: the help's first line says that MCP clients run it bare and that `octocode-mcp mcp` starts the server by hand.
- `-mcp` reads as server-only for CLI users: the README and `--help` open with both uses.
- The private library that maps MCP tools to a CLI had a name confusable with the command; it is now `@octocodeai/mcp-to-cli` (Q2, resolved).
- The rename touches the same files as the `octocode-cli` rename. Mitigation: the name comes from two sources (D2's constant and function); a residue scan and the gates check the rest.

## Tasks and rollout

| T | What | Where | Serves | Depends on | Done when |
|---|---|---|---|---|---|
| T1 | Binary name `octocode-cli` → `octocode-mcp` | crates/cli `Cargo.toml`, `tool_package.rs`; `bin/platform.cjs`; native and dev scripts | F5 | — | `npm/<host>/octocode-mcp --version` prints `octocode-mcp 20.2.0+…` |
| T2 | Entry rule and its tests | crates/cli `parse.rs`, `cli/tests` | F2, F4 | T1 | V1 and V2 pass |
| T3 | Merge the CLI launcher into `octocode-mcp`; delete `packages/octocode-cli` | `packages/octocode-mcp/{src,scripts}`, `package.json` | F1, F3, F6 | T1 | `yarn workspace octocode-mcp verify` passes; no `packages/octocode-cli` |
| T4 | Graph launcher depends on `octocode-mcp` | `packages/octocode-graph` | F5 | T3 | graph tests pass; `octocode-mcp/native` resolves |
| T5 | Plugins and VS Code: build imports and onboarding text | `packages/octocode-*-plugin`, `packages/octocode-vscode` | F1 | T3 | plugin and extension tests pass |
| T6 | Core `cliText` and contract regeneration | core `conceptRegistry.ts`; `$DEV contracts:regen` | F3 | T1 | help examples read `octocode-mcp <tool>` |
| T7 | Docs, skills, Homebrew formula | `docs/`, READMEs, `skills/`, `brew-formula.mjs` | F3, F5 | T1 | docs:verify, skills:check pass |
| T8 | Gates, release build, sanity matrix, workflows, Haiku rerun | `$DEV gates`, `build:publish` | F1, F2, F6 | T2, T3, T4, T5, T6, T7 | V5 |
| T9 | Deprecate `octocode` and `octocode-cli` on npm | npm | F6 | T8 | `npm view octocode deprecated` names `octocode-mcp` |

Critical path: T1 → T3 → T5 → T8 → T9. Rollback: before publishing, revert the working tree. After publishing, `octocode-mcp` 20.2.0 still serves MCP bare, so MCP users are unaffected; fix the CLI forward as 20.2.1.

## Validation and success

| V | Feature | Given | When | Then |
|---|---|---|---|---|
| V1 | F2 | stdin is a pipe | `octocode-mcp` runs bare and receives `initialize` | it answers as the MCP server; `npx -y octocode-mcp@latest` in a client's MCP configuration lists the tools |
| V2 | F4 | stdin is a terminal | `octocode-mcp` runs bare | it prints help and exits 0 |
| V3 | F1, F3 | a fresh home | `npx -y octocode-mcp auth login`, then `octocode-mcp localSearch '…'` | both run from the one package; `auth status` and the server report one version |
| V4 | F5 | a native entry `"command": "octocode-mcp"` without args | the client starts it; `install --check` reads it | it serves MCP; the check accepts it |
| V5 | F6 | the tree | gates, `build:publish`, `check-outputs --all`, a residue scan for `octocode-cli` | all pass; no `octocode-cli` outside history |

## Open questions

- **Non-blocking (Q1):** `--help` and `--version` as the only argument are flags, not commands; the rule keeps them CLI. Confirm no client passes a flag to `octocode-mcp` (none of the shipped configurations do). Owner: native maintainers.
- **Resolved (Q2):** the private library that maps MCP tools to a CLI is `@octocodeai/mcp-to-cli` in `packages/mcp-to-cli`, a name nobody confuses with the command. Owner: repository owner.

## Sources

- [commands.rs][commands], [parse.rs][parse], [tool_package.rs][toolpackage], [platform.cjs][platform]
- [octocode-mcp index.ts][mcpindex], [native-install.ts][nativeinstall], [build-plugin.mjs][buildplugin], [graph lib.ts][graphlib]
- [v20 release readiness](v20-release-readiness.md)

[commands]: ../../packages/octocode-native/crates/cli/src/cli/commands.rs
[parse]: ../../packages/octocode-native/crates/cli/src/cli/parse.rs
[toolpackage]: ../../packages/octocode-native/crates/cli/src/cli/tool_package.rs
[platform]: ../../packages/octocode-native/bin/platform.cjs
[mcpindex]: ../../packages/octocode-mcp/src/index.ts
[nativeinstall]: ../../packages/octocode-mcp/src/cli/native-install.ts
[buildplugin]: ../../packages/octocode-mcp/scripts/build-plugin.mjs
[graphlib]: ../../packages/octocode-graph/src/runtime/lib.ts
