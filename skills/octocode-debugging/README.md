# Octocode Debugging

Ask your agent to investigate a program that crashes, hangs, leaks, runs slowly or returns a wrong or flaky result. A failing input, a stack trace, a live service or a saved profile can each be a starting point.

The agent works in steps:

1. Inspects the traceback, dump, log or saved profile first. If that settles the question, it answers from that evidence.
2. Observes the stop or measurement that separates rival causes.
3. Fixes the first divergence when you ask, and adds a test that fails before the fix and passes after.

For wrong results, it finds the first divergent state. For performance, it identifies what the measurement counts.

The [debugger techniques](references/debugger-techniques.md) cover conditional stops, watchpoints, event breakpoints, logpoints, dumps and replay. The [optional references](SKILL.md#optional-references) include profiling and runtime-specific commands. For a saved document or visual, see [output options](output.md).

The agent follows [SKILL.md](SKILL.md). This page covers setup, configuration, what you get and where it is saved.

## When to use it

- "This test fails only on CI. Find out why."
- "The service uses more memory every hour. Find the leak."
- "Why is this endpoint slow? Profile it and show where the time goes."
- "The process hangs on startup. Capture where it is stuck."

For how code works or why it changed, use `octocode-research`. For a merge verdict on a pull request, use `octocode-pr-review`.

## Install

```sh
npx -y @octocodeai/octocode-mcp skill install octocode-debugging --platform codex --project-dir .
```

- `--platform` accepts `pi`, `cursor`, `claude`, `codex`, `opencode`, `copilot`, `gemini` or `all`.
- `--global` installs for every project, and `--dry-run` previews the install.
- See the [skills overview](https://github.com/bgauryy/octocode/blob/main/skills/README.md) and the [CLI guide](https://github.com/bgauryy/octocode/blob/main/docs/OCTOCODE_CLI.md).

## Requirements

| Need | Required | Notes |
|---|---|---|
| Node.js 22 or later | For the Node helpers | The bundled Node scripts need it. |
| `sample` (macOS) or `perf` (Linux) | For native capture | `native-capture.sh` uses it and needs permission to attach to the target process. It stops with `Missing tool` when the tool is absent, and with `Unsupported platform` elsewhere. |
| Language debuggers and profilers | Per target | The references name the tools for Node, Python, Rust, Go and native code. Install the ones your target needs. |
| Octocode MCP or CLI | No | Helps the agent read code and history. See [Octocode MCP](https://github.com/bgauryy/octocode/blob/main/docs/OCTOCODE_MCP.md). |

## Configuration

This skill has no keys and no settings of its own; it uses Octocode's [configuration](https://github.com/bgauryy/octocode/blob/main/docs/CONFIGURATION.md). The Node preloads read these environment variables, which you set on the command that runs your program:

| Setting | What it does | Default |
|---|---|---|
| `NODE_ALLOC_DIR` | Existing folder where `node-alloc.mjs` writes its `.heapprofile`. When unset, the preload does nothing. | not set |
| `NODE_ALLOC_INTERVAL` | Mean bytes between allocation samples. | `32768` |
| `NODE_ALLOC_GATE` | Set to `1` to start sampling when `<dir>/start` exists and write when `<dir>/stop` exists, so the profile covers one phase. | off: sampling runs from load to exit |
| `NODE_METRICS_DIR` | Capture folder for `node-metrics.mjs`. Created if missing. Required. | not set |
| `NODE_METRICS_INTERVAL_MS` | Milliseconds between samples, 10 to 2147483647. | `1000` |

```sh
NODE_ALLOC_DIR="$out" node --import <skill-folder>/scripts/node-alloc.mjs <your-app.mjs>
NODE_METRICS_DIR="$out" node --import <skill-folder>/scripts/node-metrics.mjs <your-app.mjs>
```

`<skill-folder>` is where `skill install` put the skill. `native-capture.sh` takes its settings as arguments: `bash <skill-folder>/scripts/native-capture.sh <pid> <seconds> <new-output-directory>`. The directory must not exist, and the script never signals the target.

## What you get

A finding with evidence, using the status `Measured`, `Verified fix` or `Unresolved`. When a file serves the task, the agent uses the format and destination you ask for (Markdown, HTML, Word or PDF).

### Where files go

| Path | Contents |
|---|---|
| `<project>/.octocode/octocode-debugging/<YYYY-MM-DD>-<run>.md` | The default saved report for the Octocode report viewer. See [report output](references/report-output.md). |
| The folder you pass as `NODE_ALLOC_DIR`, `NODE_METRICS_DIR` or to `native-capture.sh` | Captures: `.heapprofile`, `<pid>-<epoch ms>.metrics.jsonl`, native stacks. |

To view saved reports as HTML, run `node <skill-folder>/scripts/render-report.mjs <project>/.octocode --open`. `<project>` is the repository root, else the current directory.

## Scripts

Each Node script takes `--help`; `native-capture.sh` takes `--help` too.

| Script | Purpose |
|---|---|
| `node-break.mjs` | Runs a Node program with conditional breakpoints, exception pauses, evaluations and step-over, and prints one JSON line per event. |
| `node-alloc.mjs` | Preload that samples where the main thread allocates, including objects already collected, into a `.heapprofile`. |
| `node-metrics.mjs` | Preload that samples CPU, memory, GC, event loop and I/O of a Node program without opening an inspector. |
| `metrics-report.mjs` | Turns a metrics capture into per-interval JSON or a self-contained HTML report. |
| `profile-top.mjs` | Ranks functions in a `.cpuprofile` or `.heapprofile`, or sync I/O in a log. |
| `compare-runs.mjs` | Compares two commands in alternating rounds, or fits growth from saved points. |
| `host-usage.mjs` | Samples the process table and the host's paging counters and groups usage by process root. |
| `native-capture.sh` | Captures native stacks of one process with `sample` (macOS) or `perf` (Linux). |
| `render-report.mjs` | Renders saved Markdown output as one self-contained HTML report. |
| `residue-scan.mjs` | Finds leftover AI tool markers and placeholders in a draft. |

## Troubleshooting

| You see | Fix |
|---|---|
| `Missing tool: <name>` from `native-capture.sh` | Install `sample` (macOS) or `perf` (Linux), then retry. Exit code 2. |
| `Unsupported platform; use its native profiler.` | `native-capture.sh` supports macOS and Linux only. Use your platform's profiler. |
| `Cannot inspect PID <pid>` | Check the PID and your permission to attach. The log is in the output folder's `profiler.log`. |
| `native-capture.sh` fails on the output folder | The folder must not exist. Choose a new path. |
| `node-alloc.mjs` writes nothing | Set `NODE_ALLOC_DIR` to an existing folder. |
| `node-metrics.mjs` records nothing | Set `NODE_METRICS_DIR`. |

More commands and readings: [profiling](references/profiling.md), [native debugger](references/native.md) and [Node](references/node.md).

## Learn more

- [SKILL.md](SKILL.md): the steps the agent follows.
- [output.md](output.md): the answer format and saved reports.
- [references/](references/): debugger techniques, experiments, profiling and per-runtime guides.
- [Octocode documentation](https://github.com/bgauryy/octocode/blob/main/docs/README.md).
