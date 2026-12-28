Load when writing or changing a skill's name or description, or when a host fails to select the skill or selects it for a neighbor's request.

# Skill name and description

The body cannot rescue a trigger the host never selects. Check the actual served listing, including stale overrides, against intended and neighboring requests.

- Match the stable folder name: 1–64 lowercase ASCII letters, digits and single hyphens; no leading/trailing hyphen.
- Describe both the action and the questions the skill can answer. If the host skips advice requests, test “Load this skill before answering questions or giving advice about …” followed by the specific task. Compare with the current description on fresh advice, direct action and unrelated prompts.
- Put the requested deliverable first when skills overlap. A merge verdict belongs to PR review, a clickable dependency map to Graph, and a written set of test cases to Test Plan. Separate neighbors by that deliverable and the intent wording; the description names no other skill and carries no “Not for …” clause. Put handoffs to neighbors in the body, beside the input branch they serve.
- For jobs agents believe they can do alone (research, debugging, docs), name the shortcut it replaces in the lead (“before searching or reading files yourself”); recheck no-skill requests for false triggers.
- Respect the 1,024-character format limit; it is not a target. Public Octocode skills require one JSON-string `description:` line because the native build embeds it. Other hosts may accept other YAML forms.
- Check each claim in the description against an action the skill performs, and include the distinguishing capability. Keep procedure, commands, setup steps and quality claims in the body; leave out exhaustive keywords and marketing.

## Trigger labels

In public Octocode skills, put the name and description first. Under `metadata.labels` list distinct whole words and phrases from the description as a comma-separated string. Keep phrases intact, including acronyms and file names. Choose terms that distinguish the requested task from adjacent tasks. Mirror their order in the catalog's Labels column.

Use labels to shortlist candidates. Read the description to decide whether the task fits. A label alone grants no authority to act. Hosts may ignore custom metadata.

## Related skills

For public Octocode entries, list optional neighbors as one space-separated string in the existing frontmatter metadata map. Keep other metadata intact.

```yaml
metadata:
  labels: "brainstorm, alternatives, compare options, resource allocation"
  related-skills: "octocode-reasoning octocode-hypothesis"
```

Use canonical names once, in the same order as the catalog's related links. Name the task each link serves in the catalog. A link suggests a different deliverable, never an automatic call, installation or permission. Verify with [the route check](run-checks.md#3-run-structural-checks).
