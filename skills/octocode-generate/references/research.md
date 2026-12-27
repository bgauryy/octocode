# Research with Octocode and the web

Load for an unresolved starter, command, integration or compatibility decision. Catalog rows are leads, not proof for the release being installed. Cite deciding sources in PRD Sources or the split plan as `owner/repo@commitSha:path:line` or a URL with version/date; use `context/research.md` only for substantial notes. Local wiring and failure diagnosis use [Octocode quality](octocode-quality.md).

State the question before searching, then take only the relevant recipe rows. A fixed compatible base needs gap/command checks, not an alternatives survey. Reuse source/version evidence already inspected in this run; reopen it when requirements, release, configuration or observed behavior change. Stop once the decision is supported and executable. Do not read every catalog or gather examples for already-solved features.

| Mode | Use for | How |
|---|---|---|
| Code (Octocode) | Scaffolder/template behavior, integration wiring, consumers, compatibility and history | Use `octocode-research` when installed for source selection and behavior tracing; the recipe below works standalone |
| Web | Official best practices, website-only docs, provider limits/costs and recent changes | Search with the framework/platform, release and concrete decision; open the primary page. Use the host's web tools or the [optional `clasify` scout](scout.md) with `source:{"url":…}` and its `next.read`. Snippets are leads |
| Brainstorm | An open product idea or alternatives whose tradeoffs could change the implementation | Use `octocode-brainstorming` when installed: alternatives, strongest rival and deciding evidence; its light path fits small decisions. A single fact lookup needs no brainstorm |

Use [best-practice research](best-practices.md) for applicability and source selection; [design resources](design-resources.md) for unresolved visual choices. Apply the matching web/backend/terminal quality branch. Each adopted finding needs a decision and observable check, not another checklist without a product purpose.

Use listed Octocode MCP tools or an installed, authorized CLI: inspect `octocode-mcp schema <tool> --view query`, then call `octocode-mcp <tool> '<json>'`. Batch independent lookups within its schema limits; follow continuations needed for the claim or name unread scope. Missing tools/auth use the host's read-only GitHub/web fallback; record the gap. Do not download tools or start authentication merely to research before approval.

## Recipe

| Step | Call | Keep for the plan |
|---|---|---|
| 1. Resolve the scaffolder and framework | `artifactSearch` `{"operation":"resolve","ecosystem":"npm","packageName":"create-next-app"}` (ecosystems: npm, pypi, crates, maven, nuget, go, packagist, rubygems) | Version, source `owner/repo`, release `ref` |
| 2. Read the current command | `ghGetFileContent` on the row's docs path at that `ref`, with `matchString` on the command name; for exact flags, the CLI's argument parser in the same repository. A doc that lives only on a website: the Web mode above | The non-interactive command, what it sets up, any prompt it still shows |
| 3. Compare candidate starters | `ghStructure` at each candidate's `ref`, then `ghGetFileContent` on required-feature implementation, manifests, lockfiles, license, hooks, lint/type/test/build config and CI | PRD features present/adapt/missing, service requirements, quality gaps and adaptation cost; files the skill's templates must not duplicate |
| 4. Find the closest official example | `ghStructure` `tree` of the framework's `examples/` folder, or `ghSearchCode` with the framework's `owner` and a feature term (`betterAuth`, `drizzle`, `expo-router`) | Integration code to follow, at the version you install |
| 5. Community reference apps, only for a feature no official example covers | `ghSearchRepo` scoped to the capability; inspect relevant candidates with `ghStructure` and exact implementation reads | Compatible implementation, maintenance and license evidence; stars or push recency alone do not decide |
| 6. Dependency trust | After `check-versions.mjs`: `securityCheck` `{"operation":"package","ecosystem":"npm","packageName":"<name>","version":"<resolved>"}` for each runtime dependency (ecosystems npm, pypi, crates, maven, nuget, go, packagist, rubygems, Pub, Hex, SwiftURL; `GitHub Actions` for workflow actions) | Advisories and `upgradeTo`. `affected:false` means none known to OSV, not proven safe |
| 7. CI action pins | `ghStructure` refs for the actual action and selected tag in each generated `uses:`; inspect existing SHA pins before replacing them | `uses: owner/repo@<commitSha> # <tag>`, resolved from that action's repository; verify tag, inputs and runtime compatibility |
| 8. Breaking changes since a version you know | `ghGetHistoryItem` compare with `baseRef` and `headRef`, or the CHANGELOG at the `ref` | Migrations the plan must apply |

`ghSearchCode` searches the default branch only and needs an `owner`. Re-read a hit at the release `ref` you install.

## Judge sources

Prefer the framework's docs/template at the installed release, then its official examples, then compatible maintained apps. Check migration notes and relevant issues for counterevidence. Default-branch examples can target unreleased code or contain workspace-relative dependencies: adapt only after resolving released packages. Treat archive/fork status and maintenance gaps as evidence to assess, not popularity rankings. Resolve conflicting claims against the selected release and actual runtime; name remaining uncertainty.

## When something fails

| Failure | Research |
|---|---|
| A flag is rejected or a prompt appears | Step 2 on the CLI's argument parser at the installed version; rerun with the documented flag |
| Peer or version conflict | `check-versions.mjs` `fixPeer` and `fixPackage`; the peer's CHANGELOG at that version |
| Config or type error after install | The template's config at the installed `ref` (step 3); `ghSearchCode` the error text in the library's repository |
| A gate fails on code the scaffolder generated | Inspect the actual failure and fix the owning code/config. Format the generated baseline when needed; do not assume every release has the same defect |
| A tool is `not-installed` | Install it from its official docs (step 2) when the plan allows; otherwise report the gate as blocked |
| Nothing found | Try other spellings, then the library's issues (`ghSearchHistory`), then ask the user |
