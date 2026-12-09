Load when auditing, rating, or validating a skill or skill collection, or after editing any skill file or script.

# Audit, rate and validate skills

## 1. Define test prompts and rate agent flow quality

Record at least an **ordinary task**, a **branch/missing-input task**, a **neighbor-owned request**, and a **no-skill request**. Rate structure and agent ergonomics across five concrete axes (never by raw byte count alone):

| Axis | High-leverage pass criteria | Failure symptom |
|---|---|---|
| **Trigger clarity** | Deliverable-first `"Load this skill first when..."`; zero `"Not for..."` or neighbor names | Missed activation or false triggers on neighbor prompts |
| **Lobby-as-map** | `SKILL.md` (`<= 50` lines) maps each request mode to an action sequence + **1-hop** guide | Agent guesses, explores folders blindly, or bounces across 2–3 sub-indexes |
| **Actionable density** | `condition -> action -> check` (`<= 50` lines/file); zero textbook filler or repeated sentences | Important safety/edge rules buried in glossary prose |
| **Minimal script surface** | Only fast, high-frequency scripts not covered by host tools; all answer `--help` | Forced temp-file ceremony or redundant wrapper scripts |
| **Standalone portability** | Zero `link-escapes-skill` hits; works when copied outside the monorepo | Broken relative `../../` links or unbundled imports |

## 2. Run structural, command, tell and size checks

`<this-skill>` is the installed `octocode-skills` directory (`errors` exit `1`; `warnings` exit `0` and must be fixed or justified):

```bash
node <this-skill>/scripts/skill-review.mjs <target> --commands --tells --sizes --json
node <this-skill>/scripts/skill-review.mjs --collections <root> --commands --tells --sizes --json
node <this-skill>/scripts/skill-review.mjs --self-test
```

Key findings: `description-negative-clause`, `skill-length` / `doc-length` (`> 50` lines), `link-escapes-skill`, `scratch-outside-skill-folder`, `script-usage-missing`, `script-help-missing`, `command-flag-unknown` (`--commands`), `tell-repeated-sentence` / `tell-must-never` (`--tells`), and stage byte budgets (`discovery`, `entry`, `routedTotal` with `--sizes`). In the Octocode repository also run `node skills/common/build.mjs --check`, `node skills-dev/octocode-dev/scripts/dev.mjs skills:check`, and `docs:verify` (fix shared files in `skills/common/` and run `node skills/common/build.mjs`).

## 3. Exercise commands, standalone copy and host activation

1. Run every changed script on normal and invalid inputs in `<workspace>/.octocode/tmp/octocode-skills/`.
2. Copy the skill alone to a scratch folder and verify required imports and links resolve without repository siblings.
3. Claim activation gains only from fresh before/after target-host runs holding model and permissions constant; otherwise list live activation under `Unchecked` ([output](../output.md#response)).
