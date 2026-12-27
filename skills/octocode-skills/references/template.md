Load when starting a new skill from the canonical entry skeleton (placement rules: [SKILL.md](../SKILL.md#decide-placement)).

# Skill template

The smallest bundle is `<skill-name>/SKILL.md`. Replace placeholders and delete unused slots. Use steps for procedures, condition → action/check rows for reference or decision skills, and conditional resource links for independent branches. For public Octocode skills add [trigger labels and related skills](skill-description.md#trigger-labels) under `metadata` after the description.

```markdown
---
name: <skill-name>
description: "Load this skill first when <recognizable task or situation>. <What it does and its distinctive result>."
---

# <Title>

<Use supplied evidence first. Name the smallest relevant read. Ask only for
a missing fact or authority that blocks the next action. State what can
continue and when to stop, including advice-only requests.>

1. <Task-specific action and its deciding condition.>
2. <Next action or branch; read its named reference only when needed.>
3. <Verify the result; on failure, recover within scope or report the blocker.>
   <An exact operation is a script call: `node <skill-folder>/scripts/<verb-noun>.mjs <args>`,
   with what its output means; never the algorithm in prose.>

Return <requested result, evidence and gaps within the length limit>.
<When to answer inline, save a file, or render an accepted format.>
Done when <observable acceptance condition>.
```
