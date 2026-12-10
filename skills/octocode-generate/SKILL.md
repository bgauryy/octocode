---
name: octocode-generate
description: "Load this skill first when asked to build, make, scaffold, bootstrap or generate a new app, service, library or project on any platform: web, mobile, desktop, API, CLI, TUI or AI agent."
---

# Octocode Generate

Turn the user's outcome into a verified project. Changes to an existing app belong to `octocode-engineer` when installed. Read only resources for the current decision; reuse inspected evidence until its inputs change.

Use a new or empty `<target>` (default `<workspace>/<slug>`). Keep planning outside it at `<workspace>/.octocode/octocode-generate/<slug>/`. Start with `PRD.md`; keep design, commands and evidence in its sections while reviewable. Split out `design.md` or `plan.md` only when their detail needs independent review, or the user requests it. Scope governs depth, never acceptance quality.

For a planning-only request, stop with the proposal and named unresolved decisions; keep it `Proposed`. Do not ask for implementation approval or treat unrun application checks as a failed planning task. Clearly distinguish provisional commands/pins from an execution-ready plan.

## Flow

1. **Understand.** Establish outcome, audience, platform, constraints and target from the request/context. Run `detect-workspace.mjs <target> --no-probe`; tool-version probes wait for approved setup. Use [intake](references/intake.md) only for consequential missing answers or an approval question; do not repeat supplied answers.
2. **Validate.** Follow [requirements](references/requirements.md) and the [PRD template](assets/prd.md); use `octocode-rfc-generator` when installed. Define feature IDs, observable acceptance and scope before choosing technology. Resolve product blockers; continue research independent of pending answers.
3. **Select the base.** Follow [starter selection](references/boilerplates.md) and [research](references/research.md). Inspect a fixed base's gaps; compare alternatives only for open choices. Keep the source/ref, feature coverage, required adaptations and effects. Stop when the choice is supported and executable.
4. **Design.** Map feature → entry/action → outcome → recovery, including relevant first-run, return and shutdown paths; specify data and interface boundaries. For graphical UI, read [design](references/design.md), using [design resources](references/design-resources.md) for unresolved decisions. Terminal interfaces use the terminal branch below.
5. **Plan.** Order the first usable journey, commands, versions, integration setup and checks in the PRD. Use [toolchain](references/toolchain.md) for missing tooling and [build quality](references/build-quality.md) to choose applicable gates. Resolve selected dependencies with `check-versions.mjs`; complete tasks and the RFC trace before approval. Use the [separate plan template](assets/plan.md) only when needed.
6. **Approve.** Present the concrete outcome, base, design and commands. Reuse approval covering this scope; otherwise ask via [intake](references/intake.md#approve). Before it, use authorized read-only research/helpers; no scaffolders, installers, downloaded code or project writes.
7. **Build.** Create from the approved pinned base, inspect actual files and establish baseline checks. Fill only gaps with `apply-template.mjs <target> <templates> --pm <pm>` (dry run before `--write`). Connect the first complete journey and recovery before expanding; for UI inspect a representative screen first.
8. **Prove.** Follow [build quality](references/build-quality.md): inspect gate scope, format, run `verify-project.mjs <target>` with planned overrides/selections, then exercise the delivered artifact and PRD checks. Fix the owning cause and rerun affected checks. Stop owned processes by PID; report blockers when further attempts yield no new evidence.
9. **Hand over.** Provide checked run commands, artifact paths, acceptance evidence and failed/unverified scope. Mark the accepted PRD `Implemented` only when required checks pass; separate design/plan files then become `Built`.

## Read only the applicable branch

| Decision still needed | Resource |
|---|---|
| Stack or starter is open | [Presets](references/presets.md); matching catalog: [web/monorepos](references/stacks-web.md), [native/games](references/stacks-apps.md), [services/libraries/AI](references/stacks-services.md), [Rust services](references/stacks-rust.md), [CLI/TUI](references/stacks-terminal.md); [boilerplates](references/boilerplate-catalog.md) when bundled features help |
| Product/architecture guidance or alternatives remain unresolved | [Find applicable best practices](references/best-practices.md); [research routes](references/research.md) |
| Feature exceeds platform facilities | [Libraries](references/libraries.md), [frontend](references/libraries-frontend.md); for required services, [integrations](references/integrations.md) or [backends](references/integrations-backends.md) |
| Web delivery or asynchronous data | [Navigation, SEO and performance](references/web-quality.md); [state, reactivity and caching](references/state-and-caching.md) |
| Service/worker or terminal behavior | [Backend lifecycle and contracts](references/backend-quality.md); [CLI/TUI interaction and recovery](references/terminal-quality.md) |
| Lint/test/build tools or package-manager setup is missing | [Tool selection and test rule](references/toolchain-lint-test.md); [package managers](references/package-managers.md) |
| Inspect local wiring, consumers or a failure | [Octocode quality loop](references/octocode-quality.md) |

## Tools and boundaries

Helpers: [detect](scripts/detect-workspace.mjs), [versions](scripts/check-versions.mjs), [templates](scripts/apply-template.mjs), [verify](scripts/verify-project.mjs). Run `node <skill-folder>/scripts/<name>.mjs` (Node 20+, JSON; `--help` gives inputs, effects and exit codes). Prefer the framework command when it owns the operation. Verify external command flags and versions at the selected release; never treat catalog snapshots as current pins.

Never commit, push, publish, deploy or create cloud resources/repositories unasked. Keep secrets out of code/documents; git-ignore `.env`, document variables in `.env.example`, and keep context local. Record scaffold hooks, telemetry and agent/git extras before execution; opt out unless wanted. Scratch goes under `<workspace>/.octocode/tmp/octocode-generate/`; remove only what you created.

On resume, reconcile approval, recorded results and actual files; never rerun creation into a populated target. Reopen only decisions affected by new evidence or scope. Keep the user informed of meaningful progress and blockers. Completion requires the approved outcomes and applicable checks, or an explicit blocked handoff naming unverified scope and the next deciding action.
