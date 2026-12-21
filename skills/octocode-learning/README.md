# Octocode Learning (beta)

Give your agent feedback after a task. “Good review, keep linking each finding to the source line” gives it something to repeat. “Great job” alone saves nothing.

## Install

With a build that lists `octocode-learning` in `octocode-mcp skill list`, run this from the project root for Codex.

```sh
octocode-mcp skill install octocode-learning --platform codex --project-dir .
```

The [skill](SKILL.md) has no settings, scripts or API keys. If your agent misses feedback, name `octocode-learning` in your message. See the [skills guide](https://github.com/bgauryy/octocode/blob/main/skills/README.md) for other hosts.

## Use your lessons

If your agent has memory tools, it uses them to find, save and update lessons. It leaves `.octocode/LEARN.md` untouched and reports any failure to save.

Without memory tools, the agent needs project file access. It creates `.octocode/LEARN.md` in the project root on the first lesson. You can edit the file directly or ask the agent to read it before a later task. Check your project's ignore rules before sharing changes.
