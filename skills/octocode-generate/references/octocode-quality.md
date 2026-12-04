Load for research and again after scaffolding, integration changes and final verification. Octocode supplies source evidence; the project's commands and observed user journeys supply execution evidence. Use the currently exposed schemas, not remembered field names.

# Octocode research and quality loop

Prefer the listed Octocode MCP tools; otherwise use an installed, authorized CLI (`octocode-mcp schema <tool> --view query`, then `octocode-mcp <tool> '<json>'`). Missing tools/authentication follow the read-only fallback in [research](research.md); do not bootstrap them before approval.

| Decision or check | Octocode route | Retain |
|---|---|---|
| Existing conventions and workspace constraints | `structureSearch` for manifests/configs/tests; `localFetch` for the deciding sections; `localSearch` for exact settings and scripts | Real paths, package boundaries, runtime, package manager and existing quality commands. No local source yet means inspect candidate remote source instead. |
| Starter implements the required features | `ghStructure` at a resolved ref; `ghGetFileContent` for README, manifests, entry points, schemas, tests, CI and lifecycle scripts | PRD feature → existing capability, adaptation or missing piece; license and unwanted services/hooks. A README claim is a lead until the relevant implementation is read. |
| Current usage and versions | `artifactSearch` resolves package version/source; `ghGetFileContent` reads release docs/examples; `ghSearchCode` finds concrete usages; history tools explain incompatible changes | Version/ref and exact source for commands, imports and configuration. Re-read search hits at the version being used. |
| Dependency trust | `securityCheck` for candidate repository and selected runtime packages/actions | Advisory status and required action. No known advisory does not prove a dependency safe; check the license and installation behavior separately. |
| Connect the generated path | `localSearch` locates route/action/config; `localFetch` reads it; `astSearch` or `lspSearch` traces definitions, references and callers | User action → route/handler → validation/auth → data change → visible response. Check that generated files are imported, exported or routed where intended. |
| Remove or replace starter features | Search exact symbols/settings, then confirm callers with `lspSearch`; use AST/graph tools when available for imports/dependencies | Consumers and config/CI references to change together. Unsupported or incomplete symbol indexing is a named gap, not proof that code is unused. |
| Quality commands cover the product | Read manifests, task-runner definitions, ignore files, tsconfigs, test discovery, bundler/exports and CI | The actual files/packages/targets each check covers. Script names alone do not establish lint/type/build coverage. |
| Diagnose a failure | Search the exact error in local code first, then official source/history for the selected release; read affected callers | Cause, owning layer, focused correction and the original failed check to replay. |

Frame each lookup around the PRD requirement or a concrete failure; batch independent questions. Read deciding lines, follow executable continuations needed for the claim, and report unread scope. Save source paths/ref/lines and findings in `context/`, linking the deciding evidence from the PRD or plan. Do not copy whole repositories into context.

After the first scaffold, compare its real manifest/config with the researched starter before adding templates or dependencies. After each meaningful integration, inspect the affected boundary and run its focused test. At final acceptance, use [build quality](build-quality.md) and replay PRD checks against the built artifact; a code search, advisory response or green compiler alone cannot establish the user's outcome.
