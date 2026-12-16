---
name: octocode-skills
description: "Load this skill first when asked to audit Agent Skills, validate a saved skill review or render it as HTML, edit SKILL.md, test activation, resolve overlapping triggers, check links, install skills or sync hosts. Use even for short advice."
---

# Octocode Skills

For audits inventory the scope and resolve only blocking ambiguity. For activation measure actual skill calls on implicit, neighboring and unrelated tasks. Under a cap state the test and deciding evidence once. For saved reviews choose one [renderer command](references/report-render.md#validate-before-delivery). Use `--check --json` for Markdown or `--strict --out report.html --json` for requested HTML. Inspect layout separately.

Use `octocode-dev` when installed for verification commands in this monorepo. Locate the [existing owner](references/find-skills.md) and served description before using the [template](references/template.md). Install or change providers only with authority.

## Work loop

1. Inventory skills and resources. Test neighboring and unrelated intents.
2. Trace a direct and a branching request. Use `--routes` to fix gaps and detours. Reuse unchanged guides.
3. Run [skill-review](scripts/skill-review.mjs) via `node <this-skill>/scripts/skill-review.mjs <target> --json` or `--collections <root> --json`. Resolve findings and test changed commands standalone.

## Decide placement

| Path | Include when |
|---|---|
| `SKILL.md` | Trigger, workflow, safeguards and result. |
| `references/<task>.md` | Link branch recipes directly with load conditions. |
| `scripts/` | Automate [deterministic operations](references/code-over-prose.md). Document inputs and results. |
| `assets/` | Consumed templates or inputs. |
| `output.md` | Complex reusable results. Inline simple ones. |
| Host files | Follow the consuming host’s schema. |

Preserve safeguards, recovery and evidence. Avoid arbitrary quotas. See [lobby and files](references/write-skills.md#lobby-and-files).

## Resources

| When | Read or run |
|---|---|
| Edit layout, triggers or automation | [Write skills](references/write-skills.md); [skill name and description](references/skill-description.md) |
| Audit routes or context (`--routes --sizes --commands --tells`) | [Check skills](references/check-skills.md); [run checks](references/run-checks.md) |
| Install or sync | [Install and fetch](references/install.md), [sync a local skill](references/sync-skill.md), [skill-sync](scripts/skill-sync.mjs). Preview sources and hosts before `--approve`. |
| Settings or credentials are required | [Configuration](references/configuration.md) |
| Save or render a review | [Saved report](output.md#saved-report) |

Return **Ready** or **Needs work**, findings or changes, checks and gaps ([response](output.md#response)). Require zero errors and exercised commands. Support behavior claims with before/after host runs.

- Review — [evidence](references/evidence.md), [style](references/writing-tells.md), [scan](scripts/residue-scan.mjs).
- Delivery — [handoffs](references/protocol-catalog.md), [format](references/presentation.md), [sections](references/report-output.md), [rendering](references/report-render.md), [renderer](scripts/render-report.mjs).
- Visuals — [Mermaid](references/report-mermaid.md), [charts](references/report-widgets.md).
