# Optional local harness

Use the [benchmark skill](SKILL.md) with any host. The commands below are examples for the [bundled launcher](scripts/agent.mjs). It keeps a separate conversation and private output directory for each agent.

## Prepare a private round

Run from the repository root on macOS with Node, authenticated gh and the selected agent host. Build the host target first if needed. Use a new directory per independent run.

```bash
export OCTOCODE_LANE=github-bench
bench=packages/octocode-benchmark
agent="$bench/scripts/agent.mjs"
mkdir -p .octocode/tmp/github-bench
round=$(mktemp -d "$PWD/.octocode/tmp/github-bench/round.XXXXXXXX")
node skills-dev/octocode-dev/scripts/dev.mjs pin --dir "$round/bin" > "$round/build.json"
```

For a version comparison install the exact published package alongside the local pin. Keep the lockfile and integrity in the private round. Compare v19 with v20 using the same host and questions.

```bash
npm install --prefix "$round/v19" --cache "$round/npm" --ignore-scripts --no-audit --no-fund --save-exact octocode-mcp@19.1.0
```

## Run two persistent agents

Use one new round per comparison. Freeze the same question list for both agents. The commands below read the original GitHub bank and matching keys directly from a local main revision without changing the checkout. The keys stay outside both agents' prompts.

```bash
revision=$(git rev-parse main)
printf '%s\n' "$revision" > "$round/revision"
mkdir "$round/questions" "$round/keys"
bank="$bench/questions/github"
for n in {1..30}; do
  git show "$revision:$bank/Q$n.md" > "$round/questions/Q$n.md" || exit 1
  git show "$revision:$bank/answers/Q$n.md" > "$round/keys/Q$n.md" || exit 1
done
questions=("$round"/questions/Q{1..30}.md)
model=gpt-6.3-astra
node "$agent" "$round" "$model" gh --session "${questions[@]}" &
gh_pid=$!
node "$agent" "$round" "$model" v20 --session "${questions[@]}" &
mcp_pid=$!
wait "$gh_pid" && echo 'gh completed'
wait "$mcp_pid" && echo 'MCP completed'
```

For the local questions use `questions=("$bench"/questions/G{01..20}.md)` in a separate round. Pass only question files in the desired order. Use `v19` in place of gh for a version comparison after installing it above.

For package discovery, start a separate round with `questions=("$bench"/questions/G{01,10,16}.md)`. Use the same two launches and the corresponding sections of [the source checks](answers.md). This sample covers a library fix, a CLI with a missing package directory and a platform launcher. Record how each researcher connects the registry version to the repository, commit and path. Check the entry point and behavior against that revision. Report which tools the agent actually used. Keep these three answers out of the original 30 and never require a particular tool call for credit.

The launcher starts a headless Codex app server per side. It starts one thread, sends the next file after each completed turn, and leaves the MCP connection alive. It supplies the [session instructions](instructions/session.md) once. Both sides use the same model and effort. Each side gets an empty workspace, its own home and tool cache, and its assigned research access. Each local MCP lane runs a byte-verified private copy of the pin so its executable identity also stays separate. Do not prefill either conversation with answers or a tool catalog.

Look under `$round/$model/{gh,v20}/session/` for replies, per-question JSON, private events and the final metrics. Each question records its own input, cached input, input minus cache, output, actions, elapsed time and compactions. The first turn follows startup. Include startup once in the overall time. Reconcile request counters with differences in cumulative totals. Keep incomplete runs separate. Reuse within a thread can include prior evidence about the same repository.

The session observer records `retry` after a failed action when the same request or an emitted retry runs. A cursor can legitimately repeat after an error. `duplicate` marks a previously successful request with the same result, ignoring transport expiry. Different revisions, selectors or pages count separately. For v20, `followed` counts the first call matching an issued top-level cursor and tool. Optional branches are separate. A match records an attempt, so check its result. Both retry and duplicate flags describe the action. Check the trace before calling it avoidable. A shell pipeline can also print an error while returning success, so check `cliErrorText` alongside the exit status.

For v20, each turn's `overlap` reports new and repeated source coordinates within the conversation. Sum the turn increments once. Unresolved reads have no reliable coordinates and stay outside the overlap estimate. These counts cannot measure GitHub requests or provider token cache hits.

To judge a main pair, randomly assign its two answer paths to X and Y. Give a fresh judge those paths, the question and its matching key. For example, if gh drew X for Q1, run the following. Reverse the paths for the other judge.

```bash
x="$round/$model/gh/session/Q1.md"
y="$round/$model/v20/session/Q1.md"
mkdir -p "$round/reviews/$model"
node "$agent" "$round/reviews/$model" gpt-6.2-sol judge Q1 "$x" "$y" \
  "$round/questions/Q1.md" "$round/keys/Q1.md"
```

## Optional fresh conversation per answer

The Codex launcher runs a **headless agent** with `codex exec --json` for each answer. It passes the instructions via `model_instructions_file` and the question on standard input. The model chooses the research steps. The launcher records the public actions and final reply.

[Common instructions](instructions/system.md) and the [question template](instructions/question.md) tell the agent where the question came from, include its full text and say where to reply. Only the [gh access rules](instructions/cli.md) or [MCP access rules](instructions/mcp.md) differ. Each invocation creates one conversation and saves the final reply to `$round/MODEL/ROLE/ID/answer.md`. No researcher needs repository access.

