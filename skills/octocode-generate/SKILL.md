---
name: octocode-generate
description: "Plan a first release or scaffold a new project from scratch. Define a minimal user journey for a new app, CLI, library or service."
metadata:
  labels: "first release, scaffold, new project, from scratch, minimal user journey"
  related-skills: "octocode-rfc-generator octocode-engineer"
---

# Octocode Generate

- **Advice.** Give one user journey and a matching acceptance check. Under a word limit combine them in one short example. Stop before workspace reads or writes.
- **Plan.** Use `<workspace>/.octocode/octocode-generate/<slug>/PRD.md`. Split design or plan only for independent review or on request. Stop at `Proposed` with open decisions, provisional pins and unrun checks labeled.
- **Build.** Use a new or empty target, default `<workspace>/<slug>`. For existing apps use `octocode-engineer` if installed. On resume reconcile prior effects and authorization before writing. Never scaffold over a populated target.

## Flow

1. **Understand.** Establish outcome, audience, platform, constraints and target. Run `detect-workspace.mjs <target> --no-probe`; probe versions when needed within scope. Use [intake](references/intake.md) for consequential missing answers or authorization.
2. **Validate.** Use [requirements](references/requirements.md) and the [PRD template](assets/prd.md). For a separate RFC use `octocode-rfc-generator` if installed. Define feature IDs, observable acceptance and scope before technology; resolve blockers while continuing independent research.
3. **Select the base.** Use [starter selection](references/boilerplates.md) and [research](references/research.md). For many candidates, [scout with `clasify`](references/scout.md) for feature support. Inspect a fixed base or compare choices and record source/ref, coverage, adaptations and effects.
4. **Design.** Map feature → action → outcome → recovery, lifecycle paths and data/interface boundaries. For graphical UI read [design](references/design.md) and, for unresolved choices, [design resources](references/design-resources.md). Terminal interfaces use the branch below.
5. **Plan.** Order the first journey, commands, versions, integration and checks in the PRD. Use [toolchain](references/toolchain.md) for missing tools and [build quality](references/build-quality.md) for gates. Resolve dependencies with `check-versions.mjs`; trace requirements to tasks and checks before building. Use the [separate plan template](assets/plan.md) when needed.
6. **Authorize.** Proceed within the build request. Consult [intake](references/intake.md#approve) for consequential decisions or effects outside it.
7. **Build.** Create from the pinned base, inspect files and establish baseline checks. Fill gaps with `apply-template.mjs <target> <templates> --pm <pm>` (dry run before `--write`). Build journey and recovery; inspect a representative UI screen before expanding.
8. **Prove.** Inspect planned gate scope, format, run `verify-project.mjs <target>` with planned overrides/selections, then exercise the artifact and PRD checks. Fix causes and rerun affected checks. Stop owned processes by PID; report blockers when retries yield no new evidence.
9. **Hand over.** Provide checked commands, artifact paths, acceptance evidence and failed/unverified scope. Mark the accepted PRD `Implemented` only after required checks pass; separate design/plan files then become `Built`.

## Read only the applicable branch

| Decision still needed | Resource |
|---|---|
| Open stack or starter | [Presets](references/presets.md); matching catalog: [web/monorepos](references/stacks-web.md), [native/games](references/stacks-apps.md), [services/libraries/AI](references/stacks-services.md), [Rust services](references/stacks-rust.md), [CLI/TUI](references/stacks-terminal.md); [boilerplates](references/boilerplate-catalog.md) when bundled features help |
| Unresolved product/architecture alternatives | [Find applicable best practices](references/best-practices.md) using the research routes from step 3 |
| Feature exceeds platform | [Libraries](references/libraries.md), [frontend](references/libraries-frontend.md); for required services, [integrations](references/integrations.md) or [backends](references/integrations-backends.md) |
| Web delivery or asynchronous data | [Navigation, SEO and performance](references/web-quality.md); [state, reactivity and caching](references/state-and-caching.md) |
| Service/worker or terminal behavior | [Backend lifecycle and contracts](references/backend-quality.md); [CLI/TUI interaction and recovery](references/terminal-quality.md) |
| Missing lint/test/build tools or package manager | [Tool selection and test rule](references/toolchain-lint-test.md); [package managers](references/package-managers.md) |
| Local wiring, consumers or failure | [Octocode quality loop](references/octocode-quality.md) |

## Tools and boundaries

Helpers: [detect](scripts/detect-workspace.mjs), [versions](scripts/check-versions.mjs), [templates](scripts/apply-template.mjs), [verify](scripts/verify-project.mjs). Run `node <skill-folder>/scripts/<name>.mjs` (Node 20+, JSON; `--help` lists inputs, effects and exit codes). Prefer framework-owned commands. Verify external flags and versions at the selected release; catalog snapshots are not current pins.

Never commit, push, publish, deploy or create cloud resources/repositories unasked. Keep secrets out of code/documents; git-ignore `.env`, document variables in `.env.example`, and keep context local. Record scaffold hooks, telemetry and agent/git extras before execution; opt out unless wanted. Scratch goes under `<workspace>/.octocode/tmp/octocode-generate/`; remove only what you created.

Reuse verified results until inputs change. Report blockers and the next safe action.
