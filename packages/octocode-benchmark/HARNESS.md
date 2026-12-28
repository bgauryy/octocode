# Optional local harness

Use the [benchmark skill](SKILL.md) with any host. The commands below are examples for the [bundled launcher](scripts/agent.mjs). It keeps a separate conversation and private output directory for each agent.

## Compare navigation requests

Run this from a built checkout to compare opening zero, one or two search hits on short and nested paths.

```bash
platform=$(node -p 'require("./packages/octocode-native/bin/platform.cjs").getPlatformSuffix()')
bin="packages/octocode-native/npm/$platform/octocode-mcp"
node packages/octocode-benchmark/scripts/navigation.mjs --bin "$bin"
# On Unix, verify a second pass against the same private worker.
node packages/octocode-benchmark/scripts/navigation.mjs --bin "$bin" --warm
```

The [navigation experiment](scripts/navigation.mjs) checks the returned lines against fixture source on the CLI and MCP. It measures compact JSON bytes for the search and reads, with separate and batched calls. Each target declaration fills its file, so a path-only read provides a second control. Larger files may require explicit ranges to retrieve the same evidence.

The simulated choice adds a result ID and labels to every declaration, even when the caller opens nothing. It resolves the selected labels to the same batch and reuses its measured response. Only ordinary tool calls reach the binary. The totals exclude transport framing, schemas and model costs.

The default run uses memory storage and checks CLI provider counters. `--stats` forces in-process execution, so the warm run omits it. Each transport and path layout gets a private executable, workspace and home. Both passes issue the same search and five reads. They must return identical evidence on the same worker. A final read must reflect a same-size source edit. The runner closes the MCP session and drains only its own worker.

`elapsedMs` sums tool calls and excludes MCP initialization, fixture setup, verification and the edit check. CLI calls include process launch. Treat these as individual observations. A warm worker does not prove a cache hit.

## Refresh the release benchmark

The [benchmark report](../../docs/GH_CLI_VS_OCTOCODE_V20.md) draws its two SVG figures, text charts and local tables from the packaged research sessions and the local workflow and timing records. After replacing those measurements, run `node packages/octocode-benchmark/scripts/overview.mjs --write` from the repository root. Review the surrounding text, build IDs and tables against the new data. Use `--check` to verify both SVG files and the Markdown charts without writing files. The local panels read the date and native hash from the timing manifest. Check the study date and sample sizes in [the renderer](scripts/benchmark-figures.mjs).

