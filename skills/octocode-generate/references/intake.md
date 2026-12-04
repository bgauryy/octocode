# Intake

Load for the first reply, and again to ask for approval and record answers. Aim for one question round, then the PRD, design and plan. Use the host's question tool within its question/option limits, recommended choices first and free text for the idea; use multi-select only if supported. Without such a tool, ask in one short message. Skip what the request, repository or `detect-workspace.mjs` already answers.

## Ask what first

| Ask | Why it matters |
|---|---|
| What are you building, for whom, and its core features (a sentence plus a short list) | Preset, scope, data and auth |
| Primary journey, what success means, and any relevant discovery, connection, offline or freshness constraints | Critical paths, public/private routes, performance and cache decisions; infer from supplied context before asking |
| Where it runs: web, iOS/Android, desktop, server/API, edge, CLI, library, browser extension | Platform catalog |
| Target folder and project name (default: a new folder `<slug>` in the current one) | Where the scaffold runs; it must be new or empty |
| Mocks or references to build from: designs or screenshots, a Figma export, an API spec, sample data, a site or app to resemble; for visual UI, existing brand and looks to use or avoid | Fixed decisions for the design brief; absent mocks lead to product-specific design research |
| Hard constraints: a required language, framework, host or existing backend (Firebase, Supabase, Wix, Base44, MongoDB); budget or compliance | Which preset or alternative |
| Recommended stack, or choose each piece | Whether a second round is needed |

Save every file or link the user gives to `<workspace>/.octocode/octocode-generate/<slug>/context/`, one file per item plus a `README.md` that lists each with a line on what it shows. An image pasted into the chat may not exist as a file: describe it in `context/README.md` (screens, text, colors, layout) and ask for the file when exact assets matter (logos, icons). Read images with the host's image support, or `clasify` with the image as an asset. Read reference sites with `clasify` `source:{"url":…}` or the host's web tools. Note in the plan what each item decided: screens, fields, flows, style.

## When to ask more

- **Second round.** Only when the user wants to choose each piece, or a costly choice stays open: data ownership, auth, a hosted backend, or a runtime/package-manager constraint affecting compatibility. Offer the relevant options from [integrations](integrations.md) and [backends](integrations-backends.md) with docs links; routine tooling defaults need no extra round.
- **Services.** Ask only about a relevant service decision the request leaves open. Skip services already excluded or unrelated to the product; optional analytics, monitoring, payments and email default off. Tracking needs the user's yes.
- **Brainstorm.** When the idea is still open (no clear features, or the user asks for ideas), offer a short brainstorm before planning: the `octocode-brainstorming` skill when installed, otherwise 3–5 directions with a one-line trade-off each. Offer it; do not force it.

Validate outcomes and scope through [requirements](requirements.md) before choosing a starter. Resolve routine implementation choices through evidence and [presets](presets.md), recording assumptions; do not ask the user questions that repository research can settle.

## Approve

After `PRD.md`, `design.md` and `plan.md` exist and the feature/task/check trace is complete, show their paths and a short summary (outcomes and scope, chosen starter and gaps, stack, visual direction when applicable, integrations, commands and open questions). Reuse approval already covering this scope; otherwise ask through the question tool:

| Option | Then |
|---|---|
| Approve and build (recommended) | Record approval in `plan.md`, mark the PRD `Accepted`; start building |
| Correct the product or scope | Revise the PRD and affected design/plan decisions; resolve blockers before approval |
| Change the design | Revise `design.md` and the plan rows it affects; ask again |
| Change the stack or services | Revise `plan.md`, re-run the affected research; ask again |

Building starts only on an explicit approval.

## Record

Record product answers in the PRD and implementation constraints in the plan, marked `user`, `detected` or `assumed`; list context items and reuse the PRD IDs. An assumption the user later rejects reopens only decisions that rest on it.
