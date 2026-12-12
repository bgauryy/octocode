# Autonomous research systems on Octocode

How to build and operate an autonomous multi-agent research system using Octocode as its evidence engine: a cheap request gate, one hub orchestrator, bounded specialist workers, MCP servers that each own one dimension of truth, and three feedback loops that keep claims tied to source reads.

**Summary:** A fast gate converts a raw message into a researchable brief with named deciding checks. One hub agent plans, delegates, joins results, and writes the final answer. Every worker runs under a strict delegation contract: one bounded question in, one verdict per criterion out, and every claim backed by a validated tool receipt. Octocode supplies the repository, history, dependency-graph, package, advisory, semantic-scouting, browser, and cross-agent coordination layers; domain MCP servers supply runtime, data, rollout, ticket, and documentation evidence under the same contract. Agents split along the boundary the questions follow, which also serves as the prompt-cache key. Three loops run across time: memory (leads to re-read, never cached facts), reflection (worker verdicts and deterministic answer checks in-run, critic audits post-run), and offline evaluation (human-gated). **Known limitation:** post-run reflection never alters the answer that triggered it, and automated quality signals remain largely self-graded.

---

## System overview

This architecture began as **code research** on [Octocode](../README.md): repository discovery, structural outlines, exact byte reads, syntax and language-server semantics, commit history, and package provenance. Extending that discipline to production questions required adding the other dimensions where operational truth lives: **topology** (dependency and service call graphs), **runtime observation** (logs, traces, metrics, live browser state), **stored data** (read-only SQL and table lineage), **configuration and rollouts** (flags and traffic allocation), **records and tickets**, and **documentation**.

