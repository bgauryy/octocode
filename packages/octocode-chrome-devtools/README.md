# @octocodeai/octocode-chrome-devtools

Drive Chrome from your coding agent or terminal using the Chrome DevTools Protocol (CDP). Inspect a page's controls, reproduce a UI problem, and save a screenshot, console log, or network trace in your workspace.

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

Restart the client and ask **"Open example.org in headless Chrome, read the main heading, and save a screenshot."** The agent calls `open` with the URL, then `run` with a plan of an `extract` step and a `screenshot` step, and answers with the heading and the screenshot path from the reply's `files`. When you finish, call `cleanup` with the port that `open` returned.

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
| `full`               |    18 | Also includes `flow` for reusable plans, `check` for capture recipes, `dev-check` for console and network errors, `session` for saved browser sessions, `cookies` for approved cookie transfers, `script` for custom code, `proxy` for CDP clients, and `helper` for saved evidence. |

To select a preset, append `"--mcp", "--preset", "slim"` to the server arguments; use `full` for every MCP tool. To add only capture recipes to the default preset, append `"--mcp", "--tools", "check"`. The CLI has 21 commands: the 18 MCP tools plus `snapshot`, `screenshot` and `artifact`. On MCP, take snapshots and screenshots as steps inside `run`. [CLI inputs and MCP flags](docs/mcp-cli.md)

## Browser checks

| Task                             | Workflow                                                                                                                                                             |
| -------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Check a form or interaction      | `open` the page and take a `snapshot` in a `run` plan. Select the observed control, act, then read the visible outcome. [Plans and steps](docs/browser-execution.md) |
| Diagnose a broken page           | Use `dev-check` for console and network failures, or `check` for a focused capture. Search the saved results with `query`. [Capture recipes](docs/cdp-checks.md)     |
| Inspect a Chrome protocol method | Look up its name and parameters with `protocol` on the running Chrome, then call `cdp` on the intended target. [CDP guide](docs/cdp-protocol.md)                     |

The reply's `files` and `evidence` paths are relative to the workspace. Captures live under `.octocode/octocode-chrome-devtools/tmp/`. [Read saved evidence](docs/evidence-files.md) · [Recover a failed action](docs/recovery.md)

Maintainers can run the fresh-profile [browser verification scenarios](docs/browser-verification.md) to check navigation, frames, workers, storage, downloads, network, sources and input behavior.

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
