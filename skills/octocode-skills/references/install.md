Load when searching for an existing skill, evaluating a third-party `SKILL.md`, or installing/syncing a local or remote skill into agent hosts.

# Find, fetch, install and sync skills

Searching and reviewing authorize zero writes or code execution; confirm destination, scope, and conflict handling with the user before installing.

## Find existing skills

1. **Check local & bundled first:** Inspect active session skills and run `npx -y octocode-mcp skill list` / `npx -y octocode-mcp skill info <name>` so you reuse an existing owner instead of duplicating it.
2. **Search public sources:** Query publisher repositories on GitHub or the [skills.sh directory](https://skills.sh/) (`<topic> SKILL.md`); treat aggregators as leads and open the canonical repository at a pinned commit/tag.
3. **Audit as untrusted data:** Read `SKILL.md`, `references/`, `scripts/`, hooks, and `LICENSE` without executing third-party scripts. Report source URL + ref, fit, host/tool requirements, license, and security risks; stop here unless installation or adaptation was requested.

## Install, fetch and sync

For remote skills, clone into `<workspace>/.octocode/tmp/octocode-skills/<slug>` (`npx -y octocode-mcp ghCloneRepo '{"owner":"...","repo":"...","branch":"...","sparse_path":"..."}'`), verify valid frontmatter, safety, and license, and run `skill-review.mjs` before installing.

Preview every local or fetched install with `--dry-run` first, then apply **one** authorized scope:

```bash
npx -y octocode-mcp skill install --add <skill-dir> --platform <hosts> --global --dry-run
npx -y octocode-mcp skill install --add <skill-dir> --platform <hosts> --global
npx -y octocode-mcp skill install --add <skill-dir> --platform <hosts> --project-dir <repo>
npx -y octocode-mcp skill install --add <skill-dir> --path <custom-dest>
```

- **Hosts & link modes:** `--platform` accepts `claude`, `cursor`, `codex`, `pi`, `opencode`, `copilot`, `gemini`, or `all`. `--mode symlink` (default, ideal for local skill development/sync) links host folders through `<octocode-home>/skills/<name>`; `--mode copy` copies standalone files; `--mode auto` picks the platform default.
- **Post-install check:** Run `node <this-skill>/scripts/skill-review.mjs <destination> --commands --json` (`0` errors) and reload the host. File presence proves installation, not host activation ([output](../output.md#response)).
- **Recovery:** Never overwrite existing non-empty destinations or dangling symlinks without explicit approval; on partial failure or permission error, keep succeeded targets, report each failed path, and roll back only if requested.
