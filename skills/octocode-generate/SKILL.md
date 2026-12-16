---
name: octocode-generate
description: "Load before proposing a first release, minimal user journey or implementation for a new app, CLI, library or service from scratch. Include early product advice without an existing codebase."
---

# Octocode Generate

For advice only, give a user journey and acceptance check, then stop before probing the workspace or creating files. For a word cap, aim for half and count the full reply.

For existing apps use `octocode-engineer`. Reuse evidence until inputs change.

Use a new or empty `<target>` (default `<workspace>/<slug>`). Plan outside it at `<workspace>/.octocode/octocode-generate/<slug>/` in `PRD.md`; split `design.md` or `plan.md` only for independent review or on request.

For planning only, stop at a `Proposed` plan with unresolved decisions. Mark provisional commands and pins; unrun application checks do not fail it.

## Flow

1. **Understand.** Establish outcome, audience, platform, constraints and target. Run `detect-workspace.mjs <target> --no-probe`; probe versions when needed within scope. Use [intake](references/intake.md) for consequential missing answers or authorization.
2. **Validate.** Use [requirements](references/requirements.md), the [PRD template](assets/prd.md) and `octocode-rfc-generator` when installed. Define feature IDs, observable acceptance and scope before technology; resolve blockers while continuing independent research.
3. **Select the base.** Use [starter selection](references/boilerplates.md) and [research](references/research.md). Inspect a fixed base or compare choices; record source/ref, coverage, adaptations and effects.
4. **Design.** Map feature → action → outcome → recovery, lifecycle paths and data/interface boundaries. For graphical UI read [design](references/design.md) and, for unresolved choices, [design resources](references/design-resources.md). Terminal interfaces use the branch below.
5. **Plan.** Order the first journey, commands, versions, integration and checks in the PRD. Use [toolchain](references/toolchain.md) for missing tools and [build quality](references/build-quality.md) for gates. Resolve dependencies with `check-versions.mjs`; complete tasks and RFC trace before building. Use the [separate plan template](assets/plan.md) when needed.
6. **Authorize.** A build request authorizes in-scope work; use [intake](references/intake.md#approve) only for unauthorized consequential effects or decisions. Prepare outcome, base, design and commands first.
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

On resume reconcile authorization, results and files; never recreate into a populated target. Reopen affected decisions only. Report progress, blockers, checked outcomes, unverified scope and next action.
