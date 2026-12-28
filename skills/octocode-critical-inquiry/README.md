# Octocode Critical Inquiry

Check which claims the evidence supports. Trace each report to its source, identify any hidden assumptions and find the smallest check that could change the verdict.

## When to use it

- Evaluating ambiguous or conflicting documents, research, codebases, postmortems, contracts or strategy options.
- Auditing a technical claim or forecast for unstated assumptions, misleading metrics and invalid inferences.
- Comparing disputed diagnoses or the evidence behind an architectural trade-off.

**How it relates to neighbor skills:**

- **Replace:** Use `octocode-debugging` when a direct stack trace, hang or reproducer already isolates a bug, and `octocode-engineer` for routine code refactoring or implementation choices.
- **Compose:** Resolve contested premises here first, then hand experimental pool/spillover design to `octocode-hypothesis`, pull-request merge gates to `octocode-pr-review`, or multi-stage / multi-agent execution to `octocode-workflows`. See the [skills guide](https://github.com/bgauryy/octocode/blob/main/skills/README.md) for the full catalog.

## Install

Run from your project root (for example, on Codex):

```sh
npx -y @octocodeai/octocode-mcp skill install octocode-critical-inquiry --platform codex --project-dir .
```

Use `--global` to install across projects or `octocode-mcp skill install --help` to see all supported platforms.

## Requirements and settings

The [skill](SKILL.md) requires no API keys, scripts or extra configuration. When Octocode local, GitHub, package or web tools are enabled in your host, the agent uses them to verify load-bearing premises against primary sources; it also works offline on supplied documents and data.

## What it produces

By default, the agent replies inline in your domain's natural language (or writes to a path you name) with:

1. **Calibrated verdict** — the answer and its epistemic footing (deductively proved, strongest surviving explanation, or underdetermined pending a named fact).
2. **Evidence chain** — primary citations or deterministic checks backing each load-bearing premise.
3. **Surfaced assumptions & invalidation triggers** — hidden conditions that must stay true and what observation would reverse the verdict.
4. **Counterexample & boundary accounting** — rival explanations or witnesses tested and the exact regime boundaries where the conclusion holds.

Ask for a *formal argument reconstruction* if you want the explicit premise, enthymeme and fallacy worksheet shown step by step.

## Troubleshooting

- **A simple question gets a long analysis** — Ask for just the decisive check and its result.
- **Too much philosophical terminology in the reply** — Ask for domain-plain language; `SKILL.md` keeps formal jargon internal unless requested.
