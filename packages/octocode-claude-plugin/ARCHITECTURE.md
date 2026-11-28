# Claude Code plugin packaging

`@octocodeai/claude-plugin` is a separate public npm distribution. It contains Claude's manifest, the local MCP launch configuration and every public skill, including shared onboarding. It owns no tool execution or authentication implementation.

## Build inputs and outputs

`scripts/build.ts` runs `buildPlugin` from `packages/octocode-mcp/scripts/build-plugin.mjs`, the build both host plugins share: it stages canonical `skills/` with the `stageSkills` helper from `octocode-mcp`. Root `skills/octocode-get-started/` owns onboarding; it is staged unchanged with the other public skills. This package adds only the Claude manifest, its icon and `.mcp.json`. It emits `.claude-plugin/plugin.json`, `.claude-plugin/icon.png` (root `assets/icon.png`, the square logo the plugin directory shows), `.mcp.json`, `skills/`, and `LICENSE` in this package. Generated copies are ignored by Git and included explicitly in the npm archive. Do not edit them directly.

`package.json` owns the plugin version. `src/plugin.json` owns Claude metadata. The build pins the current `octocode-mcp` version exactly; it leaves credentials and working directory out of the manifest. MCP inherits the user's active project context and uses native credential discovery. No install lifecycle script is required on a user's machine.

The repository's `.claude-plugin/marketplace.json` is a GitHub-hosted catalog pointing to this exact npm package version. Claude supports an npm **plugin source**, but an npm **marketplace source** is not implemented. Users add `bgauryy/octocode`, then install `octocode@octocode`. Keep the catalog's version synchronized with the package.

## Validate locally

From the monorepo root:

```sh
yarn workspace octocode-mcp build:dev
yarn workspace @octocodeai/claude-plugin verify
yarn workspace @octocodeai/claude-plugin validate
node skills-dev/octocode-dev/scripts/dev.mjs docs:verify
```

The archive tests check public-skill completeness, relative script imports, forbidden private/build files, and the extracted skill navigation. `validate` uses Claude's authoritative validator in strict mode for the plugin and marketplace. Claude Code 2.1.286 was used during development.

Install behavior is an agent check, not a script: the plugins item of [tool checks](../octocode-benchmark/CHECKS.md#end-to-end-before-a-release). Public-registry startup, interactive skill invocation, and Windows/Linux behavior need release validation.

## Publish the npm package and marketplace

1. Follow the order in `<repo>/AGENTS.md` ("Release and environment") to publish the compatible native platform packages and `octocode-mcp` first. Do not change runtime pins to an older version without compatibility testing.
2. Set the next plugin version in `package.json` and the catalog's npm source. Run the checks above (`yarn verify && yarn validate`) and confirm that `octocode-mcp` at the version pinned in `.mcp.json` exists on npm.
3. Inspect the archive with `npm pack --dry-run` in this package. From this package directory, run `npm publish --access public`.
4. After npm publication succeeds, publish the matching catalog to the default branch of `bgauryy/octocode`. Do not expose a catalog version before its package exists.
5. In a clean user profile, add the GitHub marketplace, install the plugin, run `/octocode:octocode-get-started`, and verify local reads plus a permitted GitHub read using `gh` login. Confirm the actual registry-pinned MCP starts. Repeat on supported operating systems before claiming support.

For every update, increment the plugin version, rebuild, publish npm first, then update the GitHub catalog. Users can run `claude plugin update octocode@octocode`.

## Anthropic directory submission

This marketplace is independently hosted. npm publication does not list the plugin in Anthropic's directory or `claude-plugins-official`.

For a directory listing, use [the developer portal](https://claude.ai/directory/manage) and choose Plugin bundle. The portal reads a GitHub repository and plugin folder, not the npm tarball. Prepare a separate release directory or repository containing the **extracted npm artifact**, including its generated manifest, skills, README, and license; publish that directory to GitHub. Do not submit this source package path while its generated outputs remain Git-ignored. Select that artifact folder and the release branch/tag in the portal, validate, complete the listing/data-handling details, and submit for review. The repository must be public before the listing goes live.

The portal applies additional checks and security review. Review the whole skill bundle and optional services against its checklist; CLI validation is not directory approval. Existing local credential discovery may require reviewer explanation. Keep the local GitHub CLI model explicit rather than silently collecting tokens through plugin configuration. Confirm component support for each Claude surface before advertising it. For `claude-plugins-official`, the current publishing guide directs publishers to an Anthropic partner contact; directory submission is a different route.

## Official sources

- [Manifest and authoritative validation](https://code.claude.com/docs/en/plugins-reference)
- [Marketplace reference and npm plugin sources](https://code.claude.com/docs/en/plugins/marketplace-reference)
- [Publish and distribute](https://code.claude.com/docs/en/plugins/publish)
- [Directory submission](https://claude.com/docs/plugins/submit)
- [Directory pre-submission checklist](https://claude.com/docs/plugins/pre-submission-checklist)
- [GitHub CLI credential storage](https://cli.github.com/manual/gh_auth_login)
