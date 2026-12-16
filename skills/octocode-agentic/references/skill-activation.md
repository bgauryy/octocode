# Skill activation

## Build the request sets

- A host-activation claim needs host runs; description-only routing checks whether descriptions separate skills, not whether the host loads them.
- Write requests before editing any description: implicit intent, missing details ("why is this page slow?" with no URL), near-misses owned by a neighbor skill, requests that need no skill.
- Tuning set inspected while editing; sealed-test set ([splits](eval-cases.md#splits-and-exposure)) written before tuning results open, run once on final descriptions.
- Run from a small representative project, not an empty folder.

## Run through the host

Write the requests once as `requests.jsonl`, one `{"id","set","expected"}` per line (`expected`: the skill that must load first, or `null` for a no-skill request). Save each run's stream as `runs/<arm>/<id>.jsonl` (`<id>.<repeat>.jsonl` for repeats):

```bash
claude -p "<request>" --model <model> --output-format stream-json --verbose --no-session-persistence > runs/<arm>/<id>.jsonl
```

- Run each request in a fresh headless session with the production tool and permission policy. Keep the same policy, timeout, and concurrency for both arms; bound concurrent runs to avoid resource contention. Record host version, model and policy beside the runs. A restricted-tool check measures that restricted condition only.

## Score

Run [activation-tally.mjs](../scripts/activation-tally.mjs) with `node <skill-folder>/scripts/activation-tally.mjs runs --expected requests.jsonl`. It scores the first top-level `Skill` call by `input.skill`. See `--help` for exit codes.

Count a matching first call as `correct`, a different choice as `wrongRoute` and no call as `miss`. On unrelated requests check `correctRejection` versus `falseTrigger`. A call alone does not establish successful loading.

- Report `sets[]` (correct, misses, wrong routes and false triggers per set and arm, with run counts) and the host version and model from `runs[]`. Exit 1 means `missing[]` requests or `runError` runs: rerun them or report the coverage gap. Exit 2 is bad input, such as a run file that names no request.
- Run each arm at least twice; a difference between arms smaller than the difference between two runs of one arm is not a result.

For regression tests add `--strict`. Exit 1 and `ok: false` flag incomplete coverage, malformed events, incorrect routing or a failed or unscored sequence, text, length or context check. Inspect the affected runs. Default mode still scores selection independently.

## Check every required skill and output detail

Keep `expected` for first-call comparisons. Add `"expectedSkills":["octocode-brainstorming","octocode-hypothesis"]` to require those two top-level calls once each in order. Use `[]` with `"expected":null` for no calls. The `sequenceCheck` matches host results by call ID. Missing or ambiguous results are unscored. An explicit tool error fails. A successful tool result alone cannot establish that the model followed the instructions.

Add `"requiredText":["--strict","--out"]` for required literals. The `textCheck` reports missing zero-based indexes without printing the answer. Long option names match whole flags. Other entries use case-sensitive substring matching. For a verbatim response use `"exactText":"21"` instead. It ignores outer whitespace only. Inspect negation, arguments, scope and correctness separately.

## Check answer length and context separately

For “under 80 words” add `"maxWords":79` to the request. For “at most 80” use 80. Inspect `lengthCheck`, which counts whitespace-separated words in the final answer including headings and bullets. A null verdict is unscored.

For controlled read-only trials set `"contextFiles":[]` for inline evidence or `"contextFiles":["current/results.md"]` for a named source. Omit for open research. Each file requires one successful top-level `Read` matched by call ID and path relative to the host’s initial working directory. Use forward slashes. `contextCheck` flags failed reads, repeats, searches and other top-level tools except `Skill`. A null verdict is inconclusive. Score content separately to catch short non-answers and misused evidence.

For an explicit ceiling, check the actual final text with `node <skill-folder>/scripts/reply-guard.mjs --max-words 40 < answer.txt`. Exit 1 means rewrite and recheck before delivery. Never truncate a sentence or repeat the task. The [guard](../scripts/reply-guard.mjs) and tally use the same counter.

Before the first skill loads, supply the output of `node <skill-folder>/scripts/reply-guard.mjs --instructions` as per-request host guidance. This works without a word cap. Append `--max-words 40` only when the request sets that ceiling. No settings change.

For one Claude Code request in a POSIX shell, set `guard` to the trusted absolute path of this skill’s reply-guard.mjs and run `claude -p --settings "$(node "$guard" --claude-settings --max-words 40)" -- "$request"`. Replace 40 with the inclusive limit. This supplies UserPromptSubmit and Stop handlers without saving settings. The first suggests routing and a shorter draft. With a host that supports a Skill tool, verify the invocation in the trace. A direct file read on another host requires a separate observation method. The second requests one revision if needed. Scope the cap to that request, verify the final text independently and report guarded trials separately.

Inspect misses before revising triggers with `octocode-skills`. Retest on the sealed set and check unrelated requests for false triggers.