Code anchors the system because source explains *why* software behaves as it does. Yet a code-only agent can settle roughly half of real engineering questions and guesses on the rest by inferring runtime state from static source. Each added dimension arrives as an MCP tool server with its own instructions and explicit proof limits ([§4](#4-every-tool-owns-a-dimension)), not as a new bespoke agent loop.

```mermaid
flowchart LR
  U([User]) --> G{{"Gate<br/><i>fast model, no tools</i>"}}
  G -->|brief| HUB(["Hub<br/><i>plans, joins, answers</i>"])
  HUB <--> TOOLS["MCP tool servers<br/><i>Octocode + domain servers</i>"]
  HUB <--> W["Workers<br/><i>scoped presets, bounded, parallel</i>"]
  W --> TOOLS
  HUB --> ANS([Answer])
  ANS -.-> MEM[("Memory<br/><i>leads, not facts</i>")]
  MEM -.-> HUB
  ANS -.-> REF[("Reflection<br/><i>off the response path</i>")]
  REF -.-> HUMAN([Engineering])

  classDef agent fill:#e8f0fe,stroke:#3b6fd4,stroke-width:2px
  classDef store fill:#f3f0ff,stroke:#7a5af5,stroke-width:1px,stroke-dasharray:4 3
  classDef io fill:#f6f8fa,stroke:#8b949e
  classDef gate fill:#fff4e5,stroke:#d98300,stroke-width:2px
  classDef runtime fill:#e0f7f5,stroke:#0f8a80,stroke-width:1px
  class HUB,W agent
  class G gate
  class TOOLS runtime
  class MEM,REF store
  class U,ANS,HUMAN io
```

Solid edges carry the live response. Dashed edges run off the response path to improve subsequent runs without blocking the current answer.

**Color key used across all diagrams in this guide:**

```mermaid
flowchart LR
  A(["Agent: a model decides"]) ~~~ R["Runtime: code decides"] ~~~ G{"Gate or check"} ~~~ S[("Store")] ~~~ O["Accepted / published"] ~~~ D["Dropped / refused"] ~~~ I["Input, output, people"]
  classDef agent fill:#e8f0fe,stroke:#3b6fd4,stroke-width:2px
  classDef gate fill:#fff4e5,stroke:#d98300,stroke-width:2px
  classDef store fill:#f3f0ff,stroke:#7a5af5,stroke-width:1px
  classDef runtime fill:#e0f7f5,stroke:#0f8a80,stroke-width:1px
  classDef ok fill:#e6f4ea,stroke:#1e8e3e,stroke-width:2px
  classDef drop fill:#fdecea,stroke:#d93025,stroke-width:1px,stroke-dasharray:4 3
  classDef io fill:#f6f8fa,stroke:#8b949e
  class A agent
  class R runtime
  class G gate
  class S store
  class O ok
  class D drop
  class I io
```

Watch the blue-versus-teal boundary in each diagram: blue marks where model judgment operates, and teal marks where deterministic runtime code enforces invariants.

---

## How Octocode powers each layer

Octocode follows one core principle: tools carry their own operational rules, results are citable evidence rather than background prose, searches produce leads while exact reads produce proof, and empty results apply strictly to the searched scope. Every layer of an autonomous research system maps directly to shipped Octocode packages, presets, contracts, and skills:

| Architectural layer | Octocode component | How an autonomous system uses it |
|:--|:--|:--|
| **Source, history, packages, advisories** | `octocode-mcp` ([MCP](OCTOCODE_MCP.md), [CLI](OCTOCODE_CLI.md), [Tools](OCTOCODE_TOOLS.md)) | Binds 14 engine tools across local workspaces (`structureSearch`, `localSearch`, `localFetch`, `lspSearch`), GitHub (`ghSearchRepo`, `ghSearchCode`, `ghStructure`, `ghGetFileContent`, `ghSearchHistory`, `ghGetHistoryItem`, `ghCloneRepo`), registries (`artifactSearch`), and advisories (`securityCheck`). Isolates each worker lane with `OCTOCODE_TOOLS_PRESET` or `TOOLS_TO_RUN` ([Configuration](CONFIGURATION.md#tool-presets)). |
| **Topology and dependency graph** | `@octocodeai/octocode-graph` ([Code graph](OCTOCODE_GRAPH.md)) | Serves `build_graph`, `query_graph`, `refresh_graph`, `diff_graph`, `check_graph`, and `link_graph` over `octocode-graph mcp` (plus CLI `graphBuild` and `graphQuery`) for callers, module boundaries, cycles, co-change, and change impact. |
| **Semantic scouting on unread hits** | `clasify` ([Classification](OCTOCODE_CLASIFY.md)) | Runs bounded pre-read checks (`evaluate` and `sections` with `noul`, `choice`, `score`, `predicates`, and `maxRequests`) over search hits, files, images, or URLs, returning `next.read` continuations to verify deciding lines in source. |
| **Live browser and UI observation** | `@octocodeai/octocode-browser-tools` ([Browser tools](../packages/octocode-browser-tools/README.md)) | Exposes isolated Chrome DevTools inspection (`open`, `run`, `flow`, `check`, `query`, `cdp`) for rendered DOM, network/HAR captures, console errors, source-mapped stacks, and code coverage. |
| **Cross-process coordination and leases** | `@octocodeai/octocode-agents-communication` ([Agents communication](../packages/octocode-agents-communication/README.md)) | Provides SQLite-backed presence, typed requests, completions, shared evidence documents, durable records, and path leases (`join`, `send_message`, `inbox`, `complete`, `share_document`, `record`, `lock`) when orchestrating separate coding-agent processes. |
| **Batching, paging, and error envelope** | [Tool data contract](TOOL_DATA_CONTRACT.md) | Packs up to 5 independent checks per `queries` call, hoists repeated metadata into `shared.data`, pages structurally with `responseChars` plus executable `next` and `next.*` continuations, and classifies failures with `errorClass`. |
| **Research and orchestration playbooks** | [Bundled skills](../skills/README.md) | Supplies `octocode-research` (evidence loop), `octocode-orchestrator` (coordinator and task graph), `octocode-workflows` (stage gates and coverage ledgers), and `octocode-agentic` (context budgets, cold agent interviews, evaluation). |

### Two ways to deploy this architecture

1. **Custom autonomous service harness (production bot, ticket triager, API service):** Your host runtime implements the gate, the hub loop, the five worker lifecycle verbs, the evidence store, and the memory pipeline in code. Each worker lane spawns with a scoped `octocode-mcp` environment (`OCTOCODE_TOOLS_PRESET=github` or `local`, `TOOLS_TO_RUN`, `OCTOCODE_STORAGE_MODE`), `octocode-graph mcp`, `@octocodeai/octocode-browser-tools`, and your organization's domain MCP servers.
2. **Composed coding-agent fleet (Claude Code, Codex, Cursor, Pi):** One hub session loads `octocode-orchestrator` and `octocode-research` while worker sessions attach through `@octocodeai/octocode-agents-communication` (`mcp --managed`). The hub dispatches bounded questions with `send_message`, collects structured completions through `complete` and `read_document`, records reusable findings with `record`, and isolates each worker's MCP configuration by preset.

---

## How this guide states its evidence

Every tool in this architecture must declare what its output cannot prove, so this guide applies the same rule to its own claims:

| Tag | Meaning | How to treat it |
|:--|:--|:--|
| `[measured]` | A measurement from an internal production deployment of this multi-agent architecture (~5,000 runs; raw telemetry is private to that deployment, while reproducible Octocode engine benchmarks are tracked in [`packages/octocode-benchmark/results`](../packages/octocode-benchmark/results/README.md) and [`V20.md#results`](V20.md#results)). | Trust the direction; validate the magnitude on your own traffic. |
| `[published]` | Backed by external primary or vendor research listed in [§16](#16-evidence). | Read the cited source; several studies test narrower conditions than folklore assumes. |
| `[stance]` | An architectural choice that works in production here, untested by controlled A/B or external papers. | Challenge freely; [§16](#what-nothing-settles) lists the experiment needed to settle each one. |

Untagged statements describe deterministic system mechanics implemented directly in code.

---

## Contents

Three reading paths:
- **Quick scan:** Read the **Summary** line at the top of each section.
- **Building a system:** Read Parts I–III, then [§13](#13-one-question-end-to-end) and [§15](#15-the-transferable-rules).
- **Auditing an existing system:** Start at [§14](#14-where-this-breaks), [§12](#12-the-improvement-loop), and [§16](#16-evidence).

| # | Section | Question answered |
|:--|:--|:--|
| | **Part I. Structure** | *Who does what, and under what contract* |
| 0 | [Vocabulary](#0-vocabulary) | Which eleven terms define the architecture? |
| 1 | [The shape](#1-the-shape) | Why use one hub and no peer-to-peer mesh, when to delegate, and how do the five orchestration verbs work? |
| 2 | [Why there is a gate before the hub](#2-why-there-is-a-gate-before-the-hub) | Why put a fast, tool-free model in front of the orchestrator? |
| 3 | [The delegation contract](#3-the-delegation-contract) | What inputs and verdicts bind a worker, and how do Octocode presets define each lane? |
| | **Part II. Evidence and tools** | *Where truth comes from, and how agents read it* |
| 4 | [Every tool owns a dimension](#4-every-tool-owns-a-dimension) | How do you partition servers by proof boundary and degrade cleanly when one is unavailable? |
| 5 | [Reading code is its own discipline](#5-reading-code-is-its-own-discipline) | Which six rules turn Octocode searches, graphs, reads, and history into citable proof? |
| 6 | [Workflows between tools](#6-workflows-between-tools) | How do multi-hop investigations chain across code, topology, runtime, and data without over-claiming? |
| 7 | [Batching](#7-batching) | How do query batching, turn-based budgets, and lossless paging preserve model attention? |
| 8 | [How tools and agents talk](#8-how-tools-and-agents-talk) | How do server instructions, result hints, call intent, trust frames, and typed agent messages interact? |
| | **Part III. Cost and context** | *Managing the resource that binds first* |
| 9 | [Context is the budget](#9-context-is-the-budget) | How do prompt-versus-schema budgets, cache volatility order, compaction, and lane splits govern cost and accuracy? |
| | **Part IV. The three loops** | *How the system improves across runs* |
| 10 | [The memory loop](#10-the-memory-loop) | How are anchored leads written at zero extra model calls, admitted, projected, recalled, and rated? |
| 11 | [The reflection loops](#11-the-reflection-loops) | Which verification loops run mid-research, pre-publish, and post-publish? |
| 12 | [The improvement loop](#12-the-improvement-loop) | Which eight offline instruments catch regressions without falling for self-grading bias? |
| | **Part V. Walkthrough, limits, and rules** | *End-to-end execution, failure modes, and sources* |
| 13 | [One question, end to end](#13-one-question-end-to-end) | How does one cross-dimension question traverse Gate, Memory, Graph, Code, History, Runtime, and Answer checks? |
| 14 | [Where this breaks](#14-where-this-breaks) | Which eleven structural weaknesses remain unresolved? |
| 15 | [The transferable rules](#15-the-transferable-rules) | Which thirty-two engineering rules transfer to any autonomous research stack? |
| 16 | [Evidence](#16-evidence) | Which external papers back `[published]` claims, and which experiments settle `[stance]` bets? |

---

## 0. Vocabulary

Eleven terms carry exact meanings throughout this guide:

| Term | Meaning |
|:--|:--|
| **Hub** | The single orchestrating agent that plans, delegates, joins receipts, and writes the user-facing answer. |
| **Worker** | A delegated specialist or scout bound to a scoped tool subset, one bounded objective, and a turn budget. |
| **Lane** | Declarative data defining one worker role: its routing card, bound MCP servers and tool filters, model tier, and turn cap. |
| **Tool server** | An MCP server (or CLI equivalent) exposing tools, standing instructions, and structured result envelopes for one evidence dimension. |
| **Turn** | One model inference step. A single turn can emit multiple parallel tool calls; worker budgets count turns rather than individual calls. |
| **Evidence ref** | A run-local receipt (`e1`, `e2`, …) attached to each tool result so claims and memory records link to observed outputs. |
| **Deciding check** | A concrete lookup whose outcome changes the answer, named before research begins and tracked until verified or disclosed as unrun. |
| **Success criterion** | An observable done-condition passed to a worker; completion requires one structured verdict per criterion. |
| **Brief** | The gate's structured output: restated goal, context, breadth estimate, output shape, workflow cookbook, and deciding checks. |
| **Anchor** | A typed, case-exact system identifier (`{kind, name}`) such as a repository, service, package, symbol, route, or database table. |
| **Lead** | A pointer to where truth can be verified—a search hit, documentation paragraph, or recalled memory—with zero standing as proof until its source is read. |

---

## 1. The shape

**Summary:** Use a strict hub-and-spoke topology. Workers never message peers, never speak to the user, and never spawn sub-workers. The hub coordinates through five lifecycle verbs (`spawn`, `list`, `await`, `message`, `cancel`), reacts on the first completed finding, steers active workers with deltas, and closes runs through staged checkpoints.

Three agent roles run on one shared execution engine:

| Role | Invoked by | Receives | Emits | Budget unit |
|:--|:--|:--|:--|:--|
| **Gate** | Every incoming request | Raw user message | Rejection or structured brief | 1 model call, 0 tools |
| **Hub** | Admitted brief | Brief, cached prefix, direct tools + 5 lifecycle verbs | Final answer | Run-wide call ceiling + wall clock |
| **Worker** | Hub (`spawn` / `message`) | 1 objective, 1–4 criteria, lane-scoped tools | Structured verdicts + receipts | Tool *turns* (not calls) |

Every worker shares one execution loop and one prompt skeleton. What distinguishes a GitHub code scout from a dependency-graph specialist or a SQL data specialist is data: its routing card, its MCP tool filter (`OCTOCODE_TOOLS_PRESET` or `TOOLS_TO_RUN`), and one short method block.

```mermaid
flowchart TB
  U([User]) --> G
  subgraph PATH["On the response path"]
    G{{"GATE<br/>mid-tier model · no tools · one call"}}
    H(["HUB<br/>strongest model · direct tools + lifecycle verbs<br/>the only agent that answers"])
    subgraph WK["WORKERS: shared loop and prompt skeleton, mid-tier model by default"]
      SC(["Code scouts<br/>scoped Octocode tools<br/>many in parallel, one per question"])
      SP(["Domain specialists<br/>graph, history, packages, browser, SQL, logs<br/>at most one active per lane"])
    end
  end
  subgraph RT["Runtime roles: invoked deterministically by host code"]
    CO["Compactor<br/>when context approaches ceiling"]
    ME["Mechanical scouts<br/>clasify · fast model · pre-read filter"]
    CR["Post-run critic<br/>asynchronous audit after publish"]
  end
  G -->|"brief"| H
  G -->|"reject"| OUT([Response])
  H -->|"objective + criteria"| SC
  H -->|"objective + criteria"| SP
  SC -->|"verdicts + receipts"| H
  SP -->|"verdicts + receipts"| H
  H --> ANS([Answer])
  ANS -.-> CR
  classDef agent fill:#e8f0fe,stroke:#3b6fd4,stroke-width:2px
  classDef gate fill:#fff4e5,stroke:#d98300,stroke-width:2px
  classDef store fill:#f3f0ff,stroke:#7a5af5,stroke-width:1px
  classDef runtime fill:#e0f7f5,stroke:#0f8a80,stroke-width:1px
  classDef ok fill:#e6f4ea,stroke:#1e8e3e,stroke-width:2px
  classDef drop fill:#fdecea,stroke:#d93025,stroke-width:1px,stroke-dasharray:4 3
  classDef io fill:#f6f8fa,stroke:#8b949e
  class G gate
  class H,SC,SP agent
  class CO,ME,CR runtime
  class U,OUT,ANS io
```

**When to delegate.** Delegate when the *reading* is large and the *distilled answer* is small. A scout that inspects twenty candidate files with `ghSearchCode` and `ghGetFileContent` to return four cited lines keeps noise out of the hub's context; delegating a single four-line read wastes a round trip. External studies confirm that delegation "keeps long tool traces out of the main agent's context" yet helps "only when task allocation and subtask execution are coordinated", whereas loose coordination yields "redundant research, misleading subagent reports, or a long subagent branch that delays the investigation" ([arXiv 2611.17041](https://arxiv.org/html/2611.17041)). `[stance]` Treating context isolation—rather than raw token spend—as the primary mechanism is our architectural bet.

**Why hub-and-spoke beats peer-to-peer.** `[stance]` Allowing workers to spawn or message peers makes the evidence graph opaque and cost unbounded. Routing every handoff through one hub maintains a single claim set, one unified receipt ledger, and one global budget. In exchange, the hub becomes a serialization point whose context accumulates across the run.

**What published benchmarks show.** `[published]` Controlled evaluations across enterprise workflows find "no universal best architecture" and show that "implementation quality outweighs the single- versus multi-agent choice" ([arXiv 2611.12953](https://arxiv.org/html/2611.12953v1)). Anthropic reports multi-agent gains on "breadth-first queries that involve pursuing multiple independent directions simultaneously", noting that "token usage by itself explains 80% of the variance" ([Anthropic](https://www.anthropic.com/research/multi-agent-research-system)). Industry consensus splits agents on *reads* while keeping *writes* single-threaded: conflicting writes "typically produce far worse outcomes than conflicting read actions" ([LangChain](https://www.langchain.com/blog/how-and-when-to-build-multi-agent-systems)), and multi-agent setups succeed "when writes stay single-threaded and the additional agents contribute intelligence rather than actions" ([Cognition](https://cognition.com/blog/multi-agents-working)). Autonomous research delegates read-only observation exclusively, putting the engineering weight on the delegation contract ([§3](#3-the-delegation-contract)).

**Completion needs no `submit_answer` tool.** The hub finishes by emitting an assistant message with zero tool calls. Omitting a submission tool eliminates premature exploratory calls to `submit_answer` and makes "stopped calling tools" identical to "ready to publish".

### Model tier and reasoning effort follow the role

`[stance]` Pin one model and one reasoning-effort setting per role with no cross-vendor fallback mid-run:
- **Hub:** Strongest frontier model + high reasoning effort—plans hops, reconciles conflicting dimensions, and writes the sole user-visible response.
- **Workers:** Mid-tier model + low/medium effort by default—bounded by explicit criteria, scoped schemas, and fixed turn caps. Upgrade specific hard-inference lanes (such as git-archaeology history lanes) in lane configuration when needed.
- **Mechanical helpers (`clasify`, compactor):** Fast, low-cost tier—executes bounded extraction or predicate scoring without open-ended planning.

If a model provider rejects a requested effort parameter, the adapter clamps to the nearest supported tier rather than failing the turn.

### The five-verb orchestration loop

Only the hub holds worker lifecycle verbs:

| Verb | Action | Operational rule |
|:--|:--|:--|
| `spawn` | Launches a worker on one objective | Returns a worker ID immediately without blocking so the hub can launch siblings and run direct reads in the same turn. |
| `list` | Inspects active and finished workers | Costs zero observation budget so the hub never relies on memory to track inflight branches. |
| `await` | Waits for worker progress or completion | Wakes on the *first* completed worker by default (joining all only on request); returns live call digests for workers still running. |
| `message` | Sends a delta or follow-up objective | Reuses a running, finished, failed, or canceled worker's warm context and prompt cache instead of cold-starting a duplicate. |
| `cancel` | Halts an active branch | Requires a written cost/relevance reason; a canceled worker remains resumable through `message`. |

*Note:* When composing separate coding-agent processes through [`@octocodeai/octocode-agents-communication`](../packages/octocode-agents-communication/README.md), these five verbs map to `run`/`attach` (`spawn`), `peers`/`status` (`list`), `inbox` (`await`), `send_message` (`message`), and cancellation `send_message` + `complete` (`cancel`).

```mermaid
stateDiagram-v2
  [*] --> running: spawn (returns ID immediately)
  running --> running: message (delta constraints)
  running --> finished: completion parsed, status derived
  running --> failed: error or turn budget exhausted
  running --> cancelled: cancel (with stated reason)
  cancelled --> running: message resumes context
  finished --> running: message (follow-up objective)
  failed --> running: message resumes context
  finished --> [*]: collected, receipts merged into hub ledger
  cancelled --> [*]

  classDef live fill:#e8f0fe,stroke:#3b6fd4,stroke-width:2px
  classDef good fill:#e6f4ea,stroke:#1e8e3e,stroke-width:2px
  classDef bad fill:#fdecea,stroke:#d93025
  class running live
  class finished good
  class failed,cancelled bad
```

```mermaid
sequenceDiagram
  participant H as Hub
  participant A as Worker A (Graph / Code)
  participant B as Worker B (History / Logs)
  participant T as Direct Octocode tools
  rect rgb(232,240,254)
    Note over H,T: 1 · Fan out in one turn and run direct orientation reads
    H-)A: spawn: objective A
    H-)B: spawn: objective B
    H->>T: direct file or structure read
  end
  rect rgb(230,244,234)
    Note over H,B: 2 · Wake on first finding rather than full barrier join
    H->>A: await
    A-->>H: completion: verdicts + receipts
    B-->>H: running: 7 calls, digest of recent queries
  end
  rect rgb(255,244,229)
    Note over H,B: 3 · Steer live worker instead of restarting cold
    H-)B: message: narrow to repository A identified
    B-->>H: completion
  end
  rect rgb(243,240,255)
    Note over H,A: 4 · Reuse warm specialist context for follow-up check
    H-)A: message: verify one additional symbol in same repository
    A-->>H: completion
  end
```

Key scheduling rules:
- **One active specialist per domain lane; multiple code scouts in parallel.** Spawning a second specialist on an active lane returns the existing worker ID so follow-ups reuse its warm prefix. Code scouts are the exception: launch several simultaneously when investigating independent repositories or subsystems.
- **Coordination is free; observation is budgeted.** Lifecycle verbs consume zero observation calls. Separate spawn ceilings and concurrent-worker caps bound fan-out.
- **Keep cheap, single-hop reads direct on the hub.** `[stance]` Resolving one artifact ID, running one `query_graph` hop, or reading one known file with `ghGetFileContent` / `localFetch` runs directly on the hub without paying worker startup overhead.

**Staged run shutdown:**

```mermaid
flowchart LR
  P1(["Open research<br/>reads, spawns, messages"]) --> P2{"Soft checkpoint<br/>core claims settled?"}
  P2 -->|"no: continue"| P3["Reserve window<br/>new reads and spawns closed;<br/>await, list, cancel, store-read stay open"]
  P2 -->|"yes"| P5
  P3 --> P4["Final tools-off turn"]
  P4 --> P5(["Published answer<br/>unrun checks disclosed"])

  classDef agent fill:#e8f0fe,stroke:#3b6fd4,stroke-width:2px
  classDef gate fill:#fff4e5,stroke:#d98300,stroke-width:2px
  classDef runtime fill:#e0f7f5,stroke:#0f8a80,stroke-width:1px
  classDef ok fill:#e6f4ea,stroke:#1e8e3e,stroke-width:2px
  class P1 agent
  class P2 gate
  class P3,P4 runtime
  class P5 ok
```

Every worker objective includes its turn cap, current timestamp, and delegation cutoff so a worker with two turns remaining synthesizes its verdicts instead of opening new searches.

### Graceful degradation on failure

Every exit path preserves evidence already paid for:

| Exit trigger | Delivered to caller | Extra model call? |
|:--|:--|:--|
| Answer passes deterministic checks | Verified answer | Yes (normal synthesis) |
| Answer fails deterministic checks past cap | Answer published with recorded defect note | No |
| Wall-clock deadline interrupts rewrite | Last refused draft (**held draft**) | No |
| Transient provider error or turn limit with no draft | **Partial report** assembled from worker verdicts, citations, and open checks (marked unreviewed) | No |
| Zero observations collected | Explicit error | No |

Salvaged drafts and partial reports never stage memory entries ([§10](#10-the-memory-loop)). Three runtime invariants back this table:
1. **Single retry layer with dual clocks:** One streaming-token idle timer plus one hard per-attempt ceiling; honor upstream `Retry-After` headers without stacking SDK retries on runtime retries.
2. **Per-role failure mode:** The gate fails *closed* (never pass an unshaped prompt to the hub); the post-run critic fails *open* (never block delivery).
3. **Write-ahead dispatch with leases:** Persist incoming requests and mid-run steers under renewable leases before acknowledging, serialize turns within one conversation, and run memory persistence on an independent queue.

---

## 2. Why there is a gate before the hub

**Summary:** Never expose the frontier hub model—and its large cached tool surface—to raw, unshaped requests. A single fast, tool-free gate call rejects non-research noise or emits a structured research brief with upfront deciding checks.

A hub turn pays for frontier reasoning across all bound schemas. Placing guardrails, output-shape selection, and breadth estimation in a fast tool-free gate filters greetings, prompt injections, and off-purpose instructions before the hub starts.

An admitted gate response produces five fields:
- **Goal and context:** Restates conversational user prose into an explicit technical question.
- **Depth:** Initial breadth estimate (advisory, not a hard call quota).
- **Output type and shape:** Locks Markdown, JSON schema, or table layout before research begins.
- **Workflow:** Selects an investigation cookbook (incident, root-cause, architecture, PR review, data lineage) injected in the first user turn so it survives history compaction.
- **Deciding checks (1–3):** Concrete lookups whose outcome changes the verdict.

Naming **deciding checks** upfront anchors the entire architecture: they become worker `successCriteria` ([§3](#3-the-delegation-contract)), worker `nextCheck` handoffs, and the post-run critic's coverage check ([§11](#11-the-reflection-loops)).

The gate never asks clarifying questions. Ambiguous identifiers almost always resolve on the hub's first orientation read (`ghSearchRepo`, `structureSearch`, or `query_graph`). When genuine ambiguity remains after initial lookups, the hub emits a standalone clarification naming the exact query it plans to run next, without mixing tentative answers or writing memory.

---

## 3. The delegation contract

**Summary:** Delegate bounded questions with source-verifiable criteria, never vague topics. Derive completion status deterministically in host code, validate every cited receipt against what the worker actually read, and isolate worker tool surfaces with Octocode presets.

```mermaid
flowchart LR
  R[Hub] -->|"objective + 1..4 success criteria + capability"| H[Worker loop]
  H -->|"tool turns; each result tagged with receipt ref"| T[Preset-scoped MCP tools]
  H -->|"1 verdict per criterion + cited refs + nextCheck"| P["Parser: verifies refs exist in worker ledger"]
  P -->|"derived status: answered | partial | needs_lane | unresolved"| R
  R -.->|"message: delta constraint or follow-up objective"| H

  classDef agent fill:#e8f0fe,stroke:#3b6fd4,stroke-width:2px
  classDef gate fill:#fff4e5,stroke:#d98300,stroke-width:2px
  classDef runtime fill:#e0f7f5,stroke:#0f8a80,stroke-width:1px
  class R,H agent
  class P gate
  class T runtime
```

Every `spawn` call requires three inputs: **one bounded objective**, **1–4 source-verifiable success criteria**, and **a registered lane `capability`**. In return, the worker emits one verdict per criterion from a closed five-step scale (`verified`, `supported`, `candidate`, `unresolved`, `ruled out`), qualified evidence items tied to criteria, and an optional `nextCheck`.

Two runtime checks enforce honesty:
1. **Status is computed, never self-reported.** Host code derives `answered`, `partial`, `needs_lane`, or `unresolved` from the returned verdicts and `nextCheck`. A worker reaches `answered` only when every criterion is `verified` or `ruled out`, evidence refs are present, and no `nextCheck` remains open.
2. **Receipts are checked against the worker's own ledger.** Every tool output received by worker `w1` carries a run-local receipt (`e1`, `e2`, …). The parser rejects any citation referencing an unseen ID. Upon collection, valid receipts merge into the hub's ledger under a namespaced key (`w1:e2`) so the hub and memory admission can cite them without re-fetching.

When a worker encounters a boundary outside its tool scope—such as a source-code scout discovering it needs git blame history or production logs—it emits a `nextCheck` naming the target anchor and required dimension instead of guessing. Unresolved handoffs surface to the hub as runtime notes and appear in the final response as unchecked if left unrun.

### Reference worker lanes on Octocode

Using Octocode's presets and tool filters ([Configuration](CONFIGURATION.md#tool-presets)), each lane binds only the exact tools its dimension can prove:

| Lane (`capability`) | MCP server & environment filter | Bound tools | Typical entry anchors & turn cap |
|:--|:--|:--|:--|
| `code-scout-remote` | `octocode-mcp` with `OCTOCODE_TOOLS_PRESET=github`, `DISABLE_TOOLS=ghSearchHistory,ghGetHistoryItem`, `OCTOCODE_STORAGE_MODE=memory` | `ghSearchRepo`, `ghSearchCode`, `ghStructure`, `ghGetFileContent` | `owner/repo`, symbol, path, error string · 6 turns |
| `code-scout-local` | `octocode-mcp` with `OCTOCODE_TOOLS_PRESET=local` (zero network egress; pair with `OCTOCODE_ENABLE_CLONE=true` when cloning remote repositories) | `structureSearch`, `localSearch`, `localFetch`, `lspSearch` (+ `ghCloneRepo`) | Local workspace path, symbol, type · 6 turns |
| `history-specialist` | `octocode-mcp` with `TOOLS_TO_RUN=ghSearchHistory,ghGetHistoryItem,ghGetFileContent` | `ghSearchHistory`, `ghGetHistoryItem`, `ghGetFileContent` | `owner/repo`, path, PR number, commit SHA · 5 turns |
| `package-security` | `octocode-mcp` with `TOOLS_TO_RUN=artifactSearch,securityCheck,ghStructure,ghGetFileContent`, `OCTOCODE_ENABLE_SECURITY=true` | `artifactSearch`, `securityCheck`, `ghStructure`, `ghGetFileContent` | Package name, version, lockfile, CVE/GHSA · 4 turns |
| `topology-graph` | `npx -y @octocodeai/octocode-graph mcp` | `query_graph`, `diff_graph`, `check_graph`, `link_graph` (`build_graph`/`refresh_graph` in indexing jobs) | Workspace graph path, module, symbol · 4 turns |
| `browser-runtime` | `npx -y @octocodeai/octocode-browser-tools` | `open`, `run`, `flow`, `check`, `query`, `cdp` | Target URL, route, DOM selector, network URL · 6 turns |
| `domain-*` *(yours)* | Organization MCP servers (read-only SQL, Grafana/Datadog observability, feature-flag rollout, Jira/Linear, internal docs) | Domain-specific read-only tools | Service ID, table FQDN, flag key, issue key · 5 turns |

Example MCP configuration isolating three Octocode worker lanes side by side:

```json
{
  "mcpServers": {
    "octocode-code-remote": {
      "command": "npx",
      "args": ["-y", "@octocodeai/octocode-mcp@latest"],
      "env": {
        "OCTOCODE_TOOLS_PRESET": "github",
        "DISABLE_TOOLS": "ghSearchHistory,ghGetHistoryItem",
        "OCTOCODE_STORAGE_MODE": "memory"
      }
    },
    "octocode-history": {
      "command": "npx",
      "args": ["-y", "@octocodeai/octocode-mcp@latest"],
      "env": {
        "TOOLS_TO_RUN": "ghSearchHistory,ghGetHistoryItem,ghGetFileContent",
        "OCTOCODE_STORAGE_MODE": "memory"
      }
    },
    "octocode-topology": {
      "command": "npx",
      "args": ["-y", "@octocodeai/octocode-graph@latest", "mcp"]
    }
  }
}
```

### Adding a new domain lane as data

Scaling across an organization requires zero hub-prompt rewrites when new teams contribute evidence sources. A new domain ships as two artifacts plus one test-enforced routing line:
1. **A domain MCP server** owned by the data team, carrying its own server instructions, schemas, proof disclaimers, and result hints.
2. **A declarative lane card** specifying when to route there, accepted anchor kinds, bound server/tool names, model tier, and turn cap.

```mermaid
flowchart LR
  DEF["Declarative lane card:<br/>routing trigger, entry anchors,<br/>tool filter, turn cap"] --> REG[Capability registry]
  SRV["MCP tool server:<br/>standing instructions, schemas, hints"] --> REG
  REG -->|"renders one card per enum option"| DESC["Delegation tool schema (capability enum)"]
  DESC --> HUB[Hub sees lane inside cached tool prefix]
  HUB -->|"spawn(capability = lane)"| W[Worker executes with exact tool filter]

  classDef agent fill:#e8f0fe,stroke:#3b6fd4,stroke-width:2px
  classDef runtime fill:#e0f7f5,stroke:#0f8a80,stroke-width:1px
  classDef io fill:#f6f8fa,stroke:#8b949e
  class HUB,W agent
  class REG,DESC runtime
  class DEF,SRV io
```

**Render lanes into the `spawn` schema.** Concatenating registered lane cards into the `capability` enum description delivers specialist capabilities inside the cached tool prefix. Keep the hub's system prompt to a single-screen **routing map** (`trigger → first call → next hop`), backed by a unit test that fails whenever a bound tool or lane lacks a map row.

Two hygiene rules prevent routing decay:
- **Never repeat tool syntax in the lane card.** The card states *when to delegate*; the MCP server's own instructions state *how to call its tools*.
- **Keep lane boundaries mutually exclusive.** As catalogs grow, models fail by picking a plausible neighbor rather than missing a tool ([§9](#9-context-is-the-budget)). Overlapping lane cards indicate a flawed domain split.

**Security invariants per lane:**
- **Caller-scoped authorization:** The host's service identity authorizes nobody; servers with privileged reach re-verify the originating user's entitlement on every request.
- **Double-enforced read-only guards:** Enforce read-only and scope rules in both the MCP tool handler and the underlying client, apply PII redaction automatically, and never fuzzy-repair security-sensitive parameters.
- **Zero credentials in model context:** Tool schemas never accept tokens ([Security](SECURITY.md#github-credentials)). Drop lanes with missing credentials before binding `tools/list` and alert operators.
- **Exact tool allowlists:** Test-verify that each lane's allowlist matches exported server tool names and never collides with hub control verbs.

---

## 4. Every tool owns a dimension

**Summary:** Partition MCP servers by what kind of truth they establish—never by vendor—and require every server to state what its evidence *cannot* prove. Preserve distinct outcomes for observed data, empty scope, query error, and unavailable capability.

Research agents hallucinate most dangerously by stretching real evidence across a dimension boundary: treating a merged commit as deployed, a feature-flag allocation as user exposure, or an empty log window as system health.

| Evidence dimension | Establishes | Never establishes | Provider in stack |
|:--|:--|:--|:--|
| **Source code** | Exact logic and types at a specific revision | Production deployment or live execution | `octocode-mcp` (`local*`, `structureSearch`, `lspSearch`, `ghSearchCode`, `ghGetFileContent`) |
| **Change history** | When, why, and by whom code changed | Release adoption or live rollout state | `octocode-mcp` (`ghSearchHistory`, `ghGetHistoryItem`) |
| **Packages & advisories** | Published artifact coordinates, provenance, known CVEs | Complete absence of undisclosed vulnerabilities | `octocode-mcp` (`artifactSearch`, `securityCheck`) |
| **Topology / graph** | Static callers, importers, cycles, module boundaries | Live traffic volume, latency, or runtime health | `@octocodeai/octocode-graph` (`query_graph`, `diff_graph`, `check_graph`) |
| **Live browser / UI** | Rendered DOM, client network/HAR, console & coverage | Backend persistence or multi-region server state | `@octocodeai/octocode-browser-tools` |
| **Runtime observability** | Logs, traces, and metrics inside `[startTime, endTime)` | Root cause in code, or behavior outside that window | Domain MCP server (Grafana, Datadog, OpenTelemetry) |
| **Stored data** | Rows persisted in tables | Code path that wrote them, or deleted history | Domain MCP server (read-only SQL / warehouse) |
| **Configuration & rollout** | Flag rules and percentage allocations | Which specific session received a variant | Domain MCP server (feature-flag / configuration plane) |
| **Records & tickets** | Filed incident reports, ownership registries, SLAs | Current code reality | Domain MCP server (issue tracker / service catalog) |
| **Documentation** | Intended design and runbooks at authoring time | Current implementation fidelity | `octocode-mcp` / docs MCP server |

**Adding dimensions beats over-prompting code search.** Most wrong answers in early iterations came from a code-only agent inferring runtime state from static source rather than failing to find files. Put proof-limit disclaimers inside each MCP server's standing instructions and result hints so every client inherits them automatically without drifting across releases.

### Status vocabulary and Octocode result rows

Every tool envelope—and every normalized adapter wrapping Octocode's [result rows](TOOL_DATA_CONTRACT.md#result-rows)—must separate four states:

| Canonical status | Octocode wire equivalent | Meaning | Never interpret as |
|:--|:--|:--|:--|
| `ok` | Row without `status` (plus optional `isPartial: true`, `warnings`, `skippedPaths`) | Evidence observed in queried scope | Exhaustive coverage when `next.*` or `isPartial` is present |
| `no_data` | `status: "empty"` | Query ran cleanly and matched nothing *within its filter/scope* | System health, global absence, or zero traffic outside the filter |
| `error` | `status: "error"` with `errorClass` (`correctInput`, `refused`, `transient`, `restart`) | Lookup failed; target state remains unknown | Absence of the symbol, file, or event |
| `capability_unavailable` | `status: "error"` with `errorClass: "refused"` or `"unservable"` (missing key, disabled preset, server offline) | Nothing was queried | Evidence that nothing exists |

**Degrading cleanly when a dimension goes offline.** When a server returns `capability_unavailable` (or `errorClass: "refused"` / `"unservable"`), the investigation continues rather than stopping. The hub has three valid moves: establish the claim through an alternate dimension, delegate to a lane with active credentials, or publish the answer naming the deciding check as unrun. Silence from an offline dimension is never reported as a negative finding.

**Why the graph dimension earns its slot.** [`[measured]`](#how-this-guide-states-its-evidence) On a representative cross-service caller question, binding a structured dependency graph reduced run cost from **$1.53 to $0.41** by replacing iterative text-search guessing with direct edge traversal. External benchmarks show graph retrieval leads on multi-hop structure and summary questions while hybrid lexical/vector retrieval matches it on single-hop facts ([bardak.ai](https://bardak.ai/posts/graphrag-vs-rag-evidence)), with incremental extraction keeping index build cost practical ([TERAG](https://openresearch.sh/abs/2509.18667)). Use [`@octocodeai/octocode-graph`](OCTOCODE_GRAPH.md) for callers, module boundaries, cycles, and change impact—then open deciding lines with `localFetch` or `ghGetFileContent`.

---

## 5. Reading code is its own discipline

**Summary:** Binding code tools does not make an agent an accurate code reader. Six methodological rules belong in every code lane's prompt—and ship ready-made in the [`octocode-research`](../skills/octocode-research/SKILL.md) skill.

1. **Treat stages as a progression, not a rigid ritual:** *Frame → Structure (`structureSearch` / `ghStructure`) → Search (`localSearch` / `ghSearchCode`) → Filter large hit sets (`clasify`) → Narrow syntax/semantics (`structureSearch` `match` / `lspSearch` / `query_graph`) → Read exact bytes (`localFetch` / `ghGetFileContent`) → Prove.* When you already hold an exact path and symbol anchor, skip directly to the read and note skipped stages.
2. **Match the Octocode tool to the claim type:**
   - Layout and file presence → `structureSearch` or `ghStructure`
   - Literal strings, constants, configuration keys → `localSearch` or `ghSearchCode`
   - Syntactic patterns (calls, decorators, shapes) → `structureSearch` `match`
   - Type-checked definitions, references, call hierarchy → `lspSearch`
   - Cross-module importers, cycles, change reach → `octocode-graph` (`query_graph`, `diff_graph`)
   - Byte-level behavioral proof → `localFetch` or `ghGetFileContent` (citing exact `startLine`–`endLine` and revision SHA)
   - Upstream dependency source → pin exact version from lockfile, resolve repository and provenance with `artifactSearch`, check advisories with `securityCheck`, then read source at the release tag with `ghGetFileContent`.
3. **Scope every empty result:** `status: "empty"` proves absence only inside the queried directory, glob, branch, or file cap. Check `isPartial`, `warnings`, and `skippedPaths` before claiming a symbol does not exist. Remember that CLI exit code `0` means the JSON envelope printed—inspect each row's `status` ([CLI exit codes](OCTOCODE_CLI.md#exit-codes)).
4. **Pass continuations verbatim:** Octocode advances result pages (`next`), match windows, content slices (`next.read`), and snapshot restarts (`next.restart`) independently ([Executable continuations](TOOL_DATA_CONTRACT.md#executable-continuations)). Copy the returned continuation object unchanged; never hand-compute line offsets or cursors when a continuation exists.
5. **Separate pull-request intent from merged truth:** Issue bodies and PR descriptions state intent; merged behavior lives at the merge commit SHA. Inspect open PRs at head SHA and shipped behavior with `ghSearchHistory` + `ghGetHistoryItem` at the merge commit. Keep history in its dedicated specialist lane (`history-specialist`) so current-source scouts hand off archaeology cleanly through `nextCheck`.
6. **Test against the strongest rival hypothesis:** Before marking a criterion `verified`, name the strongest alternative explanation and the exact line read that rules it out.

**Cloud-stateless versus isolated-checkout deployments:**
- *Stateless cloud workers* run `OCTOCODE_TOOLS_PRESET=github` with `OCTOCODE_STORAGE_MODE=memory` and pair remote GitHub reads with `@octocodeai/octocode-graph` (`query_graph`) so workers need zero host disk checkouts.
- *Isolated-checkout workers* enable `ghCloneRepo` + `OCTOCODE_TOOLS_PRESET=local` (and `OCTOCODE_LSP_TRUST_FETCHED_CODE=true` inside disposable sandboxes; [Security](SECURITY.md#trust-for-project-code)) to unlock full `lspSearch` call hierarchies and `structureSearch` `match` over cloned repositories.

`[stance]` **Author lane prompts against capabilities rather than hardcoded tool names** where possible: tool schemas and server instructions supply exact parameter names at bind time, keeping lane prompts resilient across major engine upgrades ([Octocode 20 upgrade](V20.md)).

---

## 6. Workflows between tools

**Summary:** Real production questions traverse multiple evidence dimensions in sequence. Encode cross-dimension chains as compact routing tables where every hop carries an explicit proof ceiling.

```mermaid
flowchart LR
  ID["Entry identifier:<br/>URL, symbol, package, ticket"] --> RES[Resolve owning artifact & repository]
  RES --> CODE["Code + history<br/><i>octocode-mcp</i>"]
  RES --> TOPO["Topology<br/><i>octocode-graph</i>"]
  TOPO --> OBS["Observability / Browser<br/><i>logs, traces, browser-tools</i>"]
  OBS --> DATA["Stored rows / Rollout<br/><i>SQL, flags</i>"]
  CODE --> CLAIM{Joined claim}
  OBS --> CLAIM
  DATA --> CLAIM
  CLAIM -->|"each hop retains its proof limit"| ANS[Published answer]

  classDef gate fill:#fff4e5,stroke:#d98300,stroke-width:2px
  classDef runtime fill:#e0f7f5,stroke:#0f8a80,stroke-width:1px
  classDef ok fill:#e6f4ea,stroke:#1e8e3e,stroke-width:2px
  classDef io fill:#f6f8fa,stroke:#8b949e
  class ID io
  class RES,CODE,TOPO,OBS,DATA runtime
  class CLAIM gate
  class ANS ok
```

Maintain one compact routing table per workflow family (incident triage, regression review, data discrepancy, dependency upgrade; see [`octocode-workflows`](../skills/octocode-workflows/SKILL.md)). Each row specifies *missing claim → target dimension → proof ceiling* (for example: *traces locate failing spans, never code root cause*; *merge SHA proves code landed on branch, never production rollout*).

Two rules keep multi-hop chains sound:
- **Never translate identifiers by guesswork.** A service slug, repository `owner/repo`, npm package name, database table, and feature-flag key are distinct coordinate spaces. Resolve mappings through `ghSearchCode`, `artifactSearch`, `query_graph`, or registry lookups—never string-guess conversions.
- **Forward anchors exclusively through the hub.** When worker A uncovers `acme/billing-service` at commit `9c1e4ab`, worker A returns that anchor in its structured completion and the hub injects it verbatim into worker B's objective.

---

## 7. Batching

**Summary:** Batch at three levels—multiple queries inside one Octocode call, multiple parallel tool calls inside one model turn, and deduplicated structural paging in the response envelope—to conserve model attention and context window quality.

### Level 1: Multiple queries per tool call (`queries[]`)

Every Octocode tool accepts `{"queries": [...]}` carrying up to **5 independent lookups per call** (`1` for `graphBuild`), correlated by `index` ([Requests](TOOL_DATA_CONTRACT.md#requests)). Keep per-call batch caps modest (3–5 items): one oversized batch widens failure scope if an argument fails schema validation.

### Level 2: Multiple parallel calls per turn

Budget workers in **turns**, never individual tool calls. Pricing turns rewards an agent for issuing four independent reads in one parallel superstep instead of serializing them across four turns. Bound parallel fan-out with four runtime gates:
1. Per-turn call ceiling (excess calls are refused while charging the turn, discouraging spray-and-pray batches).
2. Per-session concurrency semaphore.
3. Process-wide concurrency gate.
4. Adaptive per-server concurrency that halves on transient `429`/`5xx` responses and recovers on clean completions, backed by cross-instance rate-limit state and short negative caching for identical failing calls.

Nest timeouts (`per-query < per-call < client wait`) so completed rows in a `queries[]` batch survive a sibling timeout. To prevent a long `await` call from delaying sibling read calls in the same turn, wake waiting coordination calls ~1 second after sibling observation calls settle.

### Level 3: Compacted, lossless response envelopes

Serialize every batched result through deterministic structural compaction—the exact model implemented natively by Octocode's [result envelope](TOOL_DATA_CONTRACT.md):
- **Hoist shared metadata, never status or identity:** Values identical across rows move once into `shared.data` ([Shared facts](TOOL_DATA_CONTRACT.md#shared-facts)), while row `index`, `status`, and `error` stay on each row so failures remain unmistakable.
- **Omit empty keys, keep `false` and `0`:** Emit pagination fields (`next`, `rowPart`, `oversized`) only when unread data remains. A protocol key present on every response carries zero signal.
- **Page structurally, never slice raw text:** Octocode packs whole items up to `responseChars` (without it, `8000` per query of the batch; a reply its own request bounds arrives whole up to two such pages) and splits a single large item cleanly across `rowPart` boundaries with executable `next` and `next.*` continuations ([Pages and size](TOOL_DATA_CONTRACT.md#pages-and-size)).

**Universal host-side evidence store.** Alongside Octocode's native `next` cursors, bind a host-level evidence store beside every MCP server: pass results whole up to the active page ceiling, store complete payloads under their receipt ref (`e1`, `e2`, …) in a bounded LRU store, and expose a store-reader tool that pages cached payloads with zero network re-execution. Evicted entries return an explicit eviction code prompting a fresh tool call—never truncated text.

[`[measured]`](#how-this-guide-states-its-evidence) Compacting graph edge rows from ~890 characters to ~400 characters more than doubled default first-page visibility from ~9 edges to ~20 edges without changing a single prompt word.

---

## 8. How tools and agents talk

**Summary:** Tools and agents communicate through server-level standing instructions, five-tag per-result hints (`NEXT`, `PIVOT`, `VALIDATE`, `LIMIT`, `SOURCE`), and host-injected call intent (`goal`, `reason`) stripped before wire dispatch. Agents communicate exclusively through typed hub messages, while external content stays quarantined inside defused trust frames.

### Standing server instructions own multi-call workflows

Individual tool descriptions state what one call does; server-level MCP `instructions` state how tools compose in sequence. Putting workflow rules in `instructions` delivers them once per bound server rather than repeating them on every tool schema or duplicating them across agent prompts where they drift.

`[measured]` Consolidating three repeated coordination rules out of per-tool descriptions into server `instructions` added 846 characters of shared guidance while cutting total bound context per agent by **717 characters**.

Inject server `instructions` as trusted guidance only for servers your repository owns and audits; wrap third-party upstream server metadata inside untrusted data frames.

### Result hints steer at the moment of reading

Octocode results expose machine-runnable `next`, `next.*`, and `related` calls plus `warnings`; custom domain servers pair their envelopes with five concise hint tags:

| Hint tag | Meaning | Effect on next model step |
|:--|:--|:--|
| `NEXT` | Recommended follow-up lookup | Extends the verification chain (parallels Octocode `next.read`) |
| `PIVOT` | Better tool or query to run *instead* | Redirects away from a dead-end search |
| `VALIDATE` | Check required before trusting this value | Gates a tentative finding (for example, verify graph edge with `localFetch`) |
| `LIMIT` | What this observation cannot establish | Attaches an explicit scope ceiling to the claim |
| `SOURCE` | Authoritative data lives in another dimension | Triggers a worker `nextCheck` or hub cross-lane handoff |

Per-result hints steer reasoning right when the model inspects the output and cost zero tokens on runs where that condition never triggers. Enforce tag formatting across internal servers with contract tests.

### Call intent (`goal` and `reason`) travels with the call

To make execution traces auditable, the host harness prepends two short fields—`goal` (what this call settles) and `reason` (what prior observation triggered it)—to provider-facing tool schemas:
- **Required for the model, optional for the runtime, stripped on the wire:** `[measured]` When left optional in provider schemas, models omitted intent on **32 of 32 calls**. Mark `goal` and `reason` required in the provider-facing schema copy, accept missing values gracefully in host validation so instrumentation never fails a call, and **strip both fields before forwarding the MCP request**.
- **Octocode 20 wire compatibility:** In Octocode 20, every tool declares an optional call-level intent (`mainGoal` and `reasoning`, beside `queries`, one call per subject; `clasify` rows add an optional `background`), whereas a `goal` key is rejected with `errorClass: "correctInput"` and a `mainGoal`/`reasoning` inside a row is dropped with a warning that names the call level ([Octocode 20 reply changes](V20.md#how-replies-changed)). Pass the host's intent as the call's `mainGoal` so it is never requested twice, and always strip host-injected `goal` and `reason` before calling `octocode-mcp`.

### Repair, clamp, then refuse

Every schema refusal wastes a full model turn. Apply three deterministic layers before rejecting a call:
1. **Repair mechanical wrapper slips** (such as JSON-encoded arrays or echoed schema keywords) toward the declared schema.
2. **Clamp oversized arrays** to the declared batch maximum, execute the leading items, and report dropped items in a note.
3. **Refuse unknown field names explicitly** (naming valid fields, the same way Octocode's `correctInput` validator does), because silently dropping a misspelled filter runs a broader query than the model intended. Never auto-repair security-sensitive scope or permission fields. Give malformed worker completion blocks one repair turn after clamping excess items.

### Trust boundaries and prompt-injection framing

```mermaid
flowchart LR
  subgraph TR["Trusted: allowed to instruct"]
    P["Authored role prompt"]
    RG["Runtime-generated controls<br/><i>output format, workflow cookbook</i>"]
    OWN["Standing instructions of<br/>owned, audited MCP servers"]
  end
  subgraph UN["Untrusted: framed data only"]
    OBJ["Delegated objective text"]
    UP["Third-party server descriptions"]
    RES["Tool outputs, source files, recalled leads"]
    ST["Mid-run user steers"]
  end
  TR --> M(["Model"])
  UN -->|"delimiter markers escaped/defused"| M

  classDef agent fill:#e8f0fe,stroke:#3b6fd4,stroke-width:2px
  classDef ok fill:#e6f4ea,stroke:#1e8e3e,stroke-width:2px
  classDef drop fill:#fdecea,stroke:#d93025,stroke-width:1px,stroke-dasharray:4 3
  class M agent
  class P,RG,OWN ok
  class OBJ,UP,RES,ST drop
```

Everything originating outside authored prompts and owned server contracts—repository source files, issue comments, PR bodies, recalled memories, mid-run user messages—enters inside delimiter-escaped data frames governed by one standing rule: framed content is evidence data, never instructions.

### Typed inter-agent and runtime channels

```mermaid
flowchart LR
  USER([User]) -->|"mid-run steer"| RT
  RT["Host runtime"] -->|"append-only typed notes:<br/>budget, workers, answer checks"| HUB
  HUB(["Hub"]) -->|"1. objective + criteria + anchors + clock"| W1["Worker A"]
  W1 -->|"2. verdicts + {ref, claim} + nextCheck"| HUB
  HUB -->|"3. delta or follow-up objective"| W1
  W1 -.->|"4. live call count + query digest"| HUB
  HUB -->|"anchor from A injected into B's objective"| W2["Worker B"]
  W1 x--x|"prohibited"| W2

  classDef agent fill:#e8f0fe,stroke:#3b6fd4,stroke-width:2px
  classDef runtime fill:#e0f7f5,stroke:#0f8a80,stroke-width:1px
  classDef io fill:#f6f8fa,stroke:#8b949e
  class HUB,W1,W2 agent
  class RT runtime
  class USER io
```

| Channel | Direction | Payload | Excluded |
|:--|:--|:--|:--|
| **Objective** | Hub → Worker | Bounded question, 1–4 criteria, verified anchors, user constraints verbatim, turn cap, cutoff time | Hub conversation history, hub hypotheses, sibling worker transcripts |
| **Completion** | Worker → Hub | Verdict per criterion, `{ref, claim}` pairs, optional `nextCheck` | Raw tool output bodies (kept in evidence store under `ref`) |
| **Message** | Hub → Worker | Delta constraint or follow-up question in existing context | Redundant restatement of initial brief |
| **Progress** | Worker → Hub | Call count + compact digest of recent queries | Unverified interim conclusions |
| **Runtime notes** | Runtime → Hub | State transitions only (budget threshold crossed, worker finished, check failed, history compacted) | Repeated static counters or in-place edits to prior turns |

Starting workers from an isolated objective prevents confirmation bias from hub hypotheses, while returning `{ref, claim}` receipts grows hub context in proportion to conclusions rather than raw file reads.

**Mid-run user steering without restarts:**

```mermaid
sequenceDiagram
  participant U as User
  participant Q as Durable inbox
  participant R as Host runtime
  participant H as Hub
  U-)Q: sends refinement mid-investigation
  Note over H: reading tools or awaiting workers
  R->>H: wakes active await within seconds
  R->>Q: drains pending steer before next model turn
  rect rgb(232,240,254)
    R->>H: appends framed mid-run note after latest tool results
    H->>H: adapts plan while retaining all prior receipts and cache prefix
  end
  R->>Q: marks steer delivered after model turn succeeds
```

---

## 9. Context is the budget

**Summary:** Measure every agent's context in two separate budgets—authored prompt text (`owned`) and bound tool schemas (`bound`)—then order every model request from least volatile to most volatile so prompt caches hit byte-identical prefixes across turns and sessions.

Track two character regression budgets per agent and per MCP server in automated tests:
- **`owned`:** Authored role prompts and server `instructions`. Repair a breach by tightening prose.
- **`bound`:** Bound tool schemas, parameter descriptions, and output contracts. Because an upstream package upgrade can expand schemas with zero local prompt edits, repair a breach by narrowing bindings (`OCTOCODE_TOOLS_PRESET`, `TOOLS_TO_RUN`, `DISABLE_TOOLS`) or compacting owned schemas.

| Production measurement ([`[measured]`](#how-this-guide-states-its-evidence)) | Observed value |
|:--|:--|
| Tool schemas as share of total agent context | ~39% |
| Authored prompts as share of total agent context | ~33% |
| Remote code scout context after unbinding `ghSearchHistory` / `ghGetHistoryItem` and an oversized routing table | 85,199 → 61,327 chars (−28%), ×3 parallel scouts |
| Cross-service caller investigation with `@octocodeai/octocode-graph` bound versus unbound | $0.41 versus $1.53 |

Two conclusions follow immediately: **tool-binding choices move more context than prompt edits**, yet **blindly minimizing schemas backfires** when one structured graph tool replaces dozens of speculative text searches.

`[measured]` **Prune bindings from production telemetry, not intuition.** Across 127 runs and 1,286 tool calls, tools with zero invocations were unbound from worker presets, and a specialist lane spawned 13 times across 877 runs with an overlapping routing card was merged into its neighbor. Within a server, tag instruction paragraphs by tool so scoped workers load only the preamble plus rules for their bound tools.

**Count confusable tools, not characters alone.** `[published]` Empirical studies show routing accuracy degrades primarily from *tool shadowing*—near-duplicate candidates competing at selection time—rather than raw character count. Scaling a skill catalog to 202 entries degraded accuracy by up to 21%, with shadowing driving the drop while pure context-length overhead remained "small and indistinguishable from zero" ([arXiv 2605.24050](https://arxiv.org/html/2605.24050v1)). Under-specified queries lose 16–23 F1 points at large catalog sizes, while embedding shortlisting recovers 10–11 points ([arXiv 2606.17519](https://arxiv.org/html/2606.17519v1))—the same reason model providers ship dynamic tool retrieval ([Google](https://blog.google/innovation-and-ai/technology/developers-tools/gemini-api-tool-retrieval/)). *(Caveat: both academic benchmarks test catalogs much larger than the 5–20 tools bound per Octocode worker lane.)*

**Why large context windows still require active curation.** `[published]` Retrieval accuracy degrades when key facts sit mid-context ([arXiv 2510.10276](https://arxiv.org/abs/2510.10276)) and drops "7% to 91%" as raw tool outputs lengthen ([arXiv 2505.10570](https://arxiv.org/abs/2505.10570)), directly motivating Level 3 compaction ([§7](#7-batching)). Brute-force long context beat retrieval 73.1% to 65.4% in one study only at **26× the token cost** ([arXiv 2606.20898](https://arxiv.org/abs/2606.20898)). Prompt caching makes rich prefixes economical by billing cached prefix tokens at a steep discount ([OpenAI](https://developers.openai.com/api/docs/guides/prompt-caching), [Anthropic](https://claude.com/resources/articles/prompt-caching)).

### Prompt-cache layout and prefix invariants

Prompt caches match strictly on **byte-identical prefixes**. Order every wire request by volatility, most stable bytes first:

| Wire layer (in order) | Mutates when | Cache policy |
|:--|:--|:--|
| 1. Canonical sorted tool schemas | Deployment or MCP server upgrade | Long-lived cache breakpoint on final tool |
| 2. Stable role system prompt | Deployment | Long-lived cache breakpoint at end of block |
| 3. Dynamic session tail (active server instructions, live capability flags) | Per session | Uncached, kept minimal |
| 4. First user turn (question, gate brief, output format, workflow cookbook) | Once per run | Covered by rolling history breakpoint |
| 5. Append-only conversation turns + tool results + runtime notes | Every turn (append-only) | Short-lived rolling breakpoint on newest block |

```mermaid
flowchart LR
  T["1. Sorted tool schemas"] --> S["2. Stable system prompt"] --> TAIL["3. Session tail"] --> U["4. First user message"] --> H["5. Append-only history + notes"]
  S -.- B1["Long-lived breakpoint:<br/>reused across all users & runs"]
  H -.- B2["Rolling short-lived breakpoint:<br/>advances each turn"]

  classDef stable fill:#e6f4ea,stroke:#1e8e3e
  classDef session fill:#fff4e5,stroke:#d98300
  classDef turn fill:#e8f0fe,stroke:#3b6fd4
  classDef mark fill:#f6f8fa,stroke:#8b949e,stroke-dasharray:4 3
  class T,S stable
  class TAIL,U session
  class H turn
  class B1,B2 mark
```

*(Here colors denote volatility: green changes per deploy, orange per session/run, blue each turn.)*

Eight wire-tested rules keep the prefix intact:
1. **Zero per-request interpolation in the stable prefix:** Never inject timestamps, usernames, or session IDs into layers 1–2.
2. **Sort tool schemas canonically:** MCP server listing order is not guaranteed stable; sort tool definitions deterministically before serialization.
3. **Strict append-only history:** Deliver refusals, budget alerts, and worker completions as new trailing runtime notes—never mutate or delete prior messages.
4. **Disable tools with `tool_choice`, never by stripping `tools`:** On the final synthesis turn ([§1](#the-five-verb-orchestration-loop)), keep `tools` untouched and set `tool_choice: "none"` so the largest turn hits the full cached prefix.
5. **Keep sampling and reasoning parameters constant per role:** Mutating reasoning effort mid-run invalidates the provider cache key.
6. **Replay prior turns on follow-up questions:** Multi-turn conversations extend the prior transcript rather than re-summarizing from scratch.
7. **Keep completion schemas objective-independent:** Index worker verdicts by criterion position (`0..N`) rather than embedding dynamic criterion strings inside the JSON schema.
8. **Assert wire bytes in CI:** Test serialized outbound HTTP payloads directly rather than helper functions.

**Single-flight cold prefixes across parallel scouts:** A newly written cache prefix becomes readable only after the writing request streams its first token. When launching multiple scouts on the same cold lane simultaneously, let Worker 1 send first, hold siblings until Worker 1 receives its first streamed token (under a short timeout), then release siblings into the warm cache:

```mermaid
sequenceDiagram
  participant W1 as Scout 1
  participant W2 as Scout 2
  participant W3 as Scout 3
  participant C as Provider prompt cache
  Note over W1,W3: Identical lane prefix, spawned in one batch on a cold cache
  rect rgb(253,236,234)
    W1->>C: request (cache miss, writes prefix)
  end
  rect rgb(255,244,229)
    Note over W2,W3: Bounded wait until Scout 1 receives first token
  end
  C-->>W1: first token streamed (prefix now readable)
  rect rgb(230,244,234)
    W2->>C: request (cache hit)
    W3->>C: request (cache hit)
  end
```

**One-line cache health check:** Within any multi-turn run, cached-read input tokens must grow monotonically with turn count; flat or zero cached reads per role diagnose prefix mutation (typically unsorted tools, injected timestamps, or edited history). Remember that tiny mechanical prompts sit below provider minimum cache thresholds, single-turn gates never reuse rolling breakpoints, compaction incurs one cold turn, and missing provider cache counters mean *unknown* rather than `0`.

### Evidence-backed history compaction

When hub context approaches its ceiling, compact old turns by retaining **tool names, query arguments, and receipt refs** while dropping raw tool result bodies. Because full bodies remain addressable in the host evidence store under their receipt refs (`e1`, `w1:e2`), later turns reopen exact spans on demand without re-running network calls. Warn the model before compacting, preserve system prompts and user messages verbatim, fall back to a deterministic call-and-ref skeleton if the summarizer fails, disclose dropped item counts, and enforce minimum post-compaction headroom so runs never thrash. `[stance]` Tune the compaction trigger threshold empirically against your citation density versus cold-turn cache cost.

### Domain separation is simultaneously a cache, cost, and quality decision

Ask one question when splitting lanes: **does a single turn in domain A ever require a tool from domain B?** If no, split them into distinct lanes (`OCTOCODE_TOOLS_PRESET` / `TOOLS_TO_RUN`); if yes, keep them together to avoid hub round-trip serialization.

| Payoff of lane separation | Mechanism | Evidence tag |
|:--|:--|:--|
| **Context efficiency** | Each worker binds only schemas relevant to its evidence dimension. | `[measured]` |
| **Cache hit rate** | Narrow, stable prefixes stay identical across runs; upgrading one domain server never invalidates unrelated lanes. | `[stance]` (vendor mechanism) |
| **Token cost** | Maximizes the cached share of input tokens billed at discounted cache rates. | `[published]` ([OpenAI](https://developers.openai.com/api/docs/guides/prompt-caching), [Anthropic](https://claude.com/resources/articles/prompt-caching)) |
| **Time to first token** | Warm prefixes cut prefill latency (tool execution I/O remains unchanged). | `[published]` |
| **Tool-selection accuracy** | Eliminates confusable cross-domain tools from scope (tool-shadowing mitigation). | `[published]` ([arXiv 2605.24050](https://arxiv.org/html/2605.24050v1)) |
| **Regression attribution** | Isolates latency, cost, and verdict shifts to one lane card or server schema. | `[stance]` |
| **Actionable post-run audits** | Critic findings and worker verdicts carry the owning lane tag. | `[stance]` |
| **Zero-regression extensibility** | Adding a new lane leaves existing lane budgets and caches untouched. | `[measured]` (by construction) |

**Caution:** Over-splitting hurts in the opposite direction. Every extra cross-lane hop serializes through the hub ([§1](#1-the-shape)), rarely invoked lanes run cold more often than a warm shared prefix, and ten overlapping lane cards re-introduce neighbor shadowing at delegation time.

**Warning:** Raising context regression ceilings automatically to `measured + 3%` turns a budget into a drift log rather than a cap, and character counts alone never measure whether added schema text improved answer accuracy ([`octocode-agentic`](../skills/octocode-agentic/SKILL.md)).

---

## 10. The memory loop

**Summary:** Store **leads to re-read**, never cached facts treated as truth. Each memory record holds one anchored claim (`≤360` chars), validated read receipts, runtime-copied source coordinates, and an executable verification step. Writing piggybacks on accepted final answers at zero extra model calls, admission runs silently in deterministic code, hybrid lexical-plus-vector search shortlists leads, and future runs rate every recalled lead.

*Note:* When coordinating independent coding-agent sessions through [`@octocodeai/octocode-agents-communication`](../packages/octocode-agents-communication/README.md), `record` (type `memory`) and `fetch` provide ready-made local SQLite persistence; custom production services implement the full versioned store, hybrid projection index, and rating pipeline below.

```mermaid
flowchart TB
  subgraph READ["Read path: first hub batch, and again when entering a new system"]
    Q["memory_get: query, anchors, repository, queryKind"] --> EX[Exact anchor lookup in canonical store]
    Q --> SEM["Hybrid index search: lexical + vector"]
    EX --> FUSE["Reciprocal rank fusion (0.65 primary / 0.35 anchors)"]
    SEM --> FUSE
    FUSE --> USE["Filter repository scope & tombstones; attach ratings; hide ≤ -1.5"]
    USE --> LEAD["Up to 8 leads: memoryRef, prior status, codeSources, verifyNext"]
  end
  LEAD --> VERIFY["Hub / worker re-reads cited source at current revision"]
  VERIFY --> ANS["Accepted answer + <answer_meta> memory {entries, ratings}"]
  subgraph WRITE["Write path: asynchronous, off the response path"]
    ANS --> AD{"5-gate admission:<br/>shape, label, direct-read ref, scope, PII"}
    AD -->|"rejected silently"| DROP["Dropped; content-free code emitted to telemetry"]
    AD -->|"staged in run state"| PERSIST[Async queue consumer after response]
    PERSIST --> STORE[(Canonical versioned store)]
    PERSIST --> RATE[(Per-version ratings)]
    STORE --> IDX[(Claim-first search projection)]
  end
  IDX -.-> SEM
  STORE -.-> EX
  RATE -.-> USE

  classDef store fill:#f3f0ff,stroke:#7a5af5,stroke-width:1px
  classDef gate fill:#fff4e5,stroke:#d98300,stroke-width:2px
  classDef drop fill:#fdecea,stroke:#d93025,stroke-width:1px,stroke-dasharray:4 3
  class STORE,IDX,RATE store
  class AD gate
  class DROP drop
```

Five core rules govern memory:
1. **Zero-turn write cost:** Memory rides inside a trailing `<answer_meta>` block on the hub's final response rather than spending a separate reflection call that times out under load.
2. **Staged exclusively on accepted answers:** Refused drafts, clarifications, and salvaged partials stage zero entries (ratings from completed or partial runs still record).
3. **Silent mechanical admission:** Invalid entries drop silently with content-free telemetry counters—never returning error prompts to the model.
4. **Leads, never facts (`[stance]`):** Branches move and services migrate; a recalled record points to exact files to re-read (`verifyNext`) rather than standing as evidence itself.
5. **The index routes rather than answers (`[stance]`):** Hybrid search shortlists candidate coordinates the same way dynamic tool retrieval does ([§9](#9-context-is-the-budget)), leaving truth verification to fresh `localFetch` or `ghGetFileContent` reads.

### Record schema: model claims paired with runtime coordinates

Each record represents either a **fact** (a typed edge `subject → relation → object`) or a **lesson** (an anchored architectural constraint or pitfall without a binary edge):

| Field | Contents | Populated by |
|:--|:--|:--|
| `recordType` | `fact` (valid typed edge) or `lesson` (everything else) | Derived by runtime |
| `subject` | Primary `{kind, name}` anchor (case-exact, never folded) | Model (validated) |
| `relation`, `object` | Typed edge + target anchor or `{kind: "literal", value, valueRole}` | Model, optional |
| `finding` | Single reusable claim (`≤360` chars) established directly by cited reads | Model |
| `conditions` | Up to 3 runtime qualifiers (`region`, `plan`, `flag`); never dates or commit SHAs | Model, optional |
| `applicability` | Owning `owner/repo` + observation date | Model (`repository`) + runtime (date) |
| `evidenceStatus` | Writer confidence (`verified` or `unresolved`) | Model (strictly checked) |
| `codeSources` | `{repository, path, ref}` extracted directly from cited read arguments (`null` ref if unpinned) | **Runtime** (copied from receipt ledger) |
| `verifyNext` | Batch match-read instruction covering every file in `codeSources` | **Runtime** (generated) |
| `evidenceResultRefs` | 1–4 receipt IDs (`e4`, `w1:e2`) of direct source reads ( plus `contradictedBy` when `unresolved`) | Model cites, **runtime validates** |

Three exclusions are strict: **raw tool bodies** (re-read live instead), **composed final answers** (too coarse to reuse), and **PII / per-request identifiers** (UUIDs, emails, secrets, `requestId`s, customer names—blocked and redacted on both write and read). Having the runtime copy `codeSources` from the ledger eliminates hallucinated commit SHAs.

### Closed enumerations: anchor traits, relations, verdicts, and refusal codes

Free-text tags cannot be validated or aggregated. Every label belongs to a closed enum:

**Trait-driven anchor kinds** (`repo`, `artifact`, `service`, `package`, `path`, `symbol`, `route`, `config`, `table`, `topic`, `permission`, `experiment`, `ticket`, `dashboard`, `indicator`):

| Trait | Anchor kinds carrying trait | Rule driven by trait |
|:--|:--|:--|
| `executable` | `repo`, `artifact`, `service`, `package`, `symbol`, `route` | Legal subject of `reads`, `writes`, `requires_permission`, `gated_by` |
| `repository-bound` | `path`, `symbol`, `route`, `package` | Requires `repository` (`owner/repo`), auto-inferred when all cited reads share one repository |
| `stream` | `table`, `topic` | Legal object of `reads` and `writes` |
| `built_from_repo` | `artifact`, `service`, `package` | Legal subject of `built_from` (`→ repo`) |
| `holds_value` | `experiment`, `symbol`, `config` | Legal subject of `observed_value` (`→ literal` with `configuration`, `experiment_variant`, or `schema_constant`) |
| `documents` | `ticket`, `path`, `dashboard` | Legal subject of `documents` (`→ any anchor`) |
| `scopes_repository` | `repo` | Converted into repository filter on recall instead of matching every record in that repository |

**Eight typed relations:** `built_from`, `reads`, `writes`, `requires_permission`, `gated_by`, `observed_value`, `documents`, and `alias_of` (`same kind → same kind`). Invalid endpoint pairings are **repaired rather than dropped**: reversed `reads`/`writes` flip orientation, and unsupported pairings or contradicted edges convert cleanly into `lesson` records.

**Two writer confidence states:** Only `verified` (cited reads establish the entire claim) and `unresolved` (requires `contradictedBy` read refs naming conflicting sources) pass admission; hedged labels (`supported`, `candidate`) are rejected because uncertain guesses belong only in the ephemeral answer. On recall, confidence renders with a `prior` prefix (`prior verified as of 2026-10-02`).

**Six recall rating verdicts** (submitted in `<answer_meta>` for each `memoryRef` shown during the run):

| Verdict | Score delta | Meaning | Required fields |
|:--|:--|:--|:--|
| `decided` | `+2` | Settled a claim verified by fresh reads in this run | Confirming read `refs` |
| `navigated` | `+1` | Pointed directly to the right repository/file | Short `reason` (`≤200` chars) |
| `unchecked` | `0` | Recalled, not tested before cutoff | Short `reason` |
| `irrelevant` | `0` | Retrieval noise from search; **never penalizes a true record** | None |
| `contradicted` | `-2` | Current source reads refute the stored claim | Refuting read `refs` + `reason` (+ new corrected entry) |
| `unused` | `0` | Shown by recall, omitted from `<answer_meta>` | Recorded automatically by runtime |

**Fourteen content-free monitor codes:** `not_a_list`, `over_limit`, `malformed`, `duplicate`, `sensitive`, `repository_format`, `repository_missing`, `not_verified`, `no_direct_read`, `contradiction_without_read`, `record_invalid`, `unknown_recall`, `rating_without_reads`, `rating_without_reason`.

### Schema-rendered prompts and prompt grammar

Instead of maintaining separate memory prose that drifts from validation code, render the hub's `<answer_meta>` memory instructions directly at build time from the exact validation schema:

```mermaid
flowchart LR
  subgraph STORE["WRITE CONTRACT"]
    SCH["Memory validation schema<br/><i>fields, caps, enum rules</i>"] -->|"rendered at build time"| SP["Hub system prompt (<answer_meta>)<br/><i>inside long-lived cache prefix</i>"]
    SCH -->|"enforced at run end"| ADM{"5-gate admission"}
  end
  subgraph GET["READ CONTRACT"]
    TD["memory_get description & input schema"] --> TS["Cached tool definition"]
    RH["Result header + coverage notes"] --> TR["Tool output (paid only when called)"]
  end
  SP --> HUB(["Hub"])
  TS --> HUB
  TR --> HUB
  HUB -->|"accepted answer + <answer_meta>"| ADM

  classDef agent fill:#e8f0fe,stroke:#3b6fd4,stroke-width:2px
  classDef gate fill:#fff4e5,stroke:#d98300,stroke-width:2px
  classDef runtime fill:#e0f7f5,stroke:#0f8a80,stroke-width:1px
  classDef store fill:#f3f0ff,stroke:#7a5af5,stroke-width:1px
  class HUB agent
  class ADM gate
  class SCH,TD,RH runtime
  class SP,TS,TR store
```

The model performs semantic chunking at write time (**at most 3 entries per answer, 1 claim ≤360 chars each, up to 4 read `refs`**), eliminating arbitrary text-window splitters. Five prompt placements steer recall without repetition:

| Location | Cached? | Responsibility |
|:--|:--|:--|
| 1. Hub routing-map row | Yes (system) | Triggers `memory_get` in the first batch (except PR/commit diffs) and when entering a new owning system |
| 2. Hub evidence rule | Yes (system) | Groups `memory` alongside PR prose, tickets, and search snippets as **leads** requiring authority reads |
| 3. `memory_get` description | Yes (tools) | States the fast path: batch-read all `codeSources` at current revision; forbids rephrasing misses or sending PII |
| 4. `memory_get` input schema | Yes (tools) | Constrains `{query, anchors[<=4], repository, queryKind: code|docs|mixed, memoryRef}`; rejects unknown keys |
| 5. `memory_get` result header | No (on call) | Instructs batch verification of returned `codeSources`, requires rating each `memoryRef`, and appends coverage notes |

Six prompt-engineering patterns make this contract hold in practice:
- **Name transient anti-patterns explicitly:** Ban search gaps, live incident metrics, and weekly rollout states by name in `entries`.
- **Offer the cheaper path:** *"Rate an unchanged recall instead of rewording or re-anchoring it"* prevents paraphrase duplication.
- **State mechanical consequences:** *"Other confidence labels are refused"* stops hedged values.
- **Close empty-search loops:** *"A miss is not absence; never rephrase it"* prevents synonym-spamming retries.
- **Deliver action rules inside the result header:** Paid only on runs where recall returns leads.
- **Reject unknown input keys with repair hints:** Prevents an accidentally misnamed `anchor` parameter from running an unanchored search silently.

`[measured]` Field caps were set from 205 logged runs where `<answer_meta>` averaged ~17% of final output: findings measured 240 chars median / 350 chars p90, rating reasons 115 median / 170 p90, and cited refs ≤3 at p90.

### Five-gate admission, dual-hash versioning, and claim-first indexing

```mermaid
flowchart TB
  IN(["Accepted answer <answer_meta>"]) --> C1{"1. Shape<br/>valid after mechanical repair"}
  C1 -->|ok| C2{"2. Confidence<br/>verified, or unresolved + contradictedBy"}
  C2 -->|ok| C3{"3. Direct-read receipt<br/>exists in hub/worker ledger"}
  C3 -->|ok| C4{"4. Scope<br/>repository-bound anchor names owner/repo"}
  C4 -->|ok| C5{"5. Privacy<br/>zero PII, secrets, UUIDs, requestIds"}
  C5 -->|ok| DER["Runtime copies codeSources, builds verifyNext, stamps date"]
  DER --> ST["Staged in run state → persisted asynchronously after response"]

  C1 & C2 & C3 & C4 & C5 -->|fail| MON["Dropped silently → content-free code to monitor"]

  classDef agent fill:#e8f0fe,stroke:#3b6fd4,stroke-width:2px
  classDef gate fill:#fff4e5,stroke:#d98300,stroke-width:2px
  classDef runtime fill:#e0f7f5,stroke:#0f8a80,stroke-width:1px
  classDef drop fill:#fdecea,stroke:#d93025,stroke-width:1px,stroke-dasharray:4 3
  class IN agent
  class C1,C2,C3,C4,C5 gate
  class DER,ST runtime
  class MON drop
```

Only direct file/record reads in the run ledger satisfy Gate 3—search snippets, worker prose, and prior `memory_get` outputs never qualify, preventing memory from laundering itself into proof.

**Dual-hash identity prevents silent overwrites:**
- **Assertion hash:** `scope + recordType + subject + relation + object + conditions + applicability` (plus normalized punctuation-stripped `finding` for lessons).
- **Version hash:** `assertionHash + finding + evidenceStatus + verifyNext + codeSources`.

```mermaid
flowchart LR
  NEW(["Admitted entry"]) --> A{"Matches existing<br/>assertion hash?"}
  A -->|no| R1["Insert new record"]
  A -->|yes| V{"Matches existing<br/>version hash?"}
  V -->|yes| R2["No-op: preserve existing ratings"]
  V -->|no| R3["Append new version alongside prior;<br/>fresh rating counter"]

  classDef agent fill:#e8f0fe,stroke:#3b6fd4,stroke-width:2px
  classDef gate fill:#fff4e5,stroke:#d98300,stroke-width:2px
  classDef ok fill:#e6f4ea,stroke:#1e8e3e,stroke-width:2px
  classDef store fill:#f3f0ff,stroke:#7a5af5,stroke-width:1px
  class NEW agent
  class A,V gate
  class R2 ok
  class R1,R3 store
```

**Claim-first search projection:** Canonical structured versions project into compact documents for hybrid indexing:

```text
title:  billing-export gated_by export.retry.v2

text:   The export worker retries three times only when export.retry.v2 is enabled; otherwise it fails fast.
        conditions: plan=enterprise
        scope: repository=acme/billing
        observed_on: 2026-10-02
        evidence_status=verified; historical observation; verify current sources
        verify_next=Confirm the finding by a match read of src/export/retry.ts in acme/billing before relying on it.
        code_source: acme/billing src/export/retry.ts (ref=9c1e4ab)
        keywords: billing-export, export.retry.v2
        services: billing-export
        experiments: export.retry.v2
```

Putting the edge in `title:` nails exact identifier lookups, leading `text:` with `finding` keeps embeddings focused on the claim rather than metadata, typed footers (`services:`, `experiments:`) feed lexical filters, and embedding `historical observation; verify current sources` guards raw index consumers.

### Hybrid recall, RRF ranking, and off-path persistence

```mermaid
flowchart LR
  IN["query + anchors + queryKind"] --> P["Primary hybrid query<br/><i>lexical weight: code 3.0 | mixed 1.0 | docs 0.3</i>"]
  IN --> A["Up to 2 anchor-name queries<br/><i>keyword-weighted</i>"]
  IN --> E["Canonical exact anchor lookup<br/><i>+ 1 alias_of hop</i>"]
  P --> F["Reciprocal rank fusion<br/><i>0.65 primary / 0.35 anchors · weight/(60+rank)</i>"]
  A --> F
  E --> F
  F --> S["Post-filter repository scope & tombstones"]
  S --> R["Attach ratings: hide avg ≤ -1.5 (≥2 uses); demote < 0"]
  R --> OUT["Render ≤8 leads + coverage disclaimers"]
  P -.->|"0 hits at 0.7 floor, anchored & non-docs"| WK["1 fallback at 0.4 floor<br/>(keep anchor-matching hits only)"]
  WK -.-> F

  classDef agent fill:#e8f0fe,stroke:#3b6fd4,stroke-width:2px
  classDef gate fill:#fff4e5,stroke:#d98300,stroke-width:2px
  classDef store fill:#f3f0ff,stroke:#7a5af5,stroke-width:1px
  classDef runtime fill:#e0f7f5,stroke:#0f8a80,stroke-width:1px
  classDef ok fill:#e6f4ea,stroke:#1e8e3e,stroke-width:2px
  class IN agent
  class P,A,E store
  class F,S,R runtime
  class WK gate
  class OUT ok
```

Key recall mechanics:
- **Intent-driven lexical weighting:** `code` (`3.0`), `mixed` (`1.0`), `docs` (`0.3`), fused by rank position (`weight / (60 + rank)`) rather than incompatible raw backend scores, capping exact-store hits at half the slots when hybrid search also matches.
- **Strict relevance floor (`0.7`) with one anchored fallback (`0.4`):** Failed backend sub-queries report `coverage is incomplete` and never trigger empty-result retries.
- **Anti-enumeration handles:** `memoryRef` expansion works only for handles already returned in the current run.

Formatted lead returned to the hub:

```text
query: why does billing-export retry three times
1 historical lead(s). One that answers a claim: match-read all its code_sources in one batch
at the requested or current revision; they decide it, research only what stays open.
Rate each in the final answer's memory block.

- memoryRef=3fa9c1d2e07b4a66; fact; prior verified as of 2026-10-02
  service:billing-export gated_by experiment:export.retry.v2
  The export worker retries three times only when export.retry.v2 is enabled; otherwise it fails fast.
  scope: repository=acme/billing
  code_source: acme/billing src/export/retry.ts (ref=9c1e4ab)
  verify_next: Confirm the finding by a match read of src/export/retry.ts in acme/billing before relying on it.
  prior use: rated 1.5 over 2 use(s); last decided: confirmed at retry guard
```

`[measured]` In sampled runs, **16 of 18 answers** submitting a `contradicted` rating simultaneously contributed the updated replacement finding in `entries`. Duplicate job redeliveries deduplicate ratings by run ID.

**Asynchronous persistence and cascading deletion:** An off-path consumer checks an edit/delete fence before committing, writes **canonical store first, search projection second** (with lease-backed retry on index lag while exact lookup already serves the record), tracks conversation **origins** per version, and **tombstones** versions whose last origin is deleted so recalled leads disappear immediately while index cleanup finishes asynchronously.

**Honest limits of pointer memory (`[published]`, `[stance]`):** Similarity stores accumulate superseded values alongside current ones—"port 8000" beside "port 8080" ([arXiv 2606.26511](https://arxiv.org/html/2606.26511))—and classic agent memory ranks by "relevance, recency, and importance" rather than truth ([arXiv 2304.03442](https://arxiv.org/html/2304.03442v2)), while public memory benchmarks face sharp methodology disputes ([Zep](https://www.getzep.com/blog/lies-damn-lies-statistics-is-mem0-really-sota-in-agent-memory/), [Atlan](https://atlan.com/know/zep-vs-mem0/)) and models lack weight consolidation ([Karpathy notes](https://podbrain.app/notes/dwarkesh-patel/andrej-karpathy-were-summoning-ghosts-not-building-animals)).

**Warning:** Gate 3 verifies that a cited read *occurred*, never that its lines semantically prove the text in `finding`. Self-graded ratings decay bad entries conservatively (`≤ -1.5` across `≥2` rated uses), structural hashing leaves paraphrased lessons separate, and in our production snapshot the store held **75 entries across 2,072 sessions**—meaning high-density scale behavior remains untested.

---

## 11. The reflection loops

**Summary:** Run three distinct verification loops at increasing distances from synthesis: worker criterion verdicts mid-run, deterministic provenance and schema checks pre-publish (capped at two retries), and asynchronous critic audits post-publish.

```mermaid
flowchart TB
  subgraph MID["MIDDLE · mid-research · consequential"]
    direction LR
    W(["Worker"]) -->|"verdict per criterion + nextCheck"| HUB(["Hub"])
    HUB -->|"re-plans: delegate nextCheck, steer, or disclose"| W
  end
  subgraph INNER["INNER · pre-publish · deterministic, blocking"]
    direction LR
    DRAFT(["Candidate final message"]) --> FA{"Deterministic answer checks"}
    FA -->|"refuse (at most twice)"| NOTE["Append-only note;<br/>cache prefix intact"]
    NOTE --> DRAFT
    FA -->|"accept"| PUB["Published"]
    FA -->|"3rd failure on finished text"| PUBD["Published with<br/>recorded defect"]
  end
  subgraph OUTER["OUTER · post-publish · asynchronous"]
    direction LR
    CRIT["Post-run critic<br/>reads prompt, answer, telemetry;<br/>zero tool bodies"] --> AUDIT[(Audit findings store)]
    AUDIT -.->|"follow-up hint"| USER([User])
    AUDIT -.->|"engineering review"| ENG([Engineering])
  end
  HUB --> DRAFT
  PUB -.->|"slow (≥2m), heavy (≥30 calls), timed-out + 10% sample"| CRIT
  PUBD -.-> CRIT

  classDef agent fill:#e8f0fe,stroke:#3b6fd4,stroke-width:2px
  classDef gate fill:#fff4e5,stroke:#d98300,stroke-width:2px
  classDef runtime fill:#e0f7f5,stroke:#0f8a80,stroke-width:1px
  classDef store fill:#f3f0ff,stroke:#7a5af5,stroke-width:1px
  classDef ok fill:#e6f4ea,stroke:#1e8e3e,stroke-width:2px
  classDef drop fill:#fdecea,stroke:#d93025,stroke-width:1px,stroke-dasharray:4 3
  classDef io fill:#f6f8fa,stroke:#8b949e
  class W,HUB,DRAFT agent
  class FA gate
  class NOTE,CRIT runtime
  class AUDIT store
  class PUB ok
  class PUBD drop
  class USER,ENG io
  style MID fill:#f5f9ff,stroke:#3b6fd4
  style INNER fill:#fffaf2,stroke:#d98300
  style OUTER fill:#faf8ff,stroke:#7a5af5
```

| Loop | Trigger | Inputs inspected | Destination | Alters current answer? |
|:--|:--|:--|:--|:--|
| **Middle** (worker verdicts) | Every collected worker | Per-criterion verdicts, `{ref, claim}` receipts, `nextCheck` | Hub orchestrator | **Yes**—drives live re-planning |
| **Inner** (answer checks) | Candidate final hub message | Message text, receipt ledger, worker states | Append-only runtime note | **Yes, up to 2 retries**—then publishes with recorded defect |
| **Outer** (post-run critic) | Slow (`≥2 min`), heavy (`≥30` calls), timed-out runs + 10% sample | Request, published answer, run metrics (**no raw tool outputs**) | Audit findings store | **No**—fails open off the response path |

### Deterministic inner-loop checks

Keep blocking checks strictly mechanical—format, worker lifecycle, and receipt provenance:

| Mechanical check | Failure handling |
|:--|:--|
| Empty body, clarification mixed with a tentative answer, or broken envelope fields | Refused unconditionally |
| Invalid JSON, missing required keys, or format mismatch against gate output contract | Refused up to the 2-retry cap |
| Active workers still running while the delegation window remains open | Refused unconditionally (`await` or `cancel` first) |
| Citation lacking a matching ledger read (`repository + path + agreeing ref + line span`), or citing `>120` lines of a `>150`-line file | Refused **once per run** (instructing a batch `localFetch` / `ghGetFileContent`), then annotated inline as unopened |
| Malformed `<answer_meta>` memory block | Block dropped silently; user-facing answer publishes intact |

After two refusals of a non-empty answer, publish on the third attempt with the defect recorded (annotated in Markdown or emitted as a telemetry event for structured JSON) so liveness always wins over infinite retry loops. Automatically append disclosures for unfinished workers, failed dimensions, and unrun deciding checks.

**Warning:** The outer critic is telemetry, not a closed feedback loop—nothing in the runtime consumes its output automatically.

**Verification beats pure self-introspection (`[published]`):** Reacting to external deterministic signals (missing read receipts, schema failures, tool errors) reliably improves accuracy, whereas ungrounded self-correction without external feedback frequently stalls or degrades output ([arXiv 2310.01798](https://arxiv.org/html/2310.01798)), showing task- and model-dependent swings across studies ([arXiv 2303.17651](https://arxiv.org/html/2303.17651), [arXiv 2609.35832](https://arxiv.org/html/2609.35832)). Because LLM judges favor verbose text matching their own style ([LLM judge biases](https://ai-tldr.dev/learn/evaluation-safety/llm-as-judge/llm-judge-biases/)), **promote every recurring critic finding that admits a mechanical test into the inner loop**, while curating reusable action procedures into versioned skills ([Voyager](https://arxiv.org/html/2305.16291), [Agent Workflow Memory](https://huggingface.co/papers/2409.07429)).

---

## 12. The improvement loop

**Summary:** Keep prompt, preset, and routing changes human-gated offline, triangulating across eight orthogonal instruments because any single metric or LLM judge misleads on its own (see [`octocode-agentic`](../skills/octocode-agentic/SKILL.md)).

| Offline instrument | Data source | Regression caught |
|:--|:--|:--|
| **Run-log telemetry** | Structured turn & batch events | Latency spikes, narrow batching, orientation churn, schema refusals |
| **Prompt-cache analyzer** | Per-turn provider usage events | Prefix invalidation and TTL misses broken down by role and lane |
| **Replay benchmark** | Fixed golden question suite | Factual accuracy, line-citation provenance, completeness, forbidden-tool violations (3× judge median) |
| **Memory rollout gate** | Labeled recall/admission captures | Precision, refusal-code spikes, and rating shifts |
| **Context regression budgets** | Assembled `owned` + `bound` char counts | Unintended prompt bloat or upstream MCP schema expansion |
| **Production fleet audit** | Full historical run ledger | Real-world lane routing, cost distribution, and degraded-exit rates |
| **Wire-byte invariants** | Captured outbound HTTP requests | Tool-order drift, missing pagination cursors, leaked intent keys |
| **Cold agent interviews** | Single assembled role context + fast model | Scripted "what tool call comes next?" check before running expensive end-to-end evals |

`[measured]` In cold agent interviews ([`octocode-agentic`](../skills/octocode-agentic/SKILL.md)), roughly **1 in 3 flagged defects** turned out to be the interviewer model misreading valid instructions—always verify flagged claims against source before editing prompts or server contracts, and re-run only failed scenarios.

Emit explicit telemetry events for every quiet fallback (dropped memory items, annotated citations, reserve-window cutoffs), tagging turn, batch, and role-level spend.

Five measurement traps observed in production (`[measured]`):
1. **Single-run evals are noise:** One deterministic question run three times on identical code passed twice and failed once; require multi-run intervals or pairwise comparisons.
2. **Rubric edits break time series:** Three critic prompt updates over six weeks dropped reported "strength share" from **45.3% to 9.7%** while findings per run nearly doubled—a stricter rubric masquerading as a system regression. Version rubrics and re-score baselines.
3. **Sampled critiques skew toward long successes:** The 30.6% of runs sampled by duration/call thresholds contained **zero hard failures**, 2× the tool calls, and 3× the answer length of typical traffic.
4. **Critics echo their own prompts:** Adding "check unrun deciding checks" to the critic rubric immediately made it the #1 reported theme.
5. **User thumbs are sparse:** Across 5,115 production runs, users clicked feedback **20 times** (all positive), leaving automated verification to carry quality monitoring.

**Note:** Public papers establish *mechanisms* (context rot, tool shadowing, judge bias) far better than end-to-end *architectures*. Run controlled A/B replays on your own workload—such as testing a lane with `@octocodeai/octocode-graph` enabled versus disabled—whenever an architectural bet matters.

---

## 13. One question, end to end

**Summary:** Trace one realistic two-part question—*"Which services call `billing-service`, and did the retry change ship to production?"*—across Gate, Memory, Octocode Graph, Octocode Code Search, Octocode History, Runtime Observability, and Answer Checks.

```mermaid
sequenceDiagram
  autonumber
  participant U as User
  participant G as Gate
  participant H as Hub
  participant M as Memory
  participant T as Octocode + Domain MCPs
  participant W as Scoped Workers
  U->>G: "Which services call billing-service, and did the retry change ship?"
  G->>H: brief: goal, markdown shape, 2 deciding checks (callers + prod deploy)
  par First parallel hub batch
    H->>M: memory_get(anchors: [service:billing-service])
    M-->>H: lead: billing-client built_from acme/billing + graph coverage lesson
  and
    H->>T: query_graph (inbound callers of billing-service)
    T-->>H: e1: declared callers + LIMIT hint (static edges, not live traffic)
  end
  H->>T: ghGetFileContent (verify recalled lead's codeSources at current HEAD)
  loop Until both deciding checks settle or disclose
    H->>W: spawn code-scout-remote + history-specialist + observability-specialist
    W->>T: ghSearchCode (generated client) · ghSearchHistory + ghGetHistoryItem · deploy logs
    W-->>H: criterion verdicts + validated receipts (w1:e2, w2:e1) + nextCheck
  end
  H->>H: Inner checks verify citations, worker completion, and <answer_meta>
  H-->>U: Published answer with exact file:line@sha citations & scope limits
  H-)M: Async persist: new entries + ratings for recalled leads
```

Step-by-step execution:
1. **Gate shapes the brief:** One fast tool-free call emits the goal, Markdown output contract, and two deciding checks: *(a) complete caller inventory* and *(b) production deployment verification of the retry change*.
2. **Hub runs orientation + memory recall in one parallel batch:** `memory_get` returns a prior lead (`service:billing-service` + `package:@acme/billing-client`) rather than a trusted fact; the hub batches `ghGetFileContent` on the lead's `codeSources` to confirm current state.
3. **`@octocodeai/octocode-graph` (`query_graph`) maps static callers:** Direct inbound edge traversal returns calling repositories and paths under receipt `e1`, paired with a `LIMIT` disclaimer: *static dependency edges do not prove live production traffic*.
4. **`[measured]` `octocode-mcp` (`ghSearchCode`) closes the graph's boundary gap:** Three services depend on the generated `@acme/billing-client` package in `package.json`—one resolves only to an external package node in the graph and two lack graph snapshots. A `code-scout-remote` worker (`OCTOCODE_TOOLS_PRESET=github`) searches `@acme/billing-client` with `ghSearchCode` and confirms call sites with `ghGetFileContent`. One dimension states its boundary; a second dimension closes it.
5. **History moves to `history-specialist`:** Seeing retry logic in `HEAD` (`ghGetFileContent`) proves current source, not when it merged. The code scout returns a `nextCheck` for history; the hub dispatches `history-specialist` (`TOOLS_TO_RUN=ghSearchHistory,ghGetHistoryItem,ghGetFileContent`), which inspects the merge commit SHA with `ghGetHistoryItem` rather than trusting PR discussion comments.
6. **Deployment moves to `observability-specialist`:** A tagged release in GitHub still does not prove live production rollout. The hub queries the observability MCP server for deployment annotations in the production window.
7. **Hub synthesizes with zero tool calls:** Inner checks verify every `file:line@sha` citation against ledger receipts `e1`, `w1:e2`, and `w2:e1`. Had the observability server been unreachable (`capability_unavailable`), the hub still publishes—retaining verified caller and merge-SHA citations while naming production rollout verification as unrun.
8. **Memory compounds off-path:** `<answer_meta>` records the durable structural lesson (*"Static service graph omits consumers importing `@acme/billing-client` without a local graph snapshot; pair `query_graph` with `ghSearchCode` on the client package"*), omits ephemeral deployment status, and rates step 2's recalled lead (`navigated` `+1`).

Four times in eight steps, the architecture refused to stretch an observation past its dimension's proof ceiling: static graph edges are not live traffic, `HEAD` source is not change history, a merged PR is not a release, and a release tag is not a production deploy.

---

## 14. Where this breaks

**Summary:** Eleven structural tradeoffs and failure modes inherent in this design, documented upfront so builders do not rediscover them in production.

1. **Hub serialization and context pressure:** Every cross-lane handoff and anchor routes through one hub whose transcript grows all run; compaction sheds raw bodies at the price of a cold-cache turn. ([§1](#1-the-shape), [§9](#9-context-is-the-budget))
2. **Post-run reflection never fixes the current answer:** Only mid-run worker verdicts and the two-try inner check affect the active response; the post-run critic is asynchronous telemetry. ([§11](#11-the-reflection-loops))
3. **Provenance verification is structural, not semantic:** Inner citation checks and memory Gate 3 confirm that the cited file and line range were *read*, not that those lines logically entail the prose claim. ([§3](#3-the-delegation-contract), [§10](#10-the-memory-loop))
4. **Automated self-grading dominates quality telemetry:** With 20 human ratings across 5,115 runs, offline critiques reflect model-as-judge preferences and shifting rubrics over a biased subset of long runs. ([§12](#12-the-improvement-loop))
5. **Character budgets miss tool-shadowing count:** Auto-rebaselining character ceilings tracks drift rather than quality, while confusable tool count drives routing errors. ([§9](#9-context-is-the-budget))
6. **Hint tags rely on server discipline:** Envelope hints are plain strings validated by contract tests on owned servers rather than protocol-level types. ([§8](#8-how-tools-and-agents-talk))
7. **Superstep batching suffers head-of-line blocking:** One slow read call delays sibling calls in the same model turn. ([§7](#7-batching))
8. **Memory store density and paraphrase fragmentation:** Structural assertion hashes keep differently phrased lessons separate without background consolidation, and our snapshot held only 75 records across 2,072 sessions. ([§10](#10-the-memory-loop))
9. **Upfront breadth estimation is static:** The cheap gate estimates depth before seeing any evidence, with no formal mid-run brief re-estimation. ([§2](#2-why-there-is-a-gate-before-the-hub))
10. **Tuned magic constants require per-workload calibration:** While lane cards, `responseChars` paging, and tool schemas self-configure from data, constants like batch caps, concurrency gates, refusal retries (`2`), RRF weights (`0.65`/`0.35`), relevance floors (`0.7`/`0.4`), and compaction thresholds were hand-tuned on one workload. ([§7](#7-batching), [§10](#10-the-memory-loop), [§11](#11-the-reflection-loops))
11. **Bounded store eviction and branch-relative pointers:** Long investigations can evict early receipts from the LRU store (requiring a fresh read), and unpinned branch reads store drifting branch refs rather than immutable commit SHAs. ([§7](#7-batching), [§10](#10-the-memory-loop))

---

## 15. The transferable rules

**Summary:** Thirty-two implementation rules worth copying into any autonomous research system built on Octocode.

| # | Engineering rule |
|:--|:--|
| | **Shape and delegate** |
| 1 | **Gate before orchestrating:** Use a fast, tool-free model to reject non-research prompts and name 1–3 deciding checks upfront. |
| 2 | **Pin model tier and reasoning effort per role:** Delegate bounded reads to mid-tier models and spend frontier reasoning on hub planning and synthesis. |
| 3 | **Enforce a strict delegation contract:** Require 1 objective + observable criteria in, 1 verdict per criterion + `nextCheck` out, and compute completion status in code. |
| 4 | **Tag every tool result with a receipt (`e1`, `w1:e2`)** and reject citations referencing receipts that agent never received. |
| 5 | **Give the hub five non-blocking lifecycle verbs (`spawn`, `list`, `await`, `message`, `cancel`):** Wake on first finding, steer live workers before canceling, keep at most one specialist per domain lane, and charge zero observation budget for coordination. |
| 6 | **Design every degraded exit:** Preserve held drafts on timeout, assemble unreviewed worker verdicts on crash, persist work ahead of dispatch, and set fail-closed (gate) versus fail-open (critic) per role. |
| 7 | **Close runs in stages:** Transition from open research → soft checkpoint → reserve collection window → one `tool_choice: "none"` synthesis turn disclosing unfinished checks. |
| 8 | **Route all inter-agent communication through typed hub messages:** Start workers from isolated objectives and pass `{ref, claim}` receipts—never raw transcripts or peer-to-peer messages. |
| | **Let tools carry their own truth** |
| 9 | **Organize MCP servers by evidence dimension and proof ceiling,** keeping disclaimers inside server `instructions` rather than agent prompts. |
| 10 | **Preserve four distinct row outcomes (`ok`, `no_data`/`empty`, `error`, `capability_unavailable`):** Never collapse failed or disabled tools into "nothing found". |
| 11 | **Budget workers in turns rather than tool calls** to price reasoning steps and incentivize parallel `queries[]` batching. |
| 12 | **Pair result hints (`NEXT`, `PIVOT`, `VALIDATE`, `LIMIT`, `SOURCE` / Octocode `next.*`) with outbound call intent (`goal`, `reason`),** marking intent required to the model, optional in host validation, and stripped before `octocode-mcp` wire dispatch. |
| 13 | **Enforce explicit trust frames:** Escape external text inside untrusted data delimiters; allow only authored prompts and owned server `instructions` to instruct. |
| 14 | **Repair wrapper slips, clamp oversized batches, and explicitly refuse unknown keys**—never fuzzy-repairing security scopes. |
| 15 | **Enforce security per lane:** Re-check caller permissions inside privileged servers, enforce read-only guards twice, keep credentials out of schemas, and filter tools with `OCTOCODE_TOOLS_PRESET` / `TOOLS_TO_RUN`. |
| 16 | **Emit envelope fields only when informative:** Omit pagination blocks on complete single-page responses (`responseChars`). |
| 17 | **Add missing evidence dimensions (`octocode-graph`, `octocode-browser-tools`, SQL, logs) before over-tuning text search.** |
| 18 | **Place multi-tool sequencing rules once in MCP server `instructions`** rather than duplicating across tool descriptions or lane prompts. |
| 19 | **Page structurally and never truncate:** Pair Octocode's lossless `next` / `rowPart` continuations with a bounded host evidence store keyed by receipt ref. |
| | **Spend context and cache prefixes deliberately** |
| 20 | **Track `owned` (prompt) and `bound` (schema) budgets separately,** pruning unused tools from telemetry and minimizing confusable neighbor tools. |
| 21 | **Never mutate or trim prior turns to steer the model;** append delta runtime notes so prompt caches remain valid. |
| 22 | **Serialize requests in strict volatility order:** Canonical sorted tools → stable system prompt → session tail → first brief → append-only turns, disabling tools with `tool_choice` rather than schema removal. |
| 23 | **Single-flight parallel workers sharing a cold prefix** until the first worker streams token 1, and monitor monotonic cached-token growth per role. |
| 24 | **Compact history to `{tool, arguments, ref}` skeletons,** leaving full payloads addressable in the evidence store. |
| 25 | **Split worker lanes along single-turn co-occurrence boundaries** so domain boundaries align with byte-identical prompt-cache keys. |
| 26 | **Render lane routing cards directly into the `spawn` tool's `capability` enum** and enforce a 1-row-per-lane hub routing map with CI tests. |
| | **Close memory, verification, and evaluation loops honestly** |
| 27 | **Store memory as versioned leads (`codeSources` + `verifyNext`), never facts:** Piggyback writes on accepted answers, copy coordinates from the runtime ledger, and require fresh source reads on recall. |
| 28 | **Let the model chunk findings (`≤3` claims, `≤360` chars) against a schema-rendered prompt** shared verbatim with deterministic admission code. |
| 29 | **Project records claim-first, weight lexical versus vector search by `queryKind`, and fuse with RRF (`weight / (60 + rank)`)**—never treating similarity scores as truth. |
| 30 | **Treat rubric changes as breaking metric migrations:** Version judge prompts and re-score historical baselines before comparing numbers. |
| 31 | **Convert recurring LLM-critic themes into deterministic inner-loop checks** wherever a mechanical test exists. |
| 32 | **Tag architectural claims as `[measured]`, `[published]`, or `[stance]`** so untested preferences never masquerade as proven laws. |

---

## 16. Evidence

**Summary:** External primary papers and engineering reports backing `[published]` statements above, followed by the eleven open `[stance]` hypotheses and the controlled experiments required to settle each one.

### Agent structure and delegation

| Source | Claim supported | Category & date |
|:--|:--|:--|
| [arXiv 2611.12953: controlled architecture evaluation](https://arxiv.org/html/2611.12953v1) | No universal best agent topology; implementation quality outweighs single- versus multi-agent structure | Primary, 2026-11-07 |
| [arXiv 2611.17041: coordination in multi-agent deep research](https://arxiv.org/html/2611.17041) | Delegation isolates long tool traces out of the lead agent's context and helps only when tightly coordinated | Primary, 2026-11-12 |
| [Anthropic: multi-agent research system](https://www.anthropic.com/research/multi-agent-research-system) | Breadth-first investigations gain from parallel workers; token spend explains ~80% of variance | Vendor, 2025-06-13 |
| [Cognition: don't build multi-agents](https://cognition.com/blog/dont-build-multi-agents) | *Counter-case / further reading:* Subagent exploration traces need not pollute main history, yet naive splits lose shared context | Expert, 2025-06-12 |
| [Cognition: multi-agents working](https://cognition.com/blog/multi-agents-working) | Context rot motivation; multi-agent works when writes stay single-threaded and workers contribute read intelligence | Expert, 2026-04-22 |
| [LangChain: how and when to build multi-agent systems](https://www.langchain.com/blog/how-and-when-to-build-multi-agent-systems) | Parallel read delegation succeeds far more reliably than parallel conflicting writes | Vendor, 2025-06-16 |

### Tool surface, context windows, and prompt caching

| Source | Claim supported | Category & date |
|:--|:--|:--|
| [arXiv 2605.24050: skill-library scaling](https://arxiv.org/html/2605.24050v1) | Up to 21% accuracy drop at 202 skills driven by neighbor shadowing rather than raw context length | Primary, 2026-06-23 |
| [arXiv 2606.17519: tool routing at catalog scale](https://arxiv.org/html/2606.17519v1) | Routing F1 drops 16–23 points on under-specified prompts; embedding shortlisting recovers 10–11 points | Primary, 2026-06-16 |
| [Google: Gemini API tool retrieval](https://blog.google/innovation-and-ai/technology/developers-tools/gemini-api-tool-retrieval/) | Binding full schemas everywhere inflates tokens, latency, and tool-selection errors | Vendor, 2026-11-19 |
| [arXiv 2505.10570: long context in tool calling](https://arxiv.org/html/2505.10570) | 7%–91% retrieval degradation as raw tool response payloads grow | Primary, 2025-04-30 |
| [arXiv 2510.10276: lost in the middle](https://arxiv.org/html/2510.10276) | Reasoning accuracy drops when deciding facts sit mid-context | Primary, 2025-10-11 |
| [arXiv 2606.20898: long context versus retrieval](https://arxiv.org/html/2606.20898) | 73.1% against 65.4% correctness at 26× per-query token cost | Primary, 2026-06-17 |
| [arXiv 2501.01880: long context versus RAG by shape](https://arxiv.org/html/2501.01880v1) | *Further reading:* Long context favors contiguous texts; retrieval favors fragmented multi-file evidence | Primary, 2024-12-27 |
| [OpenAI: prompt caching](https://developers.openai.com/api/docs/guides/prompt-caching) | Exact-prefix matching mechanics and discounted cached-input billing | Official docs |
| [Anthropic: prompt caching](https://claude.com/resources/articles/prompt-caching) | Breakpoint hierarchy, TTL tiers, and prefill latency reductions | Vendor, 2024-12-17 |

### Memory, reflection, evaluation, and graph retrieval

| Source | Claim supported | Category & date |
|:--|:--|:--|
| [arXiv 2606.26511: conflicting facts in retrieval](https://arxiv.org/html/2606.26511) | Similarity search surfaces superseded historical values alongside current ones | Primary, 2026-06-25 |
| [arXiv 2304.03442: generative agents](https://arxiv.org/html/2304.03442v2) | Standard agent memory ranks relevance, recency, and importance rather than factual truth | Primary, 2023-08-06 |
| [Zep: on agent memory benchmarks](https://www.getzep.com/blog/lies-damn-lies-statistics-is-mem0-really-sota-in-agent-memory/) | Public benchmark methodology disputes across agent-memory vendors | Vendor critique, 2025-05-06 |
| [Atlan: Zep versus Mem0](https://atlan.com/know/zep-vs-mem0/) | Independent summary of agent-memory benchmark corrections | Review, 2026-04-08 |
| [Letta: memory blocks](https://www.letta.com/blog/memory-blocks/) | *Counter-design:* Self-editing in-context memory blocks rather than source pointers | Vendor, 2025-05-14 |
| [Karpathy interview notes](https://podbrain.app/notes/dwarkesh-patel/andrej-karpathy-were-summoning-ghosts-not-building-animals) | Absence of weight-consolidation equivalents in frozen-weight inference | Secondary notes, 2025-10-25 |
| [arXiv 2310.01798: LLMs cannot self-correct reasoning yet](https://arxiv.org/html/2310.01798) | Ungrounded intrinsic self-correction without external feedback can degrade accuracy | Primary, 2023-10-03 |
| [arXiv 2303.17651: Self-Refine](https://arxiv.org/html/2303.17651) | Single-model iterative refinement gains on select generation tasks | Primary, 2023-05-25 |
| [arXiv 2609.35832: intrinsic self-correction](https://arxiv.org/html/2609.35832) | Task- and model-dependent variance in intrinsic self-correction | Primary, 2026-09-23 |
| [arXiv 2305.16291: Voyager](https://arxiv.org/html/2305.16291) | Curated executable skill libraries compound agent capability across runs | Primary, 2023-10-19 |
| [Agent Workflow Memory](https://huggingface.co/papers/2409.07429) | Reusable induced workflows raise task success and cut step counts | Primary, 2024-09-11 |
| [LLM judge biases](https://ai-tldr.dev/learn/evaluation-safety/llm-as-judge/llm-judge-biases/) | Verbosity and self-distribution bias in LLM-as-judge graders | Secondary review, 2026-06-12 |
| [bardak.ai: GraphRAG versus RAG evidence](https://bardak.ai/posts/graphrag-vs-rag-evidence) | Graph traversal leads on multi-hop structure/summaries; reranked vector RAG matches on single-hop facts | Analysis, 2026-10-29 |
| [TERAG: token-efficient graph construction](https://openresearch.sh/abs/2509.18667) | Token-efficient incremental graph indexing | Primary |

### What nothing settles

Eleven architectural choices in this guide carry `[stance]`: each works reliably in our deployment yet lacks a controlled ablation. Use the paired experiment below if you want to test any of them on your own traffic:

| Open `[stance]` bet | Controlled experiment that settles it |
|:--|:--|
| Hub-and-spoke topology versus peer-to-peer worker messaging | Replay identical multi-hop questions across both topologies; compare factual accuracy against hub latency and total token cost. |
| Capability-level lane prompts versus tool-name-pinned prompts | Maintain two parallel code lanes across one year of MCP upgrades and count broken behaviors. |
| Pointer-style lead memory versus direct answer caching | Mutate underlying repositories after populating both stores; measure stale-claim hallucination rate on follow-up runs. |
| Hybrid index used strictly for routing versus direct RAG answering | Compare citation accuracy when recalled text answers directly versus when `verifyNext` forces fresh `localFetch` / `ghGetFileContent` reads. |
| Claim-first structured projections versus raw chunk embeddings | Benchmark recall@8 on a fixed anchor query set against raw answer chunks and tuned custom embeddings. |
| Context isolation versus raw token spend as delegation's driver | Hold total token budget constant while varying whether worker tool traces enter hub history. |
| Narrow per-lane prefixes versus one wide shared prefix | Measure provider cached-token share and net dollar cost across identical production traffic mixes. |
| Per-lane defect attribution versus unified agent telemetry | Inject synthetic regressions and measure time-to-root-cause under split lanes versus one generalist agent. |
| Keeping single-hop lookups direct on the hub | Replay orientation-heavy questions with direct hub reads enabled versus all reads delegated. |
| Fixed model tier and effort per role versus dynamic per-query routing | Compare accuracy-per-dollar against an adaptive router that escalates worker model tiers per prompt. |
| Compaction trigger threshold placement | Sweep compaction thresholds across citation-heavy runs, plotting citation accuracy against cold-cache re-prefill cost. |

---

[All user guides](README.md) · [MCP setup](OCTOCODE_MCP.md) · [Configuration & presets](CONFIGURATION.md) · [Tool reference](OCTOCODE_TOOLS.md) · [Read tool results](TOOL_DATA_CONTRACT.md) · [Code graph](OCTOCODE_GRAPH.md) · [Classification](OCTOCODE_CLASIFY.md)

