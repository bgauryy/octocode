---
name: octocode-generate
description: "Load this skill first when asked to build, make, scaffold, bootstrap or generate a new app, service, library or project on any platform: web, mobile, desktop, API, CLI or AI agent."
---

# Octocode Generate

Build what the user means, the way each tool works today. Scaffolders, boilerplates and SDKs change monthly: every command, flag and version comes from a lookup made in this run, never from memory. The scripts ([detect](scripts/detect-workspace.mjs), [versions](scripts/check-versions.mjs), [templates](scripts/apply-template.mjs), [verify](scripts/verify-project.mjs)) run as `node <skill-folder>/scripts/<name>.mjs` (Node 20+, JSON output, `--help`). Use a script for the step it covers; when the framework's own command does that step, run that command instead. A change to an existing app rather than a new project belongs to the `octocode-engineer` skill.

```mermaid
flowchart LR
  A[Understand intent] --> Q[Validate PRD with RFC workflow] --> R[Research and select starter] --> D[design.md] --> P[plan.md and trace] --> V{Scope approved?}
  V -- changes --> Q
  V -- yes --> B[Scaffold and first usable journey] --> G[Lint, types, tests, bundle and runtime proof] --> H[Hand over acceptance evidence]
```

The project goes in `<target>`, a new folder established in step 1 (default `<workspace>/<slug>`, where `<workspace>` is the folder you work from). Its documents live beside it in `<workspace>/.octocode/octocode-generate/<slug>/`: `context/` (user inputs and research), `PRD.md`, `design.md` and `plan.md`. Keep them outside `<target>`: scaffolders refuse a folder that is not empty.

## Flow

Use the [flow checkpoints](references/flow-checkpoints.md) and [Octocode evidence loop](references/octocode-quality.md) throughout. Prioritize validated outcomes, a suitable starter, a working critical journey, then proof from the delivered artifact. For web interfaces, read [web quality](references/web-quality.md); for reactive data, [state and caching](references/state-and-caching.md).

1. **Understand.** Use [intake](references/intake.md) to resolve missing intent, audience, outcomes, platform, constraints, target and references. Save inputs to `context/`. Run `detect-workspace.mjs <target> --no-probe` and inspect existing conventions; version probes wait for approved setup because tool shims may bootstrap. Do not ask again for supplied answers.
2. **Validate requirements.** Follow [requirements validation](references/requirements.md) and use `octocode-rfc-generator` when installed to draft `PRD.md` from the [PRD template](assets/prd.md). Define scope, critical journeys, feature IDs and acceptance checks before choosing a stack. Resolve product blockers; label assumptions and keep independent research moving.
3. **Research and choose a starter.** Use [Octocode research](references/research.md) and [starter selection](references/boilerplates.md) to compare suitable official templates/examples, maintained boilerplates and a minimal CLI against the PRD. [Presets](references/presets.md) and catalogs are leads: [web/monorepos](references/stacks-web.md), [mobile/desktop/games](references/stacks-apps.md), [services/CLIs/libraries/AI](references/stacks-services.md), [boilerplates](references/boilerplate-catalog.md). Inspect implementation, manifests, quality scripts and hooks before selecting a pinned base. Features use [libraries](references/libraries.md), [frontend libraries](references/libraries-frontend.md), [integrations](references/integrations.md) and [backends](references/integrations-backends.md); tools use [toolchain](references/toolchain.md), [lint/test tools](references/toolchain-lint-test.md) and [package managers](references/package-managers.md).
4. **Design.** Map PRD features to entry, navigation, action, result and recovery. For visual UI, follow the [design workflow](references/design.md) and [design resources](references/design-resources.md): inspect references, choose direction, specify layout, tokens, states and motion. Mocks and existing brand decisions lead. Write `design.md` from the [design template](assets/design.md), including data, architecture/API and source-backed decisions. Nonvisual projects omit visual research and sections.
5. **Plan.** Write `plan.md` from the [plan template](assets/plan.md): starter coverage/adaptations, PRD feature/task/check mapping, exact commands, versions, integrations/env and [build quality](references/build-quality.md). Check dependencies with `check-versions.mjs [--project <target>] <specs>`: npm, `crates:`, `pypi:`, `go:`, `maven:`, `nuget:`, `rubygems:`, `packagist:`, `pub:`, `hex:` and `jsr:`. Add `missingPeers` for Yarn; a permitted package-manager dry run settles transitive peers. Complete PRD tasks/prerequisites from inspected starter paths and run the [RFC trace or fallback](references/requirements.md#use-the-rfc-skill).
6. **Approve.** Show the PRD, design and plan with their source-backed recommendations and ask the [approval question](references/intake.md#approve), unless approval already covers this scope. Before approval, use existing authorized research tools and local helpers; do not run scaffolders, installers or downloaded code, or write project files.
7. **Build.** Create from the approved pinned starter non-interactively; inspect the generated files and establish the [scaffold baseline](references/build-quality.md#verify-in-order). Fill only gaps with `apply-template.mjs <target> <templates> --pm <pm>` (dry run first; `--list` shows choices) or hand-written code. Install resolved versions. Establish tokens/representative screen for visual UI, then connect the first critical journey through real boundaries before expanding. Use Octocode to inspect wiring and callers, and meaningful tests to verify behavior.
8. **Prove.** Follow [build quality](references/build-quality.md): confirm gate coverage, format, then run `verify-project.mjs <target>` (`--gate <gate>=<command>` overrides inferred commands). Check the produced bundle/package and production-equivalent runtime, replay PRD acceptance, and apply [web](references/web-quality.md#prove-the-build) and [visual](references/design.md#review-the-rendered-ui) checks where relevant. Fix the cause and rerun affected checks; if a repeated failure yields no new evidence, report the blocker and request only the input needed to proceed. Stop processes you started by PID.
9. **Hand over.** Write checked README/AGENTS commands, link the PRD acceptance results and record gaps. Required checks passing earns `Built` for design/plan and `Implemented` for the accepted PRD; otherwise preserve the incomplete status and report failed/unverified scope.

Write only the tests the [test rule](references/toolchain-lint-test.md#test) names. Keep the user oriented: one line when each step starts, and on failure, what broke, why and the next step.

| Safeguard | Rule |
|---|---|
| Effects | Never commit, push, deploy or create cloud resources or repositories unasked; `git init` only in a new, empty folder. |
| Secrets | `.env` stays git-ignored; `.env.example` documents every variable; keys never appear in code or the plan; `context/` stays local. |
| Scaffolder extras | Agent files (`AGENTS.md`, skills, `.claude/settings.json`), telemetry, git init or install hooks that a CLI or boilerplate adds go in the plan, with the opt-out flag passed unless the user wants them. |

Return the PRD/design/plan paths, chosen starter, what was created, acceptance/build/visual results, evidence, run commands and anything not verified. Done when the approved product outcomes and required checks pass, or the blocked/unverified scope and next deciding action are reported.
