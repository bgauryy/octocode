# Octocode CLI

The CLI is `octocode-mcp <command>`: the same npm package and native binary as the [MCP server](OCTOCODE_MCP.md), which covers installation. Run these commands from your project directory. Without a global install, start each command with `npx -y`, as in `npx -y @octocodeai/octocode-mcp schema`. `octocode-mcp` with no command prints help in a terminal.

## Quick start

In a project with a README, read its first line as JSON. The result's `content` field holds that line. Omit `--json` for text output.

```bash
octocode-mcp --json localFetch '{"queries":[{"path":"README.md","ranges":[{"startLine":1,"endLine":1}]}]}'
```

GitHub code search and private repositories need a GitHub sign-in: `npx -y @octocodeai/octocode-mcp auth login`. [Authentication](AUTHENTICATION.md)

## Commands

| Task | Command |
|---|---|
| List research tools | `octocode-mcp schema` |
| See one example, query types and key JSON result fields | `octocode-mcp localSearch -h` |
| See all examples and required fields by form | `octocode-mcp localSearch --help` |
| Choose a tool for a question | `octocode-mcp schema --view flow` |
| See a tool's operations and an example | `octocode-mcp schema localFetch --view variants` |
| Show every query field, or narrow to one operation | `octocode-mcp schema localFetch` or `octocode-mcp schema ghStructure --select operation=tree` |
| Read what output fields mean | `octocode-mcp schema localSearch --view output` |
| Search local files with one ripgrep command | `octocode-mcp localSearch 'rg -c -F NewRegistry pkg/'`: the command is the one query row; `--all-pages` walks every page |
| Run a saved request, or read one from stdin | `octocode-mcp localFetch --input request.json` or `octocode-mcp localFetch --input -` |
| Judge piped command output with `clasify` | `<cmd> 2>&1 \| octocode-mcp clasify --content - '<json>'`. [Details](OCTOCODE_CLASIFY.md#from-a-pipe-cli) |
| Connect an MCP client | `octocode-mcp install --ide <id> --enable-local true`, or `--preset full\|local\|github` for a whole tool set. [Install options](OCTOCODE_MCP.md#install-options) · [Tool presets](CONFIGURATION.md#tool-presets) |
| Start the MCP server by hand | `octocode-mcp mcp` (an MCP client runs `octocode-mcp` bare) |

The CLI lists 13 tools by default, including clone and security tools. A classification key adds `clasify`. Each call takes a JSON envelope with `queries`, or an issued `cursor` alone; `localSearch` also takes its ripgrep command as the whole argument. `octocode-mcp <tool> --help` shows examples for every form of that tool. [Tool reference](OCTOCODE_TOOLS.md) · [Availability and opt-ins](CONFIGURATION.md#tool-availability-cli-and-mcp)

## Output

The `-h` result preview lists fields that at least one response form requires. For example, a `localSearch` row can return a count, a list of files or an error. Use `octocode-mcp schema localSearch --view output` for field meanings and paging details.

The default text view shows paths, hits and source lines. When paths share a directory, `# root` names it. Progress notes go to stderr. Use `--json` for exact values in a script.

If the output ends with a `# next:` command, run it to read the next page, or pass `--all-pages` to follow every top-level `next` automatically and print one joined reply. [Read tool results](TOOL_DATA_CONTRACT.md#executable-continuations)

To count provider requests, add `--stats` to a tool command: it prints one JSON line to stderr after the reply, `{"stats":{"github":{"requests":N,"reused":N},"packages":{"requests":N,"reused":N},"classification":{"requests":N,"reused":N}}}`. `requests` are HTTP requests sent (retries and revalidations included). For `github` and `packages`, `reused` are reads answered from a saved answer with nothing sent; for `classification`, `reused` are evaluations answered from an identical earlier one (the same evidence, questions, assets, prompt, model and window) with nothing sent. The reply is unchanged and the MCP server does not change. `--stats` runs the call in this process, not on the warm server, so its latency differs from a server call. Saved GitHub and package answers live on disk and are shared, so their `reused` stays meaningful across calls; earlier evaluations are kept in the process's memory, so under `--stats` the classification `reused` counts only repeats within the one call. git clones and language servers are not counted.

### Exit codes

| Code | Meaning |
|---:|---|
| 0 | Success. The result can have more pages. |
| 1 | Every row is empty or out of range. |
| 2 | `correctInput`: the request is wrong or names something that does not exist. Read the field error and the tool's schema. |
| 4 | `refused`: authentication, permission, path policy or configuration refuses the call. |
| 5 | `unservable`: a valid request this setup cannot serve, such as an unsupported language, a binary or oversized file, or a missing language server. |
| 6 | `restart`: the saved paging state is gone or changed. Run `next.restart`. |
| 7 | `transient`: a timeout, outage or rate limit. Retry when the row says `retryable: true`. |
| 130 | Interrupted. |

For a batch, check each row's status. A mix of successful and empty rows exits 0.
With `--all-pages`, a failed row keeps its error while the CLI follows the remaining display pages.
Match rows to queries by `index`, even when a query first appears on a later page.
The joined result uses the same exit rules as a single page. A failed page request stops the walk.
The CLI leaves row-level branches such as `next.restart` for you to run explicitly.

## Settings and GitHub account

| Goal | Command |
|---|---|
| Check the active GitHub account and token source | `octocode-mcp auth status --json` |
| See every setting, its value and its source, then a warning for each value or key Octocode ignores | `octocode-mcp config list` |
| Read one value, or check whether a key is set | `octocode-mcp config get lsp.prewarm` or `octocode-mcp config check OCTOCODE_TYPESAFE_KEY` |
| Open the settings page in your browser, or print its local URL | `octocode-mcp config` (interactive terminal), `octocode-mcp config view`, or `octocode-mcp config view --no-open` |
| Print loaded configuration files, key names and diagnostics | `octocode-mcp config --json` |
| Find the Octocode home | `octocode-mcp config home` |
| Print the version and build profile | `octocode-mcp --version --json` prints `{name, version, profile}`; `profile` is `debug` for a `build:dev` binary, whose timings are not a release build's. The text `--version` line is unchanged. |

`config set KEY VALUE` and `config unset KEY` edit the user `.env`; `config unset <key>` also removes unknown or retired dotted keys from the user and workspace `.octocoderc`. Use `config set KEY --stdin` to keep a secret out of shell history. [Configuration](CONFIGURATION.md) · [Authentication](AUTHENTICATION.md)

## Language servers

**Tree-sitter needs no installation.** Structural parsers are built into the platform executable. Check [which grammars your binary includes](../packages/octocode-native/docs/engine/SUPPORTED_LANGUAGES_AND_FEATURES.md#language-matrix). An omitted parser requires a build that includes it. Installing a language server does not add a parser.

For semantic queries, run the following from a trusted project. Replace the example path with a real source file. If you use npx, replace `octocode-mcp` with `npx -y @octocodeai/octocode-mcp`.

```bash
octocode-mcp lsp-server status src/main.rs
octocode-mcp lsp-server list
# Only if needed, install one or both managed servers.
octocode-mcp lsp-server install rust-analyzer clangd
octocode-mcp lsp-server status src/main.rs --live
```

The normal npm install includes TypeScript support via `tsgo` on supported hosts. Keep optional dependencies enabled. For JavaScript install `typescript-language-server` and TypeScript. For Go install `gopls`. For Python install BasedPyright, Pyright or `pylsp`. Make the executable visible on the MCP host’s `PATH` or [configure a custom command](CONFIGURATION.md#language-servers-lsp-serversjson). Only `rust-analyzer` and `clangd` have managed downloads. Keep the project toolchain and dependencies available too.

Use `lsp-server uninstall <name>` to remove a managed server. Run `lsp-server clean` to preview removable workspaces and unused downloads. Add `--yes` to delete them.

## Agent skills

```bash
octocode-mcp skill list
octocode-mcp skill info octocode-research
octocode-mcp skill install octocode-research --platform codex --project-dir .
octocode-mcp skill remove octocode-research --platform codex --project-dir .
octocode-mcp skill check --json
```

The binary includes 18 active skills and a compatibility notice for the retired `octocode-agentic-simulator` (`octocode-graph` ships separately in `@octocodeai/octocode-graph`). `skill install` links each one into the chosen agent's skills directory (`--mode symlink` is the default). Add `--global` for every project, and `--dry-run` to preview. `skill install --help` lists platforms, copy mode and `--upgrade`. [Skill catalog](../skills/README.md)

## Clear tool caches

```bash
octocode-mcp cache clear --json
```

Run this from the workspace whose graph checkpoints you want to clear. It also clears cached results in the Octocode home and can invalidate saved cursors. Checkpoints of running graph builds stay and are listed in `inUse`. [What the command removes and keeps](STORAGE_AND_LIMITS.md#clear-cached-work)

[All user guides](README.md) · [MCP server](OCTOCODE_MCP.md) · [Configuration](CONFIGURATION.md) · [Tool reference](OCTOCODE_TOOLS.md) · [Read tool results](TOOL_DATA_CONTRACT.md)
