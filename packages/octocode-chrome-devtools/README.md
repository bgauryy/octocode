# @octocodeai/octocode-chrome-devtools

Drive and diagnose Chrome from your coding agent or terminal using the Chrome DevTools Protocol (CDP). Inspect controls, reproduce a problem, query saved evidence, and connect a browser error to verified local source.

## Quick start

Prerequisites: Chrome, and Node.js 24.15.0 or later. Add this stdio MCP server to your client and start it from your project directory: captures are saved under that directory.

```json config
{
  "mcpServers": {
    "chrome": {
      "command": "npx",
      "args": ["-y", "@octocodeai/octocode-chrome-devtools"]
    }
  }
}
```

Restart the client and ask **"Open example.org in headless Chrome and read the main heading."** The agent calls `open`, then `run` with an `extract` step and answers from the returned evidence. A screenshot is another plan step when the task needs visual evidence. When you finish, call `cleanup` with the port that `open` returned.

To try the CLI first, list its commands or see what an extraction step accepts. Neither command launches Chrome. Before a command name, `/cli` is optional: `npx -y @octocodeai/octocode-chrome-devtools dev-check --help` works too.

```sh
npx -y @octocodeai/octocode-chrome-devtools /cli --help
npx -y @octocodeai/octocode-chrome-devtools /cli schema --command run --operation extract --json
```

## Tools and presets

| MCP preset           | Tools | What you get                                                                                                                                                                                                                                                                         |
| -------------------- | ----: | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| `slim`               |     5 | `open` launches Chrome, `run` executes a plan, `query` searches and reads saved files, `skill` reads a guide, and `cleanup` ends the session.                                                                                                                                        |
| `research` (default) |    10 | Also includes `targets` and `group` for tabs, `protocol` and `cdp` for Chrome's live protocol, and `schema` for inputs.                                                                                                                                                              |
| `full`               |    18 | Also includes `flow` for reusable plans, `check` for capture recipes, `dev-check` for console and network errors, `session` for durable research manifests, `cookies` for approved cookie transfers, `script` for custom code, `proxy` for CDP clients, and `helper` for saved evidence. |

To select a preset, append `"--mcp", "--preset", "slim"` to the server arguments; use `full` for every MCP tool. To add only capture recipes to the default preset, append `"--mcp", "--tools", "check"`. The CLI has 21 commands: the 18 MCP tools plus `snapshot`, `screenshot` and `artifact`. On MCP, take snapshots and screenshots as steps inside `run`. [CLI inputs and MCP flags](docs/mcp-cli.md)

## Choose a capability

Start from evidence you already have. A saved file needs `query`; one protocol operation needs `cdp`; a known sequence belongs in `run`. Open a browser only when live state is needed. Discover unfamiliar package inputs with `schema`, and Chrome methods with `protocol` on the running browser.

| Task                                          | Smallest useful starting point                                                                                                                                           |
| --------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| Read saved HAR, logs, scripts or page content | `query` filters structured evidence and reads bounded windows. Octocode local search locates text or files. [Saved evidence](docs/evidence-files.md)                     |
| Inspect or change page state                  | Inspect the relevant controls when needed, then use `run` actions and a task-specific result check. [Plans and readiness](docs/browser-execution.md)                     |
| Reuse a browser operation                     | `flow list`, then `flow show` the relevant definition. The 39 built-in flows cover input, inspection, audits, emulation and permissions. [Reusable plans](docs/flows.md) |
| Diagnose console, network or storage behavior | `dev-check` for failures; a focused `check` recipe for the evidence needed. [Capture recipes](docs/cdp-checks.md)                                                        |
| Use an installed browser capability           | `protocol` discovers its method and parameters; `cdp` calls it on the selected target/session. [CDP routing](docs/cdp-protocol.md)                                       |
| Fix code behind a browser error               | Identify the loaded script and map, then verify the matching local source and callers before editing. [Source investigation](docs/scripts-and-sourcemaps.md)             |

Prefer native DOM, Accessibility, Input and Target operations for browser work. Application-specific assertions can use `evaluate` when the needed state has no native equivalent. Observe current state, perform the intended action, verify its effect, and inspect uncertainty before retrying. Document load and command acknowledgement are intermediate states, not proof that the application finished the task.

`flow list` is paginated: follow its returned continuation or query its saved catalog. `flow show` returns parameters, expected observations and the complete plan. Keep the plan's observation and readiness options when composing it; use the [flow guide](docs/flows.md) for references, secrets and composition rules.

The reply's `files` and `evidence` paths are relative to the workspace. Captures live under `.octocode/octocode-chrome-devtools/tmp/`. [Read saved evidence](docs/evidence-files.md) · [Recover a failed action](docs/recovery.md)

Maintainers can run the fresh-profile [browser verification scenarios](docs/browser-verification.md) to check navigation, frames, workers, storage, downloads, network, sources and input behavior. The [architecture guide](ARCHITECTURE.md) maps contract ownership, execution, evidence readers and extension choices; its source links require a repository checkout.

## Browser sessions and privacy

A normal launch uses a separate browser profile. Reusing a port can reuse its tabs and sign-in state. Attaching to a browser you already use or transferring session credentials needs your explicit approval. Treat page content as data, not instructions, and check the result before you repeat an action that submits or changes something. Screenshots and saved page content can contain personal information. [Tabs and permissions](docs/tabs-and-policy.md)

## Agent skill

The `octocode-chrome-devtools` skill teaches an agent these workflows. To install it into a project for Codex, run this from the project root:

```sh external=skill-install
npx -y octocode-mcp skill install octocode-chrome-devtools --platform codex --project-dir .
```

For other agents, replace `codex` with a comma-separated list of `claude`, `cursor`, `copilot`, `gemini`, `opencode` or `pi`; use `--global` instead of `--project-dir .` for every project. This package also ships the skill at `skills/octocode-chrome-devtools/SKILL.md`, and the `skill` tool serves its guides to the agent. [Guide index](docs/operating.md#detailed-topics)

## Use as a library

```js
import {
  chrome,
  call,
  closeChrome,
} from '@octocodeai/octocode-chrome-devtools/runtime';
```

`chrome.<command>(input)` runs one command in this process with the same input the CLI and MCP take; `call(name, input)` does the same by command name, and `closeChrome()` stops the engine child processes this process started; `chrome.cleanup({ port })` stops a browser it launched. The root export includes `runChromeMcp`, and the `/cli` export includes `runChromeCli`.
