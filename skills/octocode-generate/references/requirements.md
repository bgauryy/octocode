Load after intake and before selecting a starter. Revisit when research or a user correction changes scope. The output is `PRD.md` beside `design.md` and `plan.md`, outside the empty project target.

# Validate the intended product

## Turn the request into checkable requirements

Restate the problem, users, present workaround, desired outcome and constraints in plain language. Separate explicit requirements, detected facts, assumptions and unresolved choices. A requested technology is a constraint; a starter's available features are not requirements.

Write the critical journeys as entry/preconditions → action → visible outcome → recovery. Give each in-scope feature an `F` ID and a concrete example; give each acceptance check a `V` ID with Given–When–Then behavior. Rank Must/Should/Could/Won't from the request, explain exclusions, and identify requirements that conflict or cannot be tested yet.

Validate your interpretation against the user's words and supplied context. Ask a targeted question only if the answer could change the product, scope, data ownership, permissions or another costly decision. Keep independent research moving while a question is pending; do not choose a dependent starter or implement an unresolved requirement. A complete request needs no extra “is this correct?” round: show the interpretation in the PRD and reuse the existing approval boundary.

## Use the RFC skill

When installed, load `octocode-rfc-generator` and apply its framing, alternatives, prerequisites, feature/task/check trace and blocker rules. Request the product proposal at the generation workflow's `PRD.md` path, using its output structure and header. That invocation authors one product document; the generation workflow owns the downstream design and executable plan, which link to it rather than redefine requirements. Do not create a second `RFC.md` for the same decision.

Start from the [PRD template](../assets/prd.md). During initial validation it is `Proposed`: product outcomes and acceptance are concrete, while technical decisions and task locations can remain explicitly unresolved. Research the starter next, then fill those task locations and prerequisites from inspected sources before seeking implementation approval. An incomplete trace is a draft, not a ready plan.

Before the approval step, run `node <rfc-skill-folder>/scripts/rfc-trace.mjs <generation-folder>/PRD.md` when that skill is installed. Resolve undefined IDs, missing feature/task/check coverage, dependency cycles and source/link gaps; inspect every Given–When–Then check for the actual user outcome. The checker establishes structural traceability, not whether the user wanted the feature or the app works.

If the RFC skill is unavailable, use this bundled workflow and template without installing it. Manually check `F → T → V` coverage, task order, prerequisites, sources and blocking questions; record that automated RFC trace was not run. Keep the same product acceptance standard.

## Ownership and change

| Artifact | Owns | Links forward |
|---|---|---|
| `PRD.md` | Problem, users, scope, feature IDs, acceptance outcomes, product decisions and blockers | Tasks identify implementation boundaries and reference the matching plan steps. |
| `design.md` | Journeys, visual/interaction decisions, data and interface contracts | Each journey names its PRD feature/check IDs. |
| `plan.md` | Starter choice, exact commands, versions, implementation order and check evidence | Each task/gate names the requirements it implements or validates. |

Keep source requests and research in `context/`. Link to the same facts rather than copying conflicting requirement tables into every document. Technical research may revise feasibility and implementation, but cannot silently remove a Must feature. Resolve a scope change with the user when it changes what they asked for.

## Ready for implementation

The intended outcome is clear; Must features have tasks and acceptance checks; the chosen starter supports them; product/technical decision blockers are resolved; remaining execution details have an owner and trigger; the design and plan reference the same IDs. Review the three artifacts together and reuse approval already recorded for that scope. On acceptance set the PRD to `Accepted`; only verified implementation earns `Implemented`. Failed/unverified work stays visible in the plan.