This example runs one pair. Choose the next question from the [bank](README.md#questions).

```bash
model=gpt-6.3-astra
id=G01
node "$agent" "$round" "$model" gh "$id"
node "$agent" "$round" "$model" v20 "$id"
```

- Use `gpt-6.2-sol` for Sol or `gemini-4-carbon-low` for AGY Carbon. For a Codex-only comparison use Astra and Sol. Run both sides on each selected model. Use `v19` in place of `gh` for a version pair in its own round.
- gh gets the shell, gh, npm metadata and local filtering. MCP uses the bare stdio server and host discovery. No Octocode CLI commands or injected catalog. Codex disables the MCP agent's shell and limits v19 to its five remote tools. Check for actual public tool use and unexpected commands on every host.
- Codex gets a fresh home and no user configuration. AGY keeps the signed-in host account. It uses a new process and empty workspace outside the checkout with [workspace MCP configuration](https://antigravity.google/docs/mcp/). The harness uses [session permissions](https://antigravity.google/docs/permissions/) to deny reads of installed skills and the benchmark folder. Inspect global servers, built-ins, schema reads, sandbox denials and any other sources. AGY permissions alone do not prove isolation. Flag crossovers. Use Codex for the v19 comparison if AGY exposes local tools.
- In this fresh-conversation experiment only the tool cache persists across questions. Never share answer history between arms. Provider prompt caches are independent of tool caches. The host may warm either arm. Start a separate round for a replication, disclose priming and retain its cost. Only call an opening cold or warm when counters support it.
- Watch `events.jsonl`, `stderr` and `metrics.json`. Keep failed attempts. Diagnose a blocked turn before continuing with the next ID. Label any rerun separately. Do not fill gaps with a different model.

### Interpret Codex usage

Reconcile `requests.json` with the turn totals in `metrics.json`. Include the opening request. Report total input, cached input, their difference and generation separately. Keep time to first public action separate from action time. Startup, planning and catalog inspection can all precede that action.

For MCP, `discoveryChars` records the character counts of visible responses to Codex calls that reference `ALL_TOOLS`. A response may include other work. An empty list means no such lookup was observed, and a missing response is `null`. Use the provider counters for tokens. The harness discards the private rollout.

### Verify gh access before timing AGY

Use a disposable pilot outside the measured rounds. Verify a REST read, a GraphQL repository lookup, search, an Actions log and npm metadata **inside the agent host**. Check the first exit code and the content returned. A successful retry can conceal an initial connection failure. Check for denied commands, network errors and cache write failures in the private trace. Stop a broken condition, fix access and restart that condition with a clean cache. Keep the failed attempts and disclose the change in start time.

The AGY gh session uses [default mode and request-review](https://antigravity.google/docs/cli/settings/). Only matched commands get preapproval. [Command rules](https://antigravity.google/docs/permissions/) match literal token prefixes such as `command(gh api)`. Appending a space and star changes what matches. AGY auto mode can try a network-restricted sandbox even when the command has approval. The host runs approved gh commands with its normal network access. Unsupported compound commands may still need interactive permission. Check for a final answer, even on exit code zero. File permissions cover the private cache. The MCP session denies shell commands. Use a read-only GitHub credential for the benchmark. Command prefix matching alone cannot constrain every HTTP method.

## Judge independently

After research, randomize X and Y privately for each pair. Save the order away from judge context. Reverse it for a second independent judge. The [judge instructions](instructions/judge.md) ask for evidence, a reason, quality and depth. Send just the question, its source notes and the two anonymous replies. Tool identity, costs and the other verdict stay hidden. For example, if gh drew X, use the following.

```bash
x="$round/$model/gh/$id/answer.md"
y="$round/$model/v20/$id/answer.md"
reviews="$round/reviews/$model"
mkdir -p "$reviews"
node "$agent" "$reviews" gpt-6.3-astra judge "$id" "$x" "$y"
node "$agent" "$reviews" gpt-6.2-sol judge "$id" "$y" "$x"
```

Read each verdict. Resolve disputed claims against primary evidence, document any correction and keep the raw grades. Unblind after review. Report missing answers and incomplete pairs. Never infer quality from the number of calls, answer length or a matching string.

When a question allows any matching commit, the example in the key is only one valid answer. Check each distinct candidate against the requested range and its own patch. If the source notes missed a valid alternative, give both judges the same expanded evidence and recheck every pair on that question. Keep this sensitivity check separate from the original grades.

## Report the comparison

- For each answer record quality /10, depth /5, sources supporting the decisive claim, errors, attempts, durations, input, cache reads, fresh input and output. Separate judge costs. Average independent grades per answer and compare within question and model. Count an answer as jointly supported only if both reviewers find every required material claim supported. Keep split decisions visible.
- For Codex reconcile `requests.json` to turn totals. Fresh input equals input minus cached input. Include opening tokens, tool definitions and follow-ups. For AGY inspect completed step usage against result usage. Where input plus output equals total and cache reads are separate, input is already fresh. Never subtract the cache twice. Leave missing measurements unknown.
- Inspect the traces for failed actions, empty searches, repeated reads, pagination, warnings and recovery. Keep intentional absence probes distinct from errors. Count parallel action time once. Report end-to-end median and tail time including setup. Leave partial attempts visible.
- Publish sample counts, paired differences and uncertainty. Separate model families and hosts. Check whether gains survive cache imbalance, disputed questions and incomplete pairs. State where each tool lost. Keep raw traces, credentials, paths and workspace data private. Review answers for sensitive content before publishing.
