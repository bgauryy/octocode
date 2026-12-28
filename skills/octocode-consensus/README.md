# Octocode Consensus

Use [the skill](SKILL.md) to reconcile reviewer recommendations, check whether a team agrees or find a proposal everyone can accept. It returns a decision summary in the conversation, with unresolved objections and what would change the result.

## Example

> Five reviewers favor launch using one dashboard. Operations reports an eleven-minute rollback in the current rehearsal. The limit is ten minutes. Can we proceed?

Hold launch. The rehearsal exceeds the limit by one minute. The five reviewers share one source. Confirm the rehearsal matches the release, then repeat it after a fix. Record agreement separately from readiness to launch.

## Working with a team

Provide the proposal version, decision rule, eligible participants and their latest responses. Use separate facilitators, skeptics and verifiers when independent review is useful and available. With one agent, missing human approvals remain open.

For new options start with `octocode-brainstorming`. Use `octocode-hypothesis` to design a distinguishing experiment and `octocode-consensus` to settle the remaining disagreement.

## Install

From a project root with a release that includes this skill, run

```sh
npx -y @octocodeai/octocode-mcp skill install octocode-consensus --platform codex --project-dir .
```

Use `--global` for all projects. See the [skills guide](https://github.com/bgauryy/octocode/blob/main/skills/README.md). The skill needs no settings, scripts, credentials or external services.

If the result is unclear, supply the missing decision rule or current signoffs. If the skill is missing, check the installed version with `octocode-mcp skill list`.

## Why separate votes from evidence?

[RFC 7282](https://www.rfc-editor.org/rfc/rfc7282.html) describes how the IETF weighs objections in rough consensus. A [controlled comparison of agent decision protocols](https://aclanthology.org/2025.findings-acl.606/) found that outcomes varied by task. Neither source establishes the best rule for every team.
