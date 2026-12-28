Load when local source exists and wiring, consumers or verification scope needs inspection. Remote starter/version research belongs to [research](research.md). Octocode supplies source evidence; commands and observed journeys supply execution evidence.

# Octocode research and quality loop

Use available Octocode tools and their current schemas; CLI and missing-tool fallback are in [research](research.md). Reuse already-inspected boundaries unless a change or failure affects them.

| Decision or check | Octocode route | Retain |
|---|---|---|
| Existing conventions and workspace constraints | `structureSearch` for manifests/configs/tests; `localFetch` for the deciding sections; `localSearch` for exact settings and scripts | Real paths, package boundaries, runtime, package manager and existing quality commands. No local source yet means inspect candidate remote source instead. |
| Connect the generated path | `localSearch` locates route/action/config; `localFetch` reads it; `structureSearch` `match` or `lspSearch` traces definitions, references and callers | User action → route/handler → validation/auth → data change → visible response. Check that generated files are imported, exported or routed where intended. |
| Remove or replace starter features | Search exact symbols/settings, then confirm callers with `lspSearch`; use AST/graph tools when available for imports/dependencies | Consumers and config/CI references to change together. Unsupported or incomplete symbol indexing is a named gap, not proof that code is unused. |
| Quality commands cover the product | Read manifests, task-runner definitions, ignore files, tsconfigs, test discovery, bundler/exports and CI | The actual files/packages/targets each check covers. Script names alone do not establish lint/type/build coverage. |
| Diagnose a failure | Search the exact error in local code first, then official source/history for the selected release; read affected callers | Cause, owning layer, focused correction and the original failed check to replay. |

Frame each lookup around the PRD requirement or a concrete failure; batch independent questions. Read deciding lines, follow executable continuations needed for the claim, and report unread scope. Save source paths/ref/lines and findings in `context/`, linking the deciding evidence from the PRD or plan. Do not copy whole repositories into context.

After the first scaffold, compare its real manifest/config with the researched starter before adding templates or dependencies. After each meaningful integration, inspect the affected boundary and run its focused test. At final acceptance, use [build quality](build-quality.md) and replay PRD checks against the built artifact; a code search, advisory response or green compiler alone cannot establish the user's outcome.
