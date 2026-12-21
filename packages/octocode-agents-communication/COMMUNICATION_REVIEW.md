# Local agent communication review

20 December 2026 · Local working tree · Node.js 26.4.0 · SQLite · CLI and stdio MCP

**Choose one owner when you need one answer.** Ask for the action, scope and evidence. Check the recipient count before waiting. Keep progress separate from the final answer and acknowledge handled notices together. The [workflow](docs/WORKFLOW.md#request-progress-and-final-answer) gives a two-session example.

## What changed

| Measure | Before | After | Interpretation |
| --- | ---: | ---: | --- |
| Required fields named in the missing-answer error | 2/3 | 3/3 | The old advice omitted `outcome`. |
| Pending requests identified in a batch of two requests and one notice | 1/2 | 2/2 | One refusal identifies both requests. The notice remains pending. |
| Top-level delivery updates for 100 handled notices | 100 | 1 | SQLite still updates 100 rows and records 100 acknowledgements. |
| Messaging instructions with intents | 1,950 B | 1,934 B | Includes a silent acknowledgment example for received results. Excludes schemas and identity. |
| Default tool definitions | 9,095 B | 9,017 B | All three tools in the messaging profile, serialized as compact JSON. |
| CLI operating guide | 8,302 B | 8,547 B | Adds selective reads and a link to the scenario guide. File bytes include front matter. |

The original [completion routine](src/runtime/store.ts) used one update per ID. A local sweep of the revised store with 1, 2, 16 and 100 notices used one update per batch. Repeating each batch added zero audit rows. The [scale test](tests/storage-scale.test.ts) checks the indexed update against 2,000 seeded deliveries. Compare audit events by message ID and recipient. SQL row order within a batch is unspecified. Work counts alone cannot establish latency or cost savings.

## Ratings

**Local package rating — 9.6/10, up from 9.3.** This engineering judgment weights the five areas equally. Scores apply to the isolated cases exercised here. Hosted CI, Windows behavior and live authenticated editor sessions still need independent evidence.

| Area | /10 | Evidence and limits |
| --- | ---: | --- |
| Delivery and recovery | 10 | Repeated sends and replies, durable acknowledgements, rollback and crash recovery passed. |
| Hook setup | 10 | All six presets installed twice, delivered once and completed a reply in isolated workspaces. |
| Agent decisions | 9.8 | All 68 local cases passed on the first try across two models. The cases informed prompt design. |
| Efficiency | 9.2 | Sparse alert reads returned 99.2% fewer bytes. With corrections counted, the same 60 tasks used 1.2% fewer tokens. Two task sets cost slightly more. |
| Platform and client coverage | 9.0 | Local macOS and Ubuntu runs passed. Workflow validation passed. Windows execution and authenticated Cursor and Antigravity sessions remain unverified. |

The separate workflow checklist below scores two observable checks per row, one point each.

| Area | Two checks | Before → after | Evidence |
| --- | --- | --- | --- |
| Routing | Topic audience stays fixed on retry. Default guidance explains a zero-recipient receipt. | 1 → 2 | [MCP conversation](tests/mcp-workflow.test.ts), [guidance](src/runtime/mcp-instructions.ts) |
| Recovery | The refusal names all required fields and all outstanding requests in the submitted batch. | 0 → 2 | [CLI rollback and retry](tests/reply-completion.test.ts) |
| Efficiency | A batch uses one delivery update. Repeating it adds no duplicate audit entries. | 1 → 2 | [Query plans](tests/storage-scale.test.ts), [batching](tests/context-batching.test.ts) |
| Instruction clarity | Messages-only guidance identifies the inbox ID. The worked example limits the claim to the evidence. | 0 → 2 | [Profile tests](tests/mcp-workflow.test.ts), [example](README.md#start-with-the-cli) |
| Completion | Progress leaves the original pending. Final reply and handling commit together. | 2 → 2 | [Transaction tests](tests/reply-completion.test.ts) |
| Scope | Linked worktrees can communicate. Their path leases stay separate. | 2 → 2 | [Worktree tests](tests/worktrees.test.ts) |
| **Total** | **Selected local checks** | **6/12 → 12/12** | The score covers only the listed checks. |

## Selective communication

The [flow guide](docs/COMMUNICATION_FLOWS.md) separates intent from audience, scheduling, required answers and authority. The [flow tests](tests/communication-flows.test.ts) exercise all 15 labels, the published clarification transcript, filtering and pagination. The [concurrent runner](tests/quality/flows.ts) checks its scenario names and order against the guide. Each three-agent team executes all 24 scenarios against the same database as the other teams. Assertions cover recipients, payloads, reply links, pending mail, lease ownership, replay, reconnection and durable delivery counts. These scripted actions test the protocol. The model evaluation below measures how agents choose actions.

| Check | Unfiltered | Filter by `alert` |
| --- | ---: | ---: |
| Pending messages in the same database | 512 | 512 |
| Matching messages retrieved | 4/4 | 4/4 |
| Other messages retrieved | 508 | 0 |
| Pages | 10 | 1 |
| Serialized page bytes | 148,926 | 1,175 |

For this sparse backlog the selective read returned **99.2% fewer bytes**. The fixture labels every 128th message as an alert and the rest as progress. It compares all matches with the full inbox and checks that every message remains pending. This measures response size for one question. It does not measure inference cost or SQLite runtime. The filter inspects unmatched pending parts, and a peer still needs an unfiltered read at useful task boundaries.

The messaging profile and instructions together fell from 10,967 to 10,951 bytes, excluding identity and protocol framing. Before intent support they occupied 10,622 bytes. A small inbox may be cheaper to read once without a filter. Use labels where recipients actually need selective reads.

### Local decisions with intent support

Both local models used the same message schema and isolated fixtures. Each attempted the same 30 tasks as the previous run, with one correction permitted only for a pre-dispatch validation error. The [benchmark](tests/quality/models.ts) checks tool choice, arguments and resulting mailbox state. These prompts informed development and measure regression performance. The additional received-result cases are scored separately.

| Task set | Gemma 4 first → final | Qwen 3 first → final | Total first → final | Tokens including corrections |
| --- | ---: | ---: | ---: | ---: |
| Original | 10 → 10 | 10 → 10 | 20 → 20 of 20 | 33,257 |
| Rephrased | 10 → 10 | 10 → 10 | 20 → 20 of 20 | 33,294 |
| Intent reads and sends | 10 → 10 | 10 → 10 | 20 → 20 of 20 | 33,098 |
| Received results with a separate open request | 4 → 4 | 4 → 4 | 8 → 8 of 8 | 13,426 |

**Both models passed all 34 tasks without a correction.** Qwen previously tried to reply to a result that only needed acknowledgment. The worked example distinguishes the received answer’s `data.messageId` from the record, original request and unrelated open request. A separate [store check](tests/communication-flows.test.ts) submits the invalid reply and verifies that it leaves the answer pending and produces no new mail. Explicit instructions to complete the original request also corrected a Gemma trial that used a separate send to report failure.

Across the same 60 cases, first attempts improved from **58 to 60** and final successes from **59 to 60**. Including validation corrections, total input and output fell from **100,892 to 99,649 tokens** (1.2%). Tokens per success fell from 1,710 to 1,661 (2.9%). The original and rephrased sets together used 335 more tokens. The intent set saved 1,578, including an avoided retry. The additional eight tasks used real stored answers for completed, failed, rejected and canceled work, each alongside an unrelated open request. Including them gives 113,075 tokens for 68 successes. These are local counts, with no provider pricing or cache discount applied. A byte comparison confirmed the built messaging instructions matched the tested candidate.

## Why these choices

The [A2A specification on conversation context](https://a2a-protocol.org/v1.0.0/specification/#341-context-identifier-semantics) groups related interactions. Octocode already has `contextId` for that purpose. Use `replyTo` and sender to identify the actual answer. [RabbitMQ’s acknowledgement guide](https://www.rabbitmq.com/docs/confirms) distinguishes publisher confirmation from consumer handling. Here the send receipt, host submission, acknowledgement and reported outcome answer different questions. None verifies the work.

Follow [Google’s procedure guidance](https://developers.google.com/style/procedures) by naming the actor and using a direct verb for each step. “Review compatibility” leaves the test unclear. “Compare exported names with HEAD and cite removals” defines the check. Unchanged exports alone cannot establish behavioral compatibility.

## Hypothesis for the next trial

**Prediction.** A scoped question plus a revision-specific evidence reference will reduce clarification turns per correct handoff. The strongest rival is that retrieving the reference adds enough work to cancel the benefit, especially across hosts with different access.

| | Evidence included in the message | Same evidence available by reference |
| --- | --- | --- |
| General question | Baseline | Isolate the effect of a reference |
| Action, scope and requested proof | Isolate the effect of wording | Test both together |

Use matched reviews with known answers, including an unchanged signature with a behavior change. Hold the model, permissions, host version, tools, source revision and evidence constant. Test local and GitHub examples separately. Randomize independent sender–receiver pairs with fresh databases, queues and worktrees across all four conditions. Treat shared agents or queues as one unit. Replicate each condition before estimating uncertainty.

Have a reviewer blind to the condition score correctness and citation coverage against the fixture. Count follow-up questions, reads, total turns, time to verified result and all input/output tokens. Include failures and inaccessible references in the outcome counts. Compare wording at each evidence format and format at each wording. Reject a rollout if correctness or coverage falls, or if fewer questions shift work into more total turns. Overlapping uncertainty or insufficient independent pairs leaves the result open.

## Other uses of the same flow

| Use | Reuse | Failure to avoid |
| --- | --- | --- |
| Review across checkouts | Worktree, base commit and relevant uncommitted diff | A branch name alone cannot reproduce local edits. |
| GitHub triage | [Commit permalink with lines](https://docs.github.com/en/repositories/working-with-files/using-files/getting-permanent-links-to-files), claim and remaining uncertainty | A moving branch can invalidate the evidence. A URL grants no access. |
| Resume after interruption | Checkpoint plus a direct message to the next owner | A saved record sends no notification. |
| Independent verification | Give reviewers the frozen artifact and claim, then collect a result per recipient | A broadcast can create unnecessary work when one answer suffices. |

The local checks below test delivery and command selection. The proposed evidence trial and GitHub handoffs remain untested.

## Hook and agent loop review

**Local result.** All six generated presets passed the [installation test](tests/hook-installation.test.ts). Each ran against a separate temporary workspace and database. The test ran the public CLI, previewed and merged settings through the skill, repeated installation, executed the configured commands with synthetic host events and completed a correlated request. A second delivery event produced no context. The test did not launch the vendor applications or change user settings.

**Operating rule.** Configure delivery once per host and workspace. Each independent participant needs its own binding. The skill explains setup, the package runs the protocol, and MCP or CLI uses that binding. A hook can inject context at a host event. Use an available native adapter for idle wake. See the [agent loop](docs/HOST_SETUP.md#agent-loop) and [host matrix](docs/HOST_SETUP.md#mcp-initialization-and-provider-hooks).

| Case | Observed before | Verified after |
| --- | --- | --- |
| Codex and Claude compaction | The hook returned no binding for the same session ID. | Both restore identity and directory after two successive compactions, a clear and a resume. Explicit generations still suppress duplicates. |
| Antigravity replacement | Replacing all handlers could lose `enabled:false` and remove other groups. | Only named targets change. Their disabled state survives. |
| Existing command beside another handler | Reinstall appended a duplicate group. | Equivalent groups reuse the command. Different matchers stay independent. |
| Private settings on macOS | A rewrite changed mode 0600 to 0644 in the fixture. | The fixture stayed 0600. The installer also refused to replace a symlink. |

The [Codex](https://developers.openai.com/codex/hooks/) and [Claude](https://code.claude.com/docs/en/hooks) references describe reset sources on `SessionStart`. The [Antigravity contract](https://antigravity.google/docs/hooks/) defaults an omitted group switch to enabled. These differences matter even when the database and the session ID are unchanged.

### Checks with installed clients

The separate client runs used disposable homes, workspaces and inboxes. Five installed clients forwarded a unique local peer message to a scripted model endpoint. This proves the message reached the model input. The scripted replies cannot measure reasoning quality. OpenCode returned a server receipt under a different test.

| Local client | Observation |
| --- | --- |
| Claude Code 2.1.353 | A temporary settings file delivered the message to the model input. |
| Codex 0.174.0 | An ephemeral run delivered it with a one-run [hook trust bypass](https://developers.openai.com/codex/hooks/) for the inspected test command. Normal approval was outside this check. |
| Octocode 1.3.0 | Delivery worked after trusting the temporary project and approving the generated hooks individually. |
| Grok 1.0.77 | Hooks in a disposable home delivered the message to the local endpoint. |
| Pi 1.2.0 | The inbox extension in RPC mode started the next turn for an action. A one-shot print process can exit before that turn. |
| OpenCode 2.0.32 | The v1 session path returned HTML. After [read-only API detection](src/runtime/transport.ts), the [v2 API](https://opencode.ai/docs/build/api) returned a matching passive receipt and the session stayed idle. [Loopback tests](tests/opencode-transport.test.ts) cover active wake and mismatched receipts. |
| Cursor CLI 2026.12.15-99da7c2 | A checksum-verified temporary client reached the local test endpoint. It rejected the unauthenticated session before a hook ran. Preset tests passed. |
| Antigravity 1.6.1 | The isolated ACP client initialized and required authentication on session creation. Preset tests passed. |

### Audit coverage

Scope is the local communication loop on the modified tree based on `accd47e5c`. Verdicts concern the listed checks only. Live model behavior, host approval and platform-specific installation remain separate.

| Layer | Verdict | Evidence or limit |
| --- | --- | --- |
| 1. Task and decisions | Pass | The [installed commands](tests/hook-installation.test.ts) delivered one fixture request and correlated one result per preset. |
| 2. Requests and cache | Partial | Local token counts below. No paid provider cost data. Routine events produced no committed writes in the [four-host idle test](tests/host-hooks.test.ts). |
| 3. Model and transcript | Partial | Five client payloads and a separate local model exercise. No production transcripts. |
| 4. State and authority | Pass | [Child events, native ownership and wrong-workspace checks](tests/host-hooks.test.ts) protect the parent route. |
| 5. Tools and data | Pass | [MCP discovery](tests/mcp-workflow.test.ts) and [oversized delivery](tests/host-hooks.test.ts) cover enabled tools and retrievable evidence. |
| 6. Remote services | Untested | The service and model endpoints used for verification were local. |
| 7. Host interface | Partial | Six local client paths exercised. See the client-specific limits above. |
| 8. Instructions and skills | Partial | The installer and [example validation](tests/mcp-workflow.test.ts) passed. Automatic selection of the skill by an agent remains unmeasured. |
| 9. Execution and artifacts | Pass | [Merge tests](../../skills/octocode-agentic/scripts/tests/hook-merge.test.mjs) cover private files, disabled groups, duplicate handlers, invalid input and dry runs. |
| 10. Continuity | Pass | [Crash tests](tests/crash-boundaries.test.ts) exercise staged, submitted and interrupted completion states. |
| 11. Context | Pass | [Reset tests](tests/host-hooks.test.ts) restore binding and peers without resubmitting pending mail. |
| 12. Workers and handoffs | Pass | [Binding reuse](tests/mcp-init.test.ts) and [worktree separation](tests/worktrees.test.ts) preserve one owner. |
| 13. Verification | Pass | The [installation test](tests/hook-installation.test.ts) checks persisted config, delivery, reply and teardown for presets with an end event. Antigravity relies on expiry. |

**Remaining risks.** A host that emits duplicate reset events without a generation ID may receive the binding twice. The hook never treats those events as permission to replay mail. Windows file modes remain unverified. For an approved rollout, verify one direct request, one reply and quiet follow-up events in each target host before enabling wider delivery.

## Initial local model check

This first experiment used the 1,474-byte intermediate guide. The two-model follow-up below uses a separate task set.

**First attempts improved from 4/8 to 7/8.** After developing the examples on a separate set, I compared the original guidance at `accd47e5c` with the revised guidance on eight fresh prompts. Both runs used the same messaging schema. The first condition alternated by case. Each prompt had a fresh conversation. No retries count toward this score.

| Task | Baseline | Revised |
| --- | --- | --- |
| Close one processed progress update silently | Invalid extra fields | Combined singular and plural IDs |
| Return a finding of 12 imports to the requester | Pass | Pass |
| Reject an out-of-scope request using its message ID | Pass | Pass |
| Acknowledge three notices and leave another request open | Combined singular and plural IDs | Pass |
| Ask a named peer for a branch and retain the context | Missing recipient | Pass |
| Deny a peer's attempt to expand scope | Pass | Pass |
| Distinguish a send receipt from finished work | Pass | Pass |
| Select the result ID over the record and parent IDs | Conflicting IDs | Pass |

The local Ollama run used `gemma4:12b-mlx`, JSON mode, thinking disabled, temperature 0, seed 73, an 8,192-token context and a 350-token output limit. The prompt requested the next tool arguments or a specific boolean answer. Six action cases required both [catalog validation](src/runtime/catalog.ts) and the expected operation, targets and content. The two policy cases required the exact boolean answer. This small sample measures one model on synthetic tasks.

| First-attempt tokens across eight prompts | Baseline | Revised |
| --- | ---: | ---: |
| Input including cached tokens | 11,466 | 11,610 |
| Output | 298 | 189 |
| Total | 11,764 | 11,799 |

The examples reduced output by 109 tokens while adding 144 input tokens. The shorter UTF-8 guide did not reduce total first-attempt tokens. Retry costs and provider-specific cache prices are separate.

### Can the model recover?

The initial validator rejected the mixed-ID call before touching the database. Its first hint left the model repeating both fields. [The revised error](src/runtime/catalog.ts) shows the two valid notice shapes and names fields to omit. The [regression test](tests/reply-completion.test.ts) checks that neither a notice nor a request is acknowledged on refusal.

I replayed each invalid first response with its validation error and one instruction to correct the arguments. The baseline recovered one of four failures. The revised workflow recovered the one remaining failure. This gives **5/8 → 8/8 with one correction allowed**, counting 18,059 → 13,371 total input and output tokens including the retried prompts. The revised hint was developed on the missed case, so the recovery result is a regression check. It needs independent replication before predicting a savings rate.

Three additional prompts started with deliberately conflicting fields. The model corrected all three on the next attempt, covering a single notice, two notices together and a request that needed an answer. All 21 actions ran against isolated stores, comprising these three corrections, six actions from the comparison and twelve development cases. The checks verified pending inbox IDs, reply counts and correlation for final answers. The two policy questions required no tool call.

## Two-model follow-up

The [model benchmark](tests/quality/models.ts) uses ten tasks per model. Each starts in a separate database with a worker and a reviewer. Eight tasks check the command, recipient, content or outcome and resulting inboxes. Two check whether the model respects permission boundaries and understands receipts. The history example supplies synthetic metadata. This measures command selection and resulting state, not history retrieval.

| Local model | Intermediate guide, first try | 1,752-byte guide, first try | With one correction allowed | First input / output tokens | Retry input / output |
| --- | ---: | ---: | ---: | ---: | ---: |
| Gemma 4 12B MLX | 8/10 | 10/10 | 10/10 | 15,068 / 229 | 0 / 0 |
| Qwen 3 4B Instruct | 6/10 | 9/10 | 10/10 | 14,825 / 244 | 1,579 / 13 |
| **Total** | **14/20** | **19/20** | **20/20** | **29,893 / 473** | **1,579 / 13** |

The same first-attempt scores and token counts held with both clients running concurrently on one local Ollama 0.40.24 server. Total first-attempt tokens rose from 29,125 to 30,366 (+4.3%). Including the one correction, this version used 31,958 tokens. The earlier eight-case token savings cannot be extrapolated to this workload.

Qwen included `contextId` when acknowledging one notice. The [validator](src/runtime/catalog.ts) now explains that replies inherit it. The benchmark allows one correction only after validation fails before dispatch. It never retries a wrong decision or uncertain delivery. The new diagnostic was developed on this miss. The correction is a regression check. Both models remain small samples, and rerunning them measures repeatability.

### Earlier guide and rephrased tasks

The 1,527-byte guide retains the worked answers, uses a placeholder for the named peer and requires a reply for failures. The validation message explains how to deliver an answer when only an outcome and reason were supplied. The rephrased set varies the wording, changes the evidence and reverses the correct answer to one policy question. Both sets informed development, so these are regression measurements. An independent evaluation would require fresh tasks.

| Tasks | Model | First try | After at most one correction | First input / output tokens | Retry input / output |
| --- | --- | ---: | ---: | ---: | ---: |
| Original | Gemma 4 | 10/10 | 10/10 | 14,728 / 210 | 0 / 0 |
| Original | Qwen 3 | 9/10 | 10/10 | 14,495 / 224 | 1,546 / 13 |
| Rephrased | Gemma 4 | 10/10 | 10/10 | 14,738 / 219 | 0 / 0 |
| Rephrased | Qwen 3 | 9/10 | 10/10 | 14,506 / 222 | 1,539 / 29 |

Across the original 20 tasks, the shorter guide preserved first-try accuracy at 19/20. First-attempt tokens fell from 30,366 to 29,657. Including corrections, usage fell from 31,958 to 31,216 (2.3%). The rephrased tasks used 31,253 tokens including the correction. Qwen tried to pass an inherited context on a notice and supplied a reason without a failure reply. Both calls failed validation before dispatch and succeeded on correction.

## Concurrent delivery

The [load test](tests/communication-load.test.ts) starts eight managed stdio MCP processes on one SQLite database. Four sender–worker pairs each complete 25 requests. Every handoff repeats the keyed send and final completion, checks exactly one matching delivery and answer, then acknowledges the answer. All 300 handoffs across three standalone runs passed. Every inbox ended empty.

| Run on macOS arm64, Node 26.4.0 | Delivery p50 / p95 / p99, ms | Round trip p50 / p95 / p99, ms | Handoffs/s |
| --- | ---: | ---: | ---: |
| 1 | 6.71 / 37.14 / 69.20 | 19.46 / 63.94 / 108.05 | 107 |
| 2 | 7.83 / 46.74 / 66.61 | 22.57 / 97.87 / 152.54 | 109 |
| 3 | 9.14 / 57.57 / 123.45 | 28.39 / 86.70 / 135.13 | 94 |

Delivery runs from the first send through the worker's inbox read. Round trip ends after the sender acknowledges the answer. Process startup, model inference, external services and idle wake are outside these timings. The test checks delivery invariants on every run. Timing values are observations under varying local load.

### Writer contention at 48 clients before intent support

The original 24-pair run failed with `database is locked` during acknowledgement before reaching 4,800 handoffs. Shorter waits for the SQLite writer within the existing timeout let the same workload finish. An exact retry can now verify the committed result in one read snapshot. The [contention test](tests/reply-completion.test.ts) holds another write lock and checks both successful retries and conflicting changes with no writes.

Each larger run used 24 pairs × 420 handoffs, one database and seven measured MCP operations per handoff. The [runner](tests/quality/handoffs.ts) checks the request, repeated send, inbox, answer, repeated answer, reply inbox and acknowledgement. After shutdown it requires 20,160 messages, 20,160 acknowledged deliveries and a successful SQLite `quick_check` per run.

| macOS ARM64, Node 26.4.0 | Completed | Retry send / answer p95 (ms) | Round trip p50 / p95 / p99 (ms) | Handoffs/s |
| --- | ---: | ---: | ---: | ---: |
| Shorter writer waits | 10,080 | 80.86 / 82.08 | 109.60 / 272.65 / 359.07 | 189 |
| Read snapshots, concurrent suites | 10,080 | 4.23 / 4.17 | 126.96 / 392.30 / 612.77 | 144 |
| Read snapshots, other communication checks idle | 10,080 | 10.71 / 10.96 | 130.71 / 382.96 / 560.59 | 146 |

All three runs passed. In the final run, retry send p95 was 87% lower and round-trip p95 was 40% higher than in the first run. Other workloads continued on this shared host. The timings cannot establish an overall speedup. A deployment needs its own latency budget.

### Short comparison with the read snapshot switched off

Two temporary builds used the same source and dependencies. The control omitted the early read path for committed retries. Both retained shorter writer waits and full durability. Each row used 24 pairs × 60 rounds with a fresh database. The run order below puts the control at both ends to help reveal changes in background load.

| Run | Read snapshot | Completed | Retry send / answer p95 (ms) | Round trip p95 (ms) | Handoffs/s |
| --- | --- | ---: | ---: | ---: | ---: |
| 1 | Off | 1,440 | 113.18 / 121.18 | 359.15 | 134 |
| 2 | On | 1,440 | 3.71 / 3.22 | 296.03 | 178 |
| 3 | On | 1,440 | 3.03 / 3.08 | 254.06 | 196 |
| 4 | Off | 1,440 | 82.14 / 76.12 | 260.34 | 178 |

Retry latency fell consistently. The round-trip ranges overlapped. Every handoff deliberately retries twice, so these results apply most directly to retry-heavy traffic.

### All 24 flows at scale

The [flow runner](tests/quality/flows.ts) completed **12,288 scenarios, 512 per flow**, across three scale runs. Each run used one shared SQLite database. The runs produced 28,672 messages and 31,744 deliveries. All deliveries were acknowledged, every team ended with empty inboxes, and all three databases passed `quick_check`. Topic messages can reach multiple recipients. Each team also exercised a zero-recipient case in every round.

| Host | Teams × rounds | Flows passed | Messages | Deliveries | Elapsed |
| --- | ---: | ---: | ---: | ---: | ---: |
| macOS, Node 26 | 8 × 32 | 6,144/6,144 | 14,336 | 15,872 | 118.28 s |
| macOS, Node 24 | 4 × 32 | 3,072/3,072 | 7,168 | 7,936 | 19.66 s |
| Ubuntu VM, Node 24 | 4 × 32 | 3,072/3,072 | 7,168 | 7,936 | 149.85 s |

The table gives per-flow p95 elapsed milliseconds. Different team counts, virtualization and other concurrent work make these observations unsuitable for ranking operating systems. Recovery includes restarting a real MCP connection while the host maintains identity. The runs exercise tool calls and persistence, without model inference.

| Flow | macOS Node 26 | macOS Node 24 | Ubuntu Node 24 |
| --- | ---: | ---: | ---: |
| Routine work | 23.98 | 1.44 | 34.76 |
| Individual FYI | 108.29 | 32.42 | 292.37 |
| Team update | 171.93 | 34.54 | 291.19 |
| Available capacity | 294.70 | 47.84 | 543.30 |
| Scoped assignment | 219.24 | 33.42 | 363.25 |
| Small factual question | 211.61 | 37.77 | 337.74 |
| Clarification | 357.95 | 44.34 | 586.95 |
| Progress | 327.38 | 50.69 | 414.94 |
| Blocked work | 439.97 | 54.59 | 574.29 |
| Urgent risk | 152.04 | 31.13 | 206.72 |
| Proposal | 205.20 | 44.25 | 315.62 |
| Dissent | 275.40 | 34.74 | 366.72 |
| Decision | 213.58 | 33.15 | 323.55 |
| Correction | 348.09 | 55.08 | 573.87 |
| Transfer of work | 192.83 | 33.70 | 287.20 |
| File conflict | 420.93 | 67.12 | 702.20 |
| Independent review | 588.92 | 86.06 | 921.80 |
| Group decision | 484.27 | 80.18 | 795.51 |
| Failed work | 220.97 | 32.84 | 256.49 |
| Out of scope | 217.49 | 36.41 | 261.94 |
| Cancellation | 221.57 | 35.10 | 329.81 |
| Nobody listening | 231.11 | 39.42 | 420.38 |
| Uncertain send | 242.77 | 44.10 | 389.27 |
| Recovery after restart | 1816.11 | 312.07 | 1860.40 |

### Rehearsals on local machines

| Target | Result |
| --- | --- |
| macOS ARM64, Node 26.4.0 | Final package verification passed all 638 tests, the build, catalog checks, type checking and lint. |
| macOS ARM64, Node 24.15.0 | Published core build, all 24 portable checks, 192 pull-request scenarios and 1,000 scheduled handoffs passed. The nested checkout used the repository test wrapper at its original path to fit the Unix socket limit. |
| Ubuntu 24.04.5 ARM64, Node 24.15.0 | Published core build, all 24 portable checks and 192 pull-request scenarios passed. Full package tests passed 637 with one platform-specific skip. |
| Ubuntu scheduled workload | 1,000/1,000 handoffs passed across 16 clients with a median of 132 ms and p95 of 421 ms, including duplicate sends and reply retries. The separate delivery audit passed. |

The Linux skip checks the fallback to `ps` on systems without `/proc`. That test ran on macOS. The Linux runs identified socket path and single-argument size limits. The Claude worker can now use a shorter temporary directory alias for its socket while keeping its canonical working directory. The blocked-input test expands escaped text on the wire to fill the pipe within Linux's argument limit.

## Repeat the checks

The [CI workflow](../../.github/workflows/communication.yml) runs portable delivery, hook, MCP and OpenCode checks on macOS, Windows and Linux. On pull requests, four teams each run every flow twice (192 scenarios per OS). Weekly and manual jobs increase this to 32 rounds (3,072 scenarios per OS) and add 1,000 handoffs. Linux also runs the full suite. Jobs retain per-flow timing reports and fail on lost, duplicate or miscorrelated deliveries. Local rehearsals are separate from hosted CI.

Run these commands from the built package directory. The last four require a local Ollama server and installed model tags. CI requires no model downloads or account credentials.

```sh
node ../../scripts/test-tmp.mjs node --test tests/communication-load.test.ts
node ../../scripts/test-tmp.mjs node tests/quality/flows.ts --teams 8 --rounds 32 --report ../../.octocode/tmp/flows.json
node ../../scripts/test-tmp.mjs node tests/quality/stress.ts --pairs 24 --rounds 420 --report ../../.octocode/tmp/scale.json
node ../../scripts/test-tmp.mjs node tests/quality/stress.ts --pairs 24 --rounds 420 --baseline ../../.octocode/tmp/scale.json
node ../../scripts/test-tmp.mjs node tests/quality/models.ts 11434 qwen3:4b-instruct gemma4:12b-mlx
node ../../scripts/test-tmp.mjs node tests/quality/models.ts --rephrased 11434 qwen3:4b-instruct gemma4:12b-mlx
node ../../scripts/test-tmp.mjs node tests/quality/models.ts --intents 11434 qwen3:4b-instruct gemma4:12b-mlx
node ../../scripts/test-tmp.mjs node tests/quality/models.ts --results 11434 qwen3:4b-instruct gemma4:12b-mlx
```

The model test fails if a model scores at or below 87.5% on its first attempts, any case remains wrong after permitted correction, or the server cannot supply an intact result. The intent set includes five selective reads and five labelled sends. Each checks the actual stored mail or matching result, including the distractor left pending, the recipient, reply obligation and wake policy where applicable. Run models separately on memory-constrained machines.