Run the command below on macOS with Python 3.11 or later, the repository’s Node and Yarn setup, a built workspace and authenticated GitHub CLI. It exercises the installed packages and does not call a research model. The [agent comparison](#run-two-persistent-agents) is independent.

Use the matching release checkout and published Core. The December package used Core 22.0.0. Check the descriptions in the generated presentation too, as wording can change without changing the version or fingerprint. The full suite checks their descriptions as well as fields and behavior. Use two private npm installs. Point `candidate` at a packed release directory containing the v20 launcher and the matching native tarball. Verify the release checksums first.

```bash
export OCTOCODE_LANE=release-benchmark
bench=packages/octocode-benchmark
candidate="$PWD/.octocode/release-candidates/20.4.0-906bf451b25a-darwin-arm64"
(cd "$candidate" && shasum -a 256 -c SHA256SUMS) || exit 1
platform=$(node -p 'require("./packages/octocode-native/bin/platform.cjs").getPlatformSuffix()')
mkdir -p .octocode/tmp/release-benchmark
install=$(mktemp -d "$PWD/.octocode/tmp/release-benchmark/install.XXXXXXXX")
npm install --prefix "$install/v19" --cache "$install/npm" --ignore-scripts --no-audit --no-fund --save-exact octocode-mcp@19.1.0
npm install --prefix "$install/v20" --cache "$install/npm" --ignore-scripts --no-audit --no-fund --save-exact \
  "$candidate"/octocodeai-octocode-mcp-*.tgz "$candidate"/octocodeai-octocode-native-"$platform"-*.tgz
bin="$install/v20/node_modules/@octocodeai/octocode-native-$platform/octocode-mcp"
# On a fresh checkout, populate the local replay cache before the offline suite.
node skills-dev/octocode-dev/scripts/dev.mjs e2e --tier github --bin "$bin" || exit 1
bash "$bench/scripts/refresh-release.sh" "$install/v19" "$install/v20"
```

If an offline check reports missing provider responses, repeat the cache preparation and rerun the suite. A missing recording can produce a retry warning even when the file contents match. Keep the failed ledger.

When an offline page walk reports duplicate or missing rows, compare it with a live run of the affected tool. Check the recording dates of the first page, continuation pages and independent GitHub CLI results in `.octocode/octocode-dev/tape/`. If they span different snapshots, preserve those files together in private scratch storage. Move only that listing's recordings out of the cache, then run the affected tool in default mode to record the full walk together. Repeat the complete offline suite. Keep the original checks for order, uniqueness and completeness.

The refresh command runs the offline and live suites, rates each tool, compares individual and grouped reads, and measures two GitHub reads in 12 rounds. It uses the six possible launch orders twice each, then runs a separate GitHub CLI cache control. It alternates v19 and v20 for local reads and searches on the 100,000-line fixture. Each workload starts a fresh MCP session per version and round. [The release report](../../docs/GH_CLI_VS_OCTOCODE_V20.md#packaged-release-check) and its [latest data](results/tool-efficiency/latest/) are updated only after all measurements reconcile. Failed runs keep their private diagnostics. The two npm installs, caches and test ledgers stay outside the public results.

Run this check offline to detect a stale document, changed measurement scripts, mismatched native bytes or altered measurements. This checks the saved measurements against the supplied package. To test the package against the current workspace contract, run the surface checks too. The version string alone cannot distinguish builds.

```bash
bin="$install/v20/node_modules/@octocodeai/octocode-native-$platform/octocode-mcp"
node "$bench/scripts/release-report.mjs" --check --bin "$bin"
node skills-dev/octocode-dev/scripts/dev.mjs e2e --tier local --only surface --bin "$bin"
```

The pinned license is checked against a fixed SHA-256. On macOS, the harness measures CPU including reaped children and live workers and samples memory at reply boundaries. `gh` uses its configured login. Each MCP session uses fresh storage. The grouped-read exercise uses the [documented file spans](../../docs/GH_CLI_VS_OCTOCODE_V20.md#optimization-checks). Its timings are single observations and should be kept separate from the two-read medians.

### Compare two v20 builds

Use this additional run to measure a change within v20. Set `previous` to the older tarball directory. The script rejects identical native binaries and keeps both hashes. It checks the same content as the main run and alternates the two builds over 12 rounds for each workload.

```bash
previous="$PWD/.octocode/release-candidates/20.4.0-9b50d904-swarm"
(cd "$previous" && shasum -a 256 -c SHA256SUMS) || exit 1
npm install --prefix "$install/previous" --cache "$install/npm" --ignore-scripts --no-audit --no-fund --save-exact \
  "$previous"/octocodeai-octocode-mcp-*.tgz "$previous"/octocodeai-octocode-native-"$platform"-*.tgz
python3 -B "$bench/scripts/performance.py" \
  --previous-v20 "$install/previous/node_modules/@octocodeai/octocode-mcp/dist/index.js" \
  --v20 "$install/v20/node_modules/@octocodeai/octocode-mcp/dist/index.js" \
  --out "$install/paired.csv"
```

The [paired table](../../docs/GH_CLI_VS_OCTOCODE_V20.md#paired-measurements-on-this-revision) uses the archived `paired/performance.csv` and its JSON manifest. From the repository root, `python3 -B -m unittest discover -s packages/octocode-benchmark/scripts -p test_performance.py` validates the rows, totals, medians, order and package hashes. Preserve each older run before refreshing either side.

### Count tokens in the planned reads

After the paired run, use the same two npm installs and the exact tokenizer version below. Each argument object is encoded separately as compact JSON using `o200k_base`. The script checks the planner hashes against both release records and expands each plan back to the five independent source ranges. This isolates request formatting. The paid study reports model usage separately.

```bash
npm install --prefix "$install/counters" --cache "$install/npm" --ignore-scripts --no-audit --no-fund --save-exact gpt-tokenizer@4.1.2
node "$bench/scripts/read-tokens.mjs" "$install/counters" "$install/previous" "$install/v20"
```

### Measure a local development build

For the final v20 comparison, use the host release profile on macOS arm64. This builds an optimized executable locally without publishing. Earlier debug runs used `build:dev` and include the cost of the debug profile. Confirm the installed binary matches the host build before starting any timings. Run each performance schedule separately and keep all 12 rounds together.

On macOS the kernel can report a process lifetime peak below the sampled footprint. The sampler reads that process again until it gets a consistent reading or the existing arm deadline aborts the run. It never changes a returned number or repeats a timed action to repair a sample. Keep rejected schedules separate and rerun the complete schedule. The [earlier sampler](results/tool-efficiency/latest/performance.py.txt) remains available for verifying the archived measurements.

Keep the packaged archive intact with `--local`. This runs the same schedules and checks, writes [local-build](results/tool-efficiency/local-build/) and replaces only the local section in the comparison. Save earlier measurements before another refresh. Use a fresh install directory with v19 and the platform variable from the first example. Run on macOS from the repository root.

```bash
set -eo pipefail
node skills-dev/octocode-dev/scripts/dev.mjs build
node skills-dev/octocode-dev/scripts/dev.mjs check-outputs
mkdir -p "$install/pkg"
(cd packages/octocode-mcp && node scripts/check-entrypoints.mjs && node ../../skills-dev/octocode-dev/scripts/package-build.mjs stage dist)
npm pack "./packages/octocode-native/npm/$platform" --ignore-scripts --pack-destination "$install/pkg"
npm pack ./packages/octocode-mcp --ignore-scripts --pack-destination "$install/pkg"
npm install --prefix "$install/v20" --cache "$install/npm" --ignore-scripts --no-audit --no-fund --omit=optional --save-exact "$install/pkg/"*.tgz
bin="$install/v20/node_modules/@octocodeai/octocode-native-$platform/octocode-mcp"
cmp "packages/octocode-native/npm/$platform/octocode-mcp" "$bin"
bash "$bench/scripts/refresh-release.sh" --local "$install/v19" "$install/v20"
node "$bench/scripts/release-report.mjs" --local --check --bin "$bin"
npm install --prefix "$install/counters" --cache "$install/npm" --ignore-scripts --no-audit --no-fund --save-exact gpt-tokenizer@4.1.2
python3 -B "$bench/scripts/payload_tokens.py" "$install" "$bench/results/tool-efficiency/local-build/performance.json" > "$install/payloads.csv"
```

The last step repeats the fixtures outside the timing loop and measures the arguments and returned text. Review the new CSV before replacing the archived token sample. For a paired run, use the packaged candidate from the first example as `previous` in the paired schedule above. Repeat the schedule in a separate output directory for confirmation. Keep the checksums and the local build's compiler profile with the results. The additional workflow observations are a separate replay of the [eleven scenarios](../../docs/GH_CLI_VS_OCTOCODE_V20.md#6-eleven-workflows-on-real-repositories).

Use the all-tier offline ledger path printed during the run to compare the installed CLI and MCP definitions with the generated schemas. The check validates examples and recorded inputs and outputs locally. Only aggregate counts go into the report.

```bash
node "$bench/scripts/contract-checks.mjs" --bin "$bin" --ledger "$offline" > "$install/contract-checks.json"
```

After refreshing the local measurements, compare the installed read planners against the packaged and local manifests. The default comparison above uses the two older packaged builds.

```bash
node "$bench/scripts/read-tokens.mjs" --local "$install/counters" "$install/previous" "$install/v20" > "$install/arguments.csv"
```

#### Measure directory trees and TypeScript references

After the local run, keep the same launcher installs and macOS host. The [additional harness](scripts/local_tools.py) uses the same MCP session and process counters. It changes the fixture, query and result checks. The December run had `typescript-language-server` 6.1.0 on PATH. The script checks the launcher and native hashes against the saved local build manifest.

```bash
PATH="$PWD/node_modules/.bin:$PATH" python3 -B "$bench/scripts/local_tools.py" \
  --v19 "$install/v19/node_modules/octocode-mcp/dist/index.js" \
  --v20 "$install/v20/node_modules/@octocodeai/octocode-mcp/dist/index.js" \
  --native "$bin" --manifest "$bench/results/tool-efficiency/local-build/performance.json" \
  --out "$install/local-tools.csv"
```

Review the CSV and companion JSON together before replacing the [local measurements](../../docs/GH_CLI_VS_OCTOCODE_V20.md#local-tools). Preserve the previous measurements before refreshing the report.

## Run the paid comparison

This study uses paid model accounts. It makes 90 research answers and 120 accepted blind reviews. Retries can add usage. Use the authenticated Octocode RPC host with Carbon and Neon configured. Store private rounds outside version control. Never publish answers, credentials, event logs or judge notes.

Use the optimized host installs above. Set `bin` to the installed executable matching [the current measurements](results/tool-efficiency/local-build/run.json). The GitHub bank is pinned to the original revision. For Q13 this round asks for issue and pull request metadata only. A different prompt changes the question fingerprint.

```bash
export OCTOCODE_LANE=paid-comparison
bench=packages/octocode-benchmark
mkdir -p .octocode/tmp/github-bench
round=$(mktemp -d "$PWD/.octocode/tmp/github-bench/round.XXXXXXXX")
node skills-dev/octocode-dev/scripts/dev.mjs pin --from "$bin" --dir "$round/bin" > "$round/build.json" || exit 1
ln -s "$install/v19" "$round/v19"
revision=684c17db9cf8479e36c4b26095fb8b74ac34ac1e
printf '%s\n' "$revision" > "$round/revision"
mkdir "$round/questions" "$round/keys"
for n in {1..30}; do
  if [[ $n == 13 ]]; then
    sourceFile="$bench/results/tool-efficiency/paid/Q13.md"
    sed '/^## Source checks/,$d' "$sourceFile" | sed '$d' > "$round/questions/Q13.md"
    sed '1,/^## Source checks/d' "$sourceFile" | sed '1d' > "$round/keys/Q13.md"
  else
    git show "$revision:$bench/questions/github/Q$n.md" > "$round/questions/Q$n.md" || exit 1
    git show "$revision:$bench/questions/github/answers/Q$n.md" > "$round/keys/Q$n.md" || exit 1
  fi
done
model=gemini-custom/gemini-4-carbon:low
for arm in gh v19 v20; do
  node "$bench/scripts/agent.mjs" "$round" "$model" "$arm" --session "$round"/questions/Q{1..30}.md &
done
wait
node "$bench/scripts/blind-panel.mjs" "$round" --jobs 2
node "$bench/scripts/study-markdown.mjs" --write "$round"
node "$bench/scripts/study-markdown.mjs" --check
```

The panel presents anonymous answers in opposite orders to two judges. Each baseline receives 15 first positions per judge. Use `--watch` after the research sessions start to judge completed pairs while other questions run. To retry a failed verdict, rerun the panel command in the same round. It keeps every prior attempt and skips valid scores. A failed researcher needs a fresh session. Keep the original files and disclose that attempt separately.

The writer compares the request counters with the event streams and checks the turn records, model settings, question digest, judge results and native hash before updating the [same Markdown report](../../docs/GH_CLI_VS_OCTOCODE_V20.md). The offline check reads only the exported tables and verification records. Run the local checks first so both sections identify the same executable. After writing the study, run `node "$bench/scripts/overview.mjs" --write` and verify with `--check`. Review the headline, captions and narrative against the regenerated tables.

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

## Compare completed sessions

After blind review, compare the two private session profiles offline. Use the first path as the baseline. Substitute `v19` for `gh` to compare versions.

```bash
node "$bench/scripts/compare.mjs" "$round/$model/gh/session/metrics.json" \
  "$round/$model/v20/session/metrics.json" > "$round/comparison.json"
```

Each turn shows the second session minus the first. Pair its ID with the unblinded verdicts. `firstFresh` and `laterFresh` sum to the uncached input difference. A large opening difference can reflect the previous conversation. It cannot establish a cache failure. `actions` counts shell or tool calls and `requests` counts model requests. Session wall time already includes startup.

The comparison checks model, host version when available, question order, question text digests and request totals before reporting. The session profile includes the v20 executable hash, v19 package version or GitHub CLI version. Compare `builds.after` with the candidate SHA-256 before attributing a result to a new build.

For Octocode RPC, `deliveredBytes` counts visible tool text, including trim notices. `bytes` measures the diagnostic payload, which can include restored full text. `trimmed` counts observed host truncations. Missing delivery or trimming measurements propagate as `null`, including in differences. The RPC runner requires input, output, cache read and cache write counters on every model request. When both profiles predate the digest, `questionTextVerified` is false. Check archived prompts before interpreting those comparisons. Run the same host and effort on both sides. Keep answers and review decisions separate from these measurements.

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
