# Orchestrating a research agent on Octocode

A self-contained design note on one working architecture for multi-agent research: a gate, one hub agent, bounded workers, tools that each own one dimension of evidence, and the loops that keep the whole thing honest. Nothing here requires reading another document. Domain names are examples; the mechanics are the point.

The system described here started as **code research**, using [Octocode](https://github.com/bgauryy/octocode)'s search, structure, file-read, history and language-server tools over repositories. Most of this architecture is what happened when that discipline was extended to the other places an answer hides: **stored data** (read-only SQL and table lineage), **documentation** (domain knowledge bases and entry documents), **internal API surfaces** (service registries, call graphs, RPC reflection), and **runtime observation**. Code remains the dimension that explains *why* a system behaves as it does, which is why it anchors the rest. But a code-only researcher answers roughly half the questions people actually ask, and answers the other half with confident inference. Each added dimension is a tool server with its own instructions and its own disclaimer ([§4](#4-every-tool-owns-a-dimension)), not a new agent.

The flow follows Octocode's agentic context practice rather than inventing one. Tools carry their own meaning, so a prompt never restates them. A result is evidence the agent must cite, not background it may paraphrase. A search produces a lead and a read produces proof, and the two are never confused. Absence is a property of the scope that was searched. The next call is chosen from what the last one returned, not from a plan written before any evidence existed. Everything in this note is what those rules imply once the evidence stops being code: the same discipline, applied to servers that know things repositories do not.

> **TL;DR.** A cheap gate turns a message into a researchable brief. A single hub agent plans and is the only one that answers. Everything else is a bounded worker that returns evidence under a contract it cannot dodge: one question in, one verdict per criterion out, every claim tied to a tool result it actually received. Tools are grouped by *what they can prove*, and each one states what it cannot. A new domain arrives as a tool server plus a routing card that renders itself into the delegation tool's schema, so the hub learns the lane exists from its tool schema, and the only prompt change is one routing-map row that a test demands. Agents are split along the boundary the questions follow, which is also the cache key. Three loops run on top: memory (across runs: one claim per record, written on the way out, recalled as a lead to re-read), reflection (within and after a run), improvement (offline, human-gated).
>
> **The honest weakness:** none of the reflection output changes the run that produced it, and the quality signal is almost entirely self-graded.

## The whole system on one page

```mermaid
flowchart LR
  U([User]) --> G{{"Gate<br/><i>cheap model, no tools</i>"}}
  G -->|brief| HUB(["Hub<br/><i>plans, joins, answers</i>"])
  HUB <--> TOOLS["Tool servers<br/><i>one dimension each</i>"]
  HUB <--> W["Workers<br/><i>scoped, bounded, parallel</i>"]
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

Solid edges carry the answer. Dashed edges are the loops: everything that makes the *next* run better and nothing that blocks this one.

**One colour key for every diagram in this note:**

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

The blue-versus-teal split is the one to watch: it shows, step by step, where a model's judgment is trusted and where deterministic code takes over.

## How this note states its evidence

This note asks every tool in the system to state what it cannot prove, so it does the same for itself. Where a claim carries weight and its status could be mistaken, it carries one of three tags:

| Tag | Means | How to treat it |
|:--|:--|:--|
| `[measured]` | A measurement from the production system described here, roughly 5,000 runs. | Trust the direction; our scale is not yours. Reproducible by us only. |
| `[published]` | Supported by external work, every source listed in [§16](#16-evidence). | Read the source. Several are weaker than the sentence they back. |
| `[stance]` | A design choice that works for us, measured by neither us nor the literature. | Argue with it freely. |

Untagged text describes how the system is built, which needs no evidence beyond the code. The tags matter because the three categories are not interchangeable, and a design note that blurs them is how an untested preference becomes folklore. Several of this architecture's most-repeated ideas turn out to be `[stance]`; they are named in [§16](#16-evidence).

---

## Contents

Three reading paths. **Skim:** the TL;DR of each section. **Building one:** Parts I–III, then §13 and §15. **Auditing one:** §14 and §16 first.

| | Section | The question it answers |
|:--|:--|:--|
| | **Part I. Structure** | *Who does what, and under what contract* |
| 0 | [Vocabulary](#0-vocabulary) | Eleven terms the rest of the note assumes |
| 1 | [The shape](#1-the-shape) | Why one hub and no peer-to-peer, when to offload, which model each role gets, and the orchestration loop: five verbs, fan-out, steering, staged shutdown |
| 2 | [The gate](#2-why-there-is-a-gate-before-the-hub) | Why a cheap model sees the request first |
| 3 | [The delegation contract](#3-the-delegation-contract) | What a worker is given, what it must return, and how a new domain is added |
| | **Part II. Evidence and tools** | *Where truth comes from, and how it is read* |
| 4 | [Every tool owns a dimension](#4-every-tool-owns-a-dimension) | How to group servers, why each states what it cannot prove, and how a run degrades when one goes dark |
| 5 | [Reading code is its own discipline](#5-reading-code-is-its-own-discipline) | How to drive a code-research toolset so its results are evidence |
| 6 | [Workflows between tools](#6-workflows-between-tools) | How a question chains across dimensions without over-concluding |
| 7 | [Batching](#7-batching) | Three levels of it, all buying attention rather than wall-clock time |
| 8 | [How tools and agents talk](#8-how-tools-and-agents-talk) | Tool to agent: standing instructions, per-result hints, per-call intent. Agent to agent: typed messages through the hub. Runtime and user to agent: appended notes and mid-run steers |
| | **Part III. Cost** | *The resource that actually binds* |
| 9 | [Context is the budget](#9-context-is-the-budget) | Two halves, cache management (layout, lifetimes, invariants, cold starts, health check), compaction, and why domain separation sets cost and accuracy at once |
| | **Part IV. The three loops** | *What gets better, and on what timescale* |
| 10 | [The memory loop](#10-the-memory-loop) | Across runs: what is stored, the labels, the store and get prompts, admission, what is indexed, how recall searches, and why memory stores leads and never facts |
| 11 | [The reflection loops](#11-the-reflection-loops) | Within and after a run, and which one actually has teeth |
| 12 | [The improvement loop](#12-the-improvement-loop) | Offline and human-gated: eight instruments, none trusted alone |
| | **Part V. Honesty** | *What to distrust, copy, and check* |
| 13 | [One question, end to end](#13-one-question-end-to-end) | The research flow: every mechanism in the order one real question touches them, from recall to the memory it leaves behind |
| 14 | [Where this breaks](#14-where-this-breaks) | Eleven known weaknesses, stated so they need not be rediscovered |
| 15 | [The transferable rules](#15-the-transferable-rules) | Thirty-two rules worth copying into a different system |
| 16 | [Evidence](#16-evidence) | Every external source, what it supports, and what nothing supports |

---

## 0. Vocabulary

Eleven terms carry the whole note.

| Term | Meaning here |
|:--|:--|
| **Hub** | The one agent that plans, delegates, and writes the answer. Nothing else talks to the user. |
| **Worker** | A delegated agent with a scoped tool subset, one objective, and a turn budget. Also called a specialist or a scout. |
| **Lane** | One worker configuration: a routing card saying when to send work here, the servers and tools it binds, and its turn default. A lane is data, not code, and the unit at which routing, budgets and quality regressions are attributed. |
| **Tool server** | A process exposing a set of tools over a standard protocol, with its own instructions and result schemas. (Here: Model Context Protocol servers. Any equivalent works.) |
| **Turn** | One model step. A turn may issue many tool calls in parallel; budgets count turns, not calls. |
| **Evidence ref** | A short run-local receipt (`e1`, `e2`, …) prefixed to every tool result, used to tie a claim to the call that produced it. |
| **Deciding check** | A specific lookup whose outcome would change the answer. Named before research starts and tracked until run or disclosed. |
| **Success criterion** | A delegated done-condition, settled by one source result. A worker returns one verdict per criterion. |
| **Brief** | The structured output of the gate: goal, context, depth, output shape, workflow, deciding checks. |
| **Anchor** | A typed, exact name for something that exists in a system: a `{kind, name}` pair such as a repository, service, table or symbol. Memory records are keyed and searched by anchors. |
| **Lead** | A pointer to where the truth can be read, with no standing as evidence: a search hit, a document's claim, a recalled memory. A lead is settled only by a read of its source. |

---

## 1. The shape

> **TL;DR.** A hub-and-spoke mesh, deliberately. Workers never talk to each other, never answer the user, and never delegate. The hub orchestrates with five verbs (spawn, list, await, message, cancel): it fans out, reacts to the first finding, steers a drifting worker instead of restarting it, and closes the run in stages.

Three agent kinds, one engine:

| Kind | Started by | Gets | Returns | Budget |
|:--|:--|:--|:--|:--|
| Gate | every turn | the request | reject, or a brief | one call, no tools |
| Hub | an admitted turn | brief, cached prompt, full tool set | the answer | a run-wide call ceiling |
| Worker | the hub | one objective, success criteria, a scoped tool subset | one structured completion | tool *turns*, not calls |

Every worker runs the same loop with the same prompt skeleton, so the hub reads every result the same way. The variation between a code scout and a billing specialist is its tool binding and one lane-specific block, not a bespoke agent. Adding a specialist is a data change: a routing card, a tool scope, a turn default.

```mermaid
flowchart TB
  U([User]) --> G
  subgraph PATH["On the response path"]
    G{{"GATE<br/>mid-tier model · no tools · one call"}}
    H(["HUB<br/>strongest model · direct tools + lifecycle verbs<br/>the only agent that answers"])
    subgraph WK["WORKERS: same loop, same prompt skeleton, mid-tier model by default"]
      SC(["Scouts<br/>generic code tools<br/>many at once, one per question"])
      SP(["Specialists<br/>one lane's tool server<br/>one per lane per run"])
    end
  end
  subgraph RT["Runtime roles: invoked by code, never chosen by the hub"]
    CO["Compactor<br/>when context fills"]
    ME["Mechanical helpers<br/>cheapest model · fetch, extract"]
    CR["Critic<br/>after publishing"]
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

**When to offload at all.** The honest rule is narrower than "delegate complex things". Delegate when the *reading* is large and the *answer* is small. A worker that reads a hundred pages to return four cited lines earns its overhead; one that reads four lines to return four lines does not. Published work describes the same mechanism, delegation that "keeps long tool traces out of the main agent's context", but conditions it sharply: it "helps only when task allocation and subtask execution are coordinated", and poor coordination produces "redundant research, misleading subagent reports, or a long subagent branch that delays the investigation" ([arXiv 2611.17041](https://arxiv.org/html/2611.17041)). `[stance]` That isolation rather than raw token volume is the *main* mechanism is our reading. Nothing published separates the two.

**Why hub-and-spoke rather than a free mesh.** `[stance]` Worker-to-worker messaging would make the evidence graph unobservable and the cost unbounded: each hop can spawn, each spawn can spawn. Routing everything through one agent keeps a single place that holds the claim set, a single evidence ledger, and a single budget. The price is a real bottleneck: the hub serializes every handoff and every anchor it forwards, and it is the only agent whose context grows without limit. That trade is the central architectural bet of this design.

**What the published evidence actually supports.** `[published]` Less than architecture diagrams suggest. A controlled evaluation across enterprise-style procedures found "no universal best architecture", that the right choice is procedure-dependent, and that "implementation quality outweighs the single- versus multi-agent choice". A plausible multi-agent build lost to a single agent, and only a targeted redesign beat the baseline ([arXiv 2611.12953](https://arxiv.org/html/2611.12953v1)). Anthropic reports its multi-agent research system excels at "breadth-first queries that involve pursuing multiple independent directions simultaneously", but also that "token usage by itself explains 80% of the variance", so part of what multi-agent buys is simply the budget to spend more ([Anthropic](https://www.anthropic.com/research/multi-agent-research-system)). The direction of travel in practice is to split on *reads*, not writes: conflicting write actions "typically produce far worse outcomes than conflicting read actions" ([LangChain](https://www.langchain.com/blog/how-and-when-to-build-multi-agent-systems)), and Cognition's position is that multi-agent works "when writes stay single-threaded and the additional agents contribute intelligence rather than actions" ([Cognition](https://cognition.com/blog/multi-agents-working)). This architecture delegates reads only, which is the configuration the evidence likes. But treat the structure as second-order and spend the attention on the contract in [§3](#3-the-delegation-contract).

**The answer is not a tool.** The hub signals completion by emitting a message with no tool call. There is no `submit_answer` function. This removes a whole class of failure where the model calls the answer tool as an exploratory action, and it makes "the model stopped calling tools" and "the model is done" the same event.

### Model and effort are set per role

`[stance]` One model per role, fixed, with no cross-vendor fallback at runtime; the diagram above shows the tiers. Capability follows the cost of being wrong: the hub plans, routes and writes the only text a user reads, a worker is already bounded by a contract and a turn budget, and a mechanical role decides nothing. The tier is a per-lane setting, not a law: a lane whose reading is itself hard, such as reconstructing intent from change history, can be given the stronger model.

Reasoning effort is the second dial, and it belongs to the role rather than the request. A hub turn choosing the next hop is worth thinking time; a worker turn reading a known file is not. Where a provider refuses a setting, the adapter sends the nearest legal one instead of failing the turn, because a model choice should never be a source of run failure.

Offloading and model choice are the same decision made twice. Send the work to the cheapest agent whose contract still proves the claim, then spend what that saves where a wrong choice is expensive.

### The orchestration loop

Delegation is usually drawn as one arrow: spawn, then a result. What makes a hub an orchestrator is everything between those two events. The hub holds five lifecycle verbs, and no other agent holds any of them:

| Verb | Does | The rule that makes it smart |
|:--|:--|:--|
| **spawn** | starts a worker on one objective | Acceptance is not completion. The call returns an id at once, and the hub keeps working. |
| **list** | shows every worker and its state | Free, so the hub never has to remember what it started. |
| **await** | waits for workers | Returns at the *first* finding by default, and joins all only when asked. The wait is bounded, and a worker still running comes back with its progress rather than nothing. |
| **message** | sends a running or finished worker a delta or a new objective | Reuses the worker's context instead of paying for a fresh one. |
| **cancel** | stops a branch | Requires a reason: why this branch no longer earns its cost. A cancelled worker can still be restarted by a message. |

```mermaid
stateDiagram-v2
  [*] --> running: spawn, returns an id at once
  running --> running: message, a delta
  running --> finished: completion parsed, status derived
  running --> failed: error or budget exhausted
  running --> cancelled: cancel with a reason
  cancelled --> running: message restarts it
  finished --> running: message, new objective in the same context
  failed --> running: message restarts it
  finished --> [*]: collected, receipts join the hub ledger
  cancelled --> [*]

  classDef live fill:#e8f0fe,stroke:#3b6fd4,stroke-width:2px
  classDef good fill:#e6f4ea,stroke:#1e8e3e,stroke-width:2px
  classDef bad fill:#fdecea,stroke:#d93025
  class running live
  class finished good
  class failed,cancelled bad
```

One run, orchestrated. Each coloured band is one decision:

```mermaid
sequenceDiagram
  participant H as Hub
  participant A as Worker A
  participant B as Worker B
  participant T as Direct tools
  rect rgb(232,240,254)
    Note over H,T: 1 · Fan out in one turn, and keep reading
    H-)A: spawn: objective A
    H-)B: spawn: objective B
    H->>T: its own direct reads
  end
  rect rgb(230,244,234)
    Note over H,B: 2 · Wait for the first finding, not the join
    H->>A: await
    A-->>H: completion: verdicts + receipts
    B-->>H: still running: 7 calls, digest of the last ones
  end
  rect rgb(255,244,229)
    Note over H,B: 3 · Steer, do not restart
    H-)B: message: narrow to the repository A found
    B-->>H: completion
  end
  rect rgb(243,240,255)
    Note over H,A: 4 · Reuse the worker that holds the context
    H-)A: message: one follow-up objective
    A-->>H: completion
  end
```

| Decision | Why |
|:--|:--|
| **Fan out, keep reading** | A hub that spawns and blocks has made a parallel system serial. |
| **First finding, not the join** | The first result often changes what the others should be doing. |
| **Steer before cancelling** | Progress shows drift early, and the worker's context already holds what it read. |
| **One specialist per lane per run** | A second spawn is refused and names the existing worker, so follow-ups reuse its context and its cached prefix. Scouts are the exception: several at once, one per question. A failed or cancelled worker frees its lane. |
| **Coordination is free, observation is charged** | The five verbs cost no evidence budget, so an agent near its limit keeps coordinating. Fan-out is bounded separately, by a per-run spawn budget and a cap on specialists in flight. At the ceiling, and inside the reserve, spawn and message close with the reads; await, list, cancel and the result reader stay open so work in flight can be collected. |

**A run closes in stages, not at a cliff:**

```mermaid
flowchart LR
  P1(["Open<br/>reads, spawns, messages"]) --> P2{"Soft checkpoint<br/>is the core claim settled?"}
  P2 -->|"no: keep researching"| P3["Reserve<br/>no new reads or spawns;<br/>await, list, cancel still run"]
  P2 -->|"yes"| P5
  P3 --> P4["One tools-off turn"]
  P4 --> P5(["Answer<br/>unfinished work is named in it"])

  classDef agent fill:#e8f0fe,stroke:#3b6fd4,stroke-width:2px
  classDef gate fill:#fff4e5,stroke:#d98300,stroke-width:2px
  classDef runtime fill:#e0f7f5,stroke:#0f8a80,stroke-width:1px
  classDef ok fill:#e6f4ea,stroke:#1e8e3e,stroke-width:2px
  class P1 agent
  class P2 gate
  class P3,P4 runtime
  class P5 ok
```

A whole-run retry inherits the remaining time, never a fresh deadline. And every worker's objective states its turn budget, the current time and when the delegation window closes: a worker that knows it has two turns left writes its verdicts, and one that does not spends them searching.

### Surviving failure

A long run fails in the middle more often than at the start, so every exit is designed, and none of them discards evidence already paid for:

| The run ends because | What the user gets | Model call needed |
|:--|:--|:--|
| The answer is accepted | the answer | yes |
| An answer keeps being refused | the refused answer, with what it was refused for recorded | no |
| The deadline cuts a rewrite | the last refused answer, kept as a **held draft** | no |
| A transient error or a loop limit, with no draft | a **partial** result: each worker's verdicts, open checks and cites, marked unreviewed | no |
| Nothing was observed at all | the error | no |

A partial or salvaged result stores no memory ([§10](#10-the-memory-loop)): what the hub never reviewed is not remembered.

Three policies sit under that table:

- **One retry layer, with two clocks per attempt.** Retries live in one place, not in the SDK and the runtime both. Each model attempt has an idle timeout that every streamed token refreshes and a hard cap for a response that trickles forever. A timed-out attempt is retried once; other transient faults follow a backoff that honors the provider's retry-after.
- **Each role declares how it fails.** The gate fails *closed*: an unavailable gate fails the turn rather than letting an unshaped request through. The critic fails *open*: it can never delay or block an answer. Deciding this per role beats a global policy.
- **Record before dispatch.** An accepted request or mid-run message is written durably before it is acknowledged, and it runs under a renewable lease. A recovery job re-dispatches orphaned work, a redelivered command never restarts a finished or cancelled run, and a failed delivery retries from the saved result instead of re-running the model. Turns of one conversation are keyed to run in order; memory writes are keyed separately so they never hold up the next turn.

**What the hub keeps for itself.** `[stance]` Not everything is delegated. Cheap, high-frequency lookups, such as resolving an identifier, one graph hop or one file read, stay as direct tools, because a worker's overhead is a prompt, a schema set and a round trip. The dividing line is the offloading rule above: large reading with a small answer goes out; a small read stays in.

---

## 2. Why there is a gate before the hub

> **TL;DR.** The expensive agent should never see an un-shaped request. The gate is a cheap model that converts a message into a *researchable question* or refuses.

A gate call costs one small-model turn. A hub turn costs a large model with the full tool surface and a long cached prefix. Putting the guardrails, the output-format decision and the breadth estimate in the cheap call means a greeting, a prompt-injection attempt, or "from now on answer only in French" never reaches the expensive loop at all.

What the gate emits matters more than what it blocks:

- **A goal and context**, so the hub starts from a restated question rather than raw user prose.
- **A depth**, a first guess at breadth, not a call quota.
- **An output type and shape**, decided before research rather than negotiated after it.
- **A workflow**, selecting a procedure cookbook injected as a user turn so it survives context compaction.
- **Deciding checks**, up to three hops the answer *cannot be decided without*.

That last field is the general lesson about questions: **a research system should name, before it starts, the checks that would change the answer.** Everything downstream reuses the idea under different names: a worker's success criteria, a worker's returned next check, the post-run critic's "unrun deciding check" finding. One concept, enforced at four places.

The gate deliberately does *not* ask clarifying questions; the hub does, after it has seen the tool surface and tried. "What did you mean?" is cheap to ask and expensive to ask wrongly: most ambiguous requests resolve themselves once one lookup lands. When the hub does ask, the clarification stands alone: it is refused if it also carries an answer, it suggests the query it would run next, and it stores no memory.

---

## 3. The delegation contract

> **TL;DR.** You cannot delegate a topic. You can only delegate a question with observable done-conditions, and you get back a verdict per condition plus what is still missing.

```mermaid
flowchart LR
  R[Hub] -->|"objective + 1..4 success criteria"| H[Worker loop]
  H -->|"tool turns; each result prefixed with an evidence ref"| T[Scoped tools]
  H -->|"one verdict per criterion + evidence entries"| P["Parser: refs checked against refs the worker actually saw"]
  P -->|"status derived, not self-declared"| R
  R -.->|"message: new delta or new objective"| H

  classDef agent fill:#e8f0fe,stroke:#3b6fd4,stroke-width:2px
  classDef gate fill:#fff4e5,stroke:#d98300,stroke-width:2px
  classDef store fill:#f3f0ff,stroke:#7a5af5,stroke-width:1px
  classDef runtime fill:#e0f7f5,stroke:#0f8a80,stroke-width:1px
  classDef ok fill:#e6f4ea,stroke:#1e8e3e,stroke-width:2px
  classDef io fill:#f6f8fa,stroke:#8b949e
  class R,H agent
  class P gate
  class T runtime
```

The spawn schema forces three things and refuses without them: **one bounded objective**, **at least one source-verifiable success criterion**, and a **capability** chosen from a rendered routing card. Cancelling a worker additionally requires a stated reason: why this branch no longer earns its latency and cost.

The completion is equally constrained. The worker writes one verdict per criterion from a fixed scale (`verified`, `supported`, `candidate`, `unresolved`, `ruled out`) with an answer and a qualification, plus evidence entries that each name which criteria they decide. Two details carry most of the value:

1. **The status is derived, not declared.** The runtime computes the lane outcome (`answered`, `partial`, `needs_lane`, `unresolved`) from the verdicts and from whether a next check is present. A worker cannot report success by asserting it. `answered` requires evidence, no outstanding next check, and every criterion settled, where "settled" means `verified` or `ruled out` only.
2. **Evidence refs are validated against what the worker observed.** Each tool result is prefixed with a run-local ref; the parser rejects any citation to a ref that worker never received. On collection, the worker's receipts are promoted into the hub's ledger under a namespaced key, so the hub can cite a worker's read without re-reading it, and a later memory entry can cite it too.

The clean part of the design is the failure path. A worker that hits a question it is not equipped for does not guess and does not escalate sideways. It returns a next check naming the missing evidence and its owner, the hub routes it, and the runtime tracks the handover until the hub resolves it. An open one is put in front of the hub as a note while delegation is still possible, and if it is never run, the published answer names it as not checked.

### Adding a lane as data

The contract above is what makes the system extensible, and extensibility is the point: a research agent for a large organization is never finished, because every domain team has evidence nobody else can reach. So a new domain arrives as two artifacts and one routing row, with no prompt rewrite:

1. **A custom tool server.** The domain's own evidence, exposed over the standard protocol with its own instructions, schemas, disclaimers and hints. The team that owns the data owns the server, which is the only arrangement that survives: they are the only ones who know what their data cannot prove.
2. **A custom agent definition.** A routing card declaring the lane: what it is for, the identifiers it accepts, what it returns, and which servers and tools it binds.

```mermaid
flowchart LR
  DEF["Custom agent definition:<br/>routing summary, entry anchors,<br/>tool scope, turn budget"] --> REG[Capability registry]
  SRV["Custom tool server:<br/>instructions, schemas, hints"] --> REG
  REG -->|"renders one card per lane"| DESC["The delegation tool's own description"]
  DESC --> HUB[Hub reads it as a routing choice]
  HUB -->|"capability = this lane"| W[Worker runs with that scope]

  classDef agent fill:#e8f0fe,stroke:#3b6fd4,stroke-width:2px
  classDef gate fill:#fff4e5,stroke:#d98300,stroke-width:2px
  classDef store fill:#f3f0ff,stroke:#7a5af5,stroke-width:1px
  classDef runtime fill:#e0f7f5,stroke:#0f8a80,stroke-width:1px
  classDef ok fill:#e6f4ea,stroke:#1e8e3e,stroke-width:2px
  classDef io fill:#f6f8fa,stroke:#8b949e
  class HUB,W agent
  class REG,DESC runtime
  class DEF,SRV io
```

**The mechanism worth copying: every registered lane renders itself into the description of the delegation tool.** The spawn tool's `capability` parameter is an enumeration whose documentation *is* the concatenated routing cards, so the set of specialists reaches the model the way any other tool schema does: at bind time, inside the cached prefix. The hub learns a lane exists because its tool schema grew a value.

The hub's prompt carries one thing about lanes, and deliberately little: a one-screen **routing map** with a row per tool and per lane, holding only *trigger → first call → next hop*. How to call a tool, its limits and its proof rules stay with the tool, its server and its card. A test fails when a bound tool or registered lane has no row, so the map cannot silently fall behind the schema.

Two rules keep this from degenerating as lanes accumulate:

- **A lane never restates its server's usage.** The card says *when to route here*; the server says *how to use its tools*. A card that explains the tools duplicates text that drifts on the next server release.
- **A routing card must be distinguishable, not just accurate.** This is where lanes actually fail, and the external evidence in [§9](#9-context-is-the-budget) says why: as a catalog grows, the dominant error is choosing a plausible neighbour, not missing the entry. Two lanes whose cards could both plausibly answer the same question are a design bug in the *split*, not in the prose.

**A lane is also a security boundary.** A domain server usually reaches data the asking user may not be entitled to, so four rules travel with every lane:

- **The runtime signs calls with its own identity, and that authorizes nobody.** A server whose reach exceeds the caller's re-checks the *original caller's* permission on every call.
- **Guards live in the server, twice.** Read-only and forbidden-scope rules are enforced in the tool handler and again in the client beneath it, and a privacy filter is applied automatically rather than requested. A security-relevant argument is never fuzzy-repaired.
- **Credentials never pass through the model.** No tool input takes one. A lane whose credentials are missing is dropped before the hub sees it, with an alert, so the hub is never offered a capability that cannot run.
- **The grant is the tool list.** A lane's tool filter must equal the names its server exports, checked by a test, and a lane may not register a name that collides with the hub's control verbs.

---

## 4. Every tool owns a dimension

> **TL;DR.** Group servers by the kind of truth they can establish, not by vendor. Then make each one state what it *cannot* prove.

A research system fails most often not by missing data but by over-reading data it has. A registry record proves ownership, not that the service is running. A deploy annotation proves a change, not a cause. A paid invoice proves a charge, not a delivery. A config flag proves intent, not exposure.

So each server is defined by a dimension and a disclaimer:

| Dimension | Establishes | Does **not** establish | |
|:--|:--|:--|:--|
| Source code | what the code says at a given revision | that it is deployed or reached | *engine* |
| History | when and by whom something changed | that a release shipped or was adopted | *engine* |
| Topology / graph | who calls whom, who produces and consumes | volume, health, or latency | added |
| Runtime observability | what was observed in a window | cause, or anything outside the window | added |
| Stored data | the rows that exist | why they were written | added |
| Configuration / rollout | allocation and status | exposure to any specific user | added |
| Records and tickets | what a system of record holds | that the record is correct | added |
| Documentation | what a domain *says* about itself | that the code still does it | added |

**The first two rows are the engine; the rest were added to it.** Source code and history come from a general code-research toolset: repository search, structure listing, exact file reads, commit and pull-request history, and language-server semantics for identity and references. It is deliberately a *generic* client: it knows nothing about this organization, so it works on any repository, public or private, and the same tools that answer "who calls this" in our code answer it in an upstream dependency. Every other row was added because code could not settle a question code was being asked to settle. The architecture's recurring lesson is that **adding a dimension beats making the code-search smarter**. Most wrong answers came from a code-only researcher inferring runtime behavior from source, not from it failing to find the source.

These disclaimers are not prompt prose in the agent. They live in **the server's own instructions and tool descriptions**, because the server is the only component that knows them and the only one that changes when they change. A lane prompt restating them drifts on the next server upgrade. A server describes itself; a lane prompt holds only the lane's method.

The same principle sets the *status vocabulary* every tool result carries:

| Status | Means | Never means |
|:--|:--|:--|
| `ok` | observed | that the observation is complete |
| `no_data` | ran, matched nothing *in its scope* | "healthy", or "zero" |
| `error` | the call failed; this evidence is unknown | absent |
| `capability_unavailable` | nothing was queried at all | that there was nothing to find |

Collapsing those four into "empty" is how a research agent learns to claim absence it never measured. The same discipline applies to paging: a partial or capped page never proves complete coverage, so the envelope reports what it returned against what exists.

**What happens when a dimension goes dark.** `capability_unavailable` is not an error path bolted on for operators; it is how the system degrades, and it is worth designing before you need it. A server that is down, a credential that is missing and a capability a deployment never enabled all produce the same thing: a dimension that returns no evidence and says so. The run continues. The hub loses a route rather than the question, and it has three legitimate moves: reach the claim through another dimension, hand the check to a lane that can still run it, or publish with the gap disclosed and the deciding check named as unrun. What it must never do is treat the silence as a finding. That is why the status is distinct from `no_data`: one dimension went dark, the other looked and saw nothing, and only the second is evidence about the world.

**On the graph dimension specifically.** `[measured]` A structured graph of who-calls-what is the dimension that most often replaces a pile of guessed text searches, and our own A/B is the strongest evidence we have for it: one representative cross-boundary question cost $0.41 with the graph bound and $1.53 without. The public evidence is thinner than the enthusiasm around it: the available comparisons trace largely to a single analysis finding that graph methods lead on reasoning and summary questions while "vector RAG with a reranker" matches or beats them on plain facts ([bardak.ai](https://bardak.ai/posts/graphrag-vs-rag-evidence)), with construction cost the usual objection and incremental or token-efficient extraction the usual answer ([TERAG](https://openresearch.sh/abs/2509.18667)). Build the graph for the questions text search answers badly, such as crossing boundaries, enumerating consumers and blast radius, not as a general replacement for reading.

---

## 5. Reading code is its own discipline

> **TL;DR.** Binding a code-research toolset is not the same as knowing how to read with it. Six rules separate evidence from a plausible search result, and they belong in the code lanes' prompts.

A code-research toolset is not self-driving. Bind it and you get a searcher that invents absence, cites snippets it never opened, and believes pull-request prose. These rules are method, so they live in the code lanes' prompts.

- **Stages are a shape, not a checklist.** Frame, classify, search, read the exact span, prove, decide. An anchor you already hold skips straight to the read. Say which stages you skipped.
- **Match the evidence to the claim.** Text proves values, structure proves layout, an exact read proves bytes, AST shape proves syntax, language-server semantics prove identity, a graph proves edges. A name match is not a reference to a symbol. Confirm a deciding graph or AST edge against a read.
- **Empty is a property of the scope.** It means absent in what was searched. Caps, partial pages and an unavailable capability prove nothing. A row with status `error` is a call to repair, never a "no", and exit code 0 does not mean every row succeeded. Collapsing these into "nothing found" is the four-status rule above, broken one layer down.
- **Copy continuations, never derive them.** Result pages, match pages, content windows and patch windows advance independently, so `hasMore: false` on one says nothing about the others. Pass back what the result handed you.
- **In history, prose is a claim and the merged state is the fact.** Issues are observations, pull requests are intent. Read an open pull request at its head commit, merged behavior at its merge commit. A release date proves neither inclusion nor deployment. History is a separate binding, so a scout on current source returns a history question as a next check.
- **Name the strongest rival.** Claim, rival, the check that separates them, verdict with confidence. [§3](#3-the-delegation-contract)'s success criteria at the size of one read.

Independent probes batch; dependent ones stay sequential. A citation keeps the ref its read reported, because a ref resolved afterwards points at code the run never saw.

**What a deployment binds is narrower than the toolset.** Local search, cloning and semantics are off here: evidence comes from the cloud, not a working copy on whatever host ran the job, and a clone-only call is refused at the host binding rather than downgraded. This is what the graph dimension is for. Without semantics, "who calls this" has no identity answer, and a structured edge is the closest substitute. A deployment that can clone should prefer semantics for identity and keep the graph for cross-repository questions.

`[stance]` **Write against capabilities, never tool names.** Across versions of one toolset's own guidance, the stages get renamed, the tools get renamed, the remote batch cap differs from the local one, and per-query metadata is required in one version and discouraged in the next. A prompt pinned to tool names breaks on an upstream release.

---

## 6. Workflows between tools

> **TL;DR.** Most real questions are a chain across dimensions. The chains are written down, with the limit of each hop.

```mermaid
flowchart LR
  ID["Identifier: URL, name, ticket"] --> RES[Resolve to an artifact]
  RES --> CODE[Code + history]
  RES --> TOPO[Topology]
  TOPO --> OBS[Observability]
  OBS --> DATA[Stored rows]
  CODE --> CLAIM{Claim}
  OBS --> CLAIM
  DATA --> CLAIM
  CLAIM -->|"each hop keeps its own limit"| ANS[Answer]

  classDef agent fill:#e8f0fe,stroke:#3b6fd4,stroke-width:2px
  classDef gate fill:#fff4e5,stroke:#d98300,stroke-width:2px
  classDef store fill:#f3f0ff,stroke:#7a5af5,stroke-width:1px
  classDef runtime fill:#e0f7f5,stroke:#0f8a80,stroke-width:1px
  classDef ok fill:#e6f4ea,stroke:#1e8e3e,stroke-width:2px
  classDef io fill:#f6f8fa,stroke:#8b949e
  class ID io
  class RES,CODE,TOPO,OBS,DATA runtime
  class CLAIM gate
  class ANS ok
```

A chain is a routing table, not a pipeline the runtime executes: the model picks the next hop, the documentation says which hop answers which missing claim, and each row carries the limit that stops the hub over-concluding: *traces locate, they do not explain*; *lag is a snapshot*; *a later release date does not prove a fix shipped*. One table per investigation family (incident, data, review, planning) is enough.

Two rules make chains composable:

- **Identifiers are never converted.** An entity id, a request URL, a table name and a release key are different identifiers read by different tools. A system that lets the model "translate" between them manufactures confident wrong lookups.
- **The hub forwards anchors; workers never do.** A scout that discovers a repository hands it back; the hub puts it in the next worker's brief. Slower than peer messaging, and much easier to audit.

---

## 7. Batching

> **TL;DR.** Batching happens at three levels: many questions per call, many calls per turn, and a response envelope that de-duplicates itself. All three exist to buy model attention, not wall-clock time.

**Level 1, many questions per call.** Every batched tool takes an array of independent checks, each with an `id` that correlates results and means nothing else. One call, one round trip, one result block for the model to read. Caps are small, three items by default and five for the highest-volume family, because a batch is also a blast radius.

**Level 2, many calls per turn.** A worker's budget counts *turns*, and one turn is one parallel batch. This is the single most load-bearing budget decision in the design: it prices thinking, not I/O, so an agent is rewarded for asking several independent questions at once instead of serializing them to look frugal. Four caps bound it: a per-turn call cap (calls past it are refused, but the turn is still charged, so over-batching is not free), a per-session concurrency gate, a process-wide gate, and optionally a per-server adaptive cap that halves on transient failure and grows on success.

The same caps protect the services behind the tools. A rate limit is shared across instances rather than kept per process, and a call that would wait too long for a slot returns "not run" with a retry time instead of hanging. An identical call that failed moments ago is answered from that failure rather than re-sent. Timeouts nest, a per-query budget inside the call timeout inside the client's wait, so the rows that finished survive the one that did not.

The cost of batch-as-superstep: no result reaches the model until every call in the batch finishes, so one slow call blocks its siblings. The mitigation is a wake signal: a waiting coordination call returns about a second after its observing siblings settle, so reads are not held hostage by a wait sitting in the same batch.

**Level 3, the response envelope.** Every batched result is serialized through one compactor:

- fields identical across all items are hoisted into a `shared` object, and one level deeper into a per-array equivalent, but identity and failure fields (`id`, `status`, `error`) are **never** hoisted, because a reader scanning one item must not miss that it failed;
- blank fields are dropped; `false` and `0` are kept, because they are answers;
- paging is structural, never a character slice: arrays are packed to a character limit, and a single oversized item is paged at *its own* row boundaries rather than returned whole and then truncated blind downstream;
- the paging block appears only when something remains or a cursor resumed, so a complete small result says nothing about paging at all.

That last bullet generalizes: **a protocol field that always appears teaches nothing.** Emit structure only where it carries information.

**Everything pages, and nothing is truncated.** Paging is not a per-tool feature to be added where results got embarrassing; it is a host rule applied to every observing call, including tools the host knows nothing about. A result passes through whole up to the larger of the host's page size and the page its tool declares. A longer one reaches the model as its first page with a header naming the next, while the complete result is kept in the run's evidence store under its ref, and a reader tool returns any page from that store with no network call and no rerun. This is why the reader binds beside every observing tool rather than beside the big ones: Octocode declares a 50K page and has returned 363K in a single result. A truncation anywhere in that path would be evidence the run can never recover.

The store is bounded, by entry count and by bytes, and evicts oldest-first. A page requested after eviction is refused as evicted, never answered with a guess, and the call is run again. Size the store for the run's reading, not for the average result.

One measured example of why level 3 matters: flattening an edge row from about 890 to about 400 characters took a default page from roughly 9 rows to 20. The model's view of a result set doubled without a single prompt word changing.

---

## 8. How tools and agents talk

> **TL;DR.** Between tools and agents, three channels, none of them the agent's prompt: a server states its workflow once in its instructions, steers the next move through a five-tag hint vocabulary in each result, and reads back the goal and reason the agent attached to every call. Between agents, everything passes through the hub as typed messages: objective down, verdicts and receipts up, deltas by message, never a raw transcript and never worker to worker. The runtime speaks in appended notes.

### Instructions carry the workflow

A tool description says what one call does. Most useful work takes several calls in an order, and that order has one correct home: the server's instructions. Put it in a tool description and it is restated once per tool. Put it in the agent prompt and it drifts on the next server release, and only that agent gets it. Put it in the instructions and it is written once, travels with the server, and reaches every client that binds it, including clients you did not write.

`[measured]` The effect is not only tidiness. On one server, three rules sat in two or more tool descriptions each: when to send rather than start, that no final answer may be written while a run is active, and what to do when the hub is unreachable. Moving them into the instructions added 846 characters of authored text and removed enough restatement that the server's total contribution to agent context fell by 717 characters. The agent reads the workflow once instead of per tool.

Two conditions make this safe. A repository-owned server is trusted, so its instructions are injected as such and a lane can rely on them; an upstream server's text is not. And instructions describe the server to any client, so they are written in the protocol's terms and never mention the agents or lanes that happen to bind it.

### Hints steer the next move

| Tag | Meaning | Effect on the next turn |
|:--|:--|:--|
| `NEXT` | a follow-up call worth making | extends the chain |
| `PIVOT` | a call to make *instead* | redirects it |
| `VALIDATE` | a check to run before relying on this value | gates a claim |
| `LIMIT` | what this result cannot prove | narrows the claim |
| `SOURCE` | the data exists, but elsewhere | hands off to another dimension |

Hints ride in the result envelope, alongside the data. They are how a server participates in the agent's reasoning at the moment of reading, which is far more effective than instructions the agent read thousands of tokens earlier, and far cheaper, because a hint is paid for only when the situation arises, while a prompt rule is paid for on every call. It is also the only steering mechanism that survives a server upgrade without a prompt edit.

The honest caveat: the tags are a convention. The envelope types hints as plain strings, and nothing rejects a malformed or untagged one. The vocabulary holds because a single shared instruction block defines it for every server and contract tests check the servers that carry it, not because the protocol enforces it.

### Intent travels with the call

Hints are the server talking to the agent. The channel running the other way is just as cheap and gets built far less often.

The host adds two fields, `goal` and `reason`, to every tool it binds, each one short sentence capped at a couple of hundred characters: what this call should settle, and what led to it. They are placed first in the schema, so the model states its purpose before its arguments, and they are stripped before the server sees the call. No server contract changes. The run's events carry them, so a transcript reads as a line of reasoning rather than a list of queries, and a tool call that looks wrong can be judged against what the model thought it was doing.

Three details decide whether it works.

- **Intent is asked once.** A server that already declares intent fields of its own, as Octocode does, is detected by those field names and never ends up with two pairs: the model states its purpose once per call, whichever side owns the fields.
- `[measured]` **Optional fields are skipped.** Left optional, helpers omitted the goal on 32 of 32 calls to one server. The copy of the schema sent to the provider therefore marks both fields required, while validation keeps them optional.
- **Required to the model, optional to the runtime.** That asymmetry is the point. The model is told to state its intent; a call that still omits it runs rather than failing. Intent is instrumentation, and instrumentation must never be able to fail the work it observes.

### Repair, then clamp, then refuse

A refused call costs a whole turn, so the host spends effort avoiding refusals the model did not earn:

- **Repair toward the advertised schema before validating.** Mechanical slips, such as schema keywords echoed back as arguments or a batch sent in the wrong envelope, are fixed deterministically.
- **Clamp a list that is too long; do not reject it.** Run what fits and name what did not run.
- **Refuse only what carries intent.** An unknown key is usually a real argument under the wrong name. Dropping it silently runs a different call than the model believes it made, so that case is refused, with the accepted fields named.
- **Give a structured completion one repair turn.** A worker's completion that fails its schema gets surplus items clamped and one chance to fix the rest.
- **Never repair a security-relevant value.** A guessed column or scope is a different query, not a fixed one.

One converter produces every provider-facing schema, and it drops keywords that constrain nothing. A prompt never restates a rule the provider already enforces through the schema.

### Everything the model reads has a trust level

```mermaid
flowchart LR
  subgraph TR["Trusted: may instruct"]
    P["Authored prompt"]
    RG["Runtime-generated settings<br/><i>output format, workflow</i>"]
    OWN["Instructions of a server<br/>the lane itself binds"]
  end
  subgraph UN["Untrusted: data only, inside a marked frame"]
    OBJ["Delegated objective"]
    UP["Upstream servers' instructions"]
    RES["Tool results, recalled memory"]
    ST["Mid-run user messages"]
  end
  TR --> M(["Model"])
  UN -->|"frame markers defused"| M

  classDef agent fill:#e8f0fe,stroke:#3b6fd4,stroke-width:2px
  classDef ok fill:#e6f4ea,stroke:#1e8e3e,stroke-width:2px
  classDef drop fill:#fdecea,stroke:#d93025,stroke-width:1px,stroke-dasharray:4 3
  class M agent
  class P,RG,OWN ok
  class OBJ,UP,RES,ST drop
```

Text that arrives from outside the authored prompt is data, whatever it says. It goes inside a marked frame, under one shared rule that framed content is never an instruction, and any text imitating the frame's own markers is defused before insertion. Settings the runtime generates sit *outside* the frame, so a pasted document cannot pose as the output format. The gate is the first filter ([§2](#2-why-there-is-a-gate-before-the-hub)); the frame is the one that still holds when an instruction arrives inside a file the agent was asked to read.

### Agents talk only through the hub, in typed messages

The three channels above connect an agent to its tools. Between agents there are four more, and each is a typed message rather than free text, because the reader of every one is a model that will act on what it sees.

```mermaid
flowchart LR
  USER([User]) -->|"steer: a message sent mid-run"| RT
  RT["Runtime"] -->|"appended notes: budget, agents, answer"| HUB
  HUB(["Hub"]) -->|"1. objective + success criteria + anchors"| W1["Worker A"]
  W1 -->|"2. completion: verdicts, evidence, next check"| HUB
  HUB -->|"3. message: a delta or a new objective"| W1
  W1 -.->|"4. progress digest, while running"| HUB
  HUB -->|"anchor found by A, forwarded in B's brief"| W2["Worker B"]
  W1 x--x|"never"| W2

  classDef agent fill:#e8f0fe,stroke:#3b6fd4,stroke-width:2px
  classDef gate fill:#fff4e5,stroke:#d98300,stroke-width:2px
  classDef store fill:#f3f0ff,stroke:#7a5af5,stroke-width:1px
  classDef runtime fill:#e0f7f5,stroke:#0f8a80,stroke-width:1px
  classDef ok fill:#e6f4ea,stroke:#1e8e3e,stroke-width:2px
  classDef io fill:#f6f8fa,stroke:#8b949e
  class HUB,W1,W2 agent
  class RT runtime
  class USER io
```

| Channel | Direction | Carries | Never carries |
|:--|:--|:--|:--|
| **Objective** | hub → worker | one question, success criteria, the anchors already found, the user's constraints verbatim, the budget and the clock | the hub's history, its plan, or other workers' output |
| **Completion** | worker → hub | a verdict per criterion, bounded `{ref, claim}` findings, a next check | the worker's raw tool text |
| **Message** | hub → worker | a delta: what changed, or a new objective for the same context | a restatement of what the worker already holds |
| **Progress** | worker → hub | call count and a digest of recent calls | partial conclusions |

Three properties of that table do most of the work:

- **A worker starts from its objective alone.** It does not inherit the hub's conversation. This is the isolation that keeps a long trace out of the hub ([§1](#1-the-shape)), and it runs both ways: the hub's context does not leak into the worker's judgment either, so a worker cannot simply confirm what the hub already believes because it was never told.
- **The hub sees claims and receipts, not transcripts.** A completion gives the hub each claim and the ref of the call behind it. The raw result stays in the evidence store under that ref, where a reader tool can open it if a claim needs checking. The hub's context grows by the size of the answer, not the size of the reading.
- **Workers never address each other.** When worker A discovers something worker B needs, A returns it, and the hub places it in B's objective or sends B a message. Every piece of information that moved between agents is therefore visible in one transcript.

### The runtime talks in appended notes

The runtime knows things the model cannot see in its own transcript: how many calls are used and how much time is left, that a background worker finished, that an answer was refused and why, that history was compacted. It tells the model through one channel: a block of typed notes appended to the turn, one type per kind of fact (budget, context, agents, answer).

Three rules govern it. A note carries only what the transcript cannot show. A fact is stated when it changes, not on every turn, since a budget line repeated twenty times trains the model to ignore it. And earlier blocks are never edited or removed, which is as much a caching rule as a communication one ([§9](#9-context-is-the-budget)).

**The user is a channel too.** A message sent while a run is in progress does not restart it:

```mermaid
sequenceDiagram
  participant U as User
  participant Q as Durable inbox
  participant R as Runtime
  participant H as Hub
  U-)Q: message, sent mid-run
  Note over H: reading, or waiting on workers
  R->>H: wake the wait: seconds in-process, longer across instances
  R->>Q: drain before the next model call
  rect rgb(232,240,254)
    R->>H: appended after the latest tool results, marked as mid-run, capped in length
    H->>H: continues with everything already read
  end
  R->>Q: mark delivered only after a model call that saw it succeeds
```

---

## 9. Context is the budget

> **TL;DR.** Measure every agent's context in two halves, because they fail for different reasons: prose you wrote, and tool surface you bound. Then lay the request out stable-first and append-only, because a cache reuses only an exact prefix, and almost every caching rule is that one fact applied.

- **`owned`.** The prompt or server instructions you author. A breach means tighten the text.
- **`bound`.** The surface of the tools an agent binds: schemas, descriptions, output contracts. A breach can happen with no local change at all, because an upstream release grew a schema. The repair is a *binding* decision: bind fewer tools, scope a server to a tool subset, or shrink a schema you own.

Both are enforced as regression budgets by a test that fails on a new agent or server with no budget entry, so nothing enters the system unmeasured. They are character counts, not token counts, and regression limits, not model limits.

The measurements this split produced are the argument for it:

| Measurement | Value |
|:--|:--|
| Tool schemas, share of all agent context | ~39% |
| Agent prompts, share of all agent context | ~33% |
| Code scout context after unbinding history tools and a large routing table | 85,199 → 61,327 chars (−28%), ×3 running in parallel |
| One representative question, with a graph tool bound vs. without | $0.41 vs. $1.53 |

The first row is the finding that reorganizes priorities: **a binding decision moves more than a prompt edit**. The third row is what acting on it looks like. The fourth is why you cannot simply minimize context: the cheaper run is the one with *more* tool surface bound, because one precise call replaced several guessed searches.

`[measured]` **Prune by use, not by opinion.** Binding is revisited against call counts. Tools that went uncalled across 127 runs and 1,286 calls were unbound, and a lane spawned 13 times in 877 runs, with a card overlapping its neighbour's, was merged into it. The same idea applies inside a server: each tool names the section of the server's instructions it relies on, so a worker receives the preamble plus only the sections for the tools it binds.

**Count, not characters.** `[published]` Measuring characters is measuring a proxy, and this is the correction the external evidence forces on the table above. Published measurements of agent tool surfaces attribute the damage to how many *confusable* tools an agent binds, not to the space their descriptions occupy. In a study of a growing skill library, performance degraded "by up to 21% when scaling from a small set of helpful skills to a 202-skill library", and the authors isolate the cause: the shadowing effect "grows with library size and significantly contributes to the performance degradation, whereas the context overhead effect remains small and indistinguishable from zero" ([arXiv 2605.24050](https://arxiv.org/html/2605.24050v1)). In another, "routing F1 on under-specified requests drops 16–23 percentage points across models", and embedding-based shortlisting "recovers +10–11pp F1 at full scale" ([arXiv 2606.17519](https://arxiv.org/html/2606.17519v1)). A major vendor now ships tool retrieval for the same reason: sending every full parameter schema "inflates input token counts, adds latency, and lowers tool-selection accuracy as the candidate list grows" ([Google](https://blog.google/innovation-and-ai/technology/developers-tools/gemini-api-tool-retrieval/)).

So character budgets catch drift, but the quantity that predicts a wrong tool choice is the count of near-duplicate tools, and the repair is to shortlist candidates per call rather than bind a fixed set and trim its prose. Caveat worth stating: both studies ran at catalog sizes far above the 15–25 tools a typical agent here binds, so whether the effect is linear or threshold-shaped at our scale is unmeasured.

**Curation is still necessary.** `[published]` Larger context windows did not remove the problem. Performance degrades when crucial information sits mid-context ([arXiv 2510.10276](https://arxiv.org/abs/2510.10276)), and in tool-calling settings specifically, one evaluation observed "a 7% to 91% degradation in answer retrieval as the tool responses length increases" ([arXiv 2505.10570](https://arxiv.org/abs/2505.10570)), which is the direct argument for the response envelope in [§7](#7-batching). Long-context prompting can beat retrieval on accuracy while costing far more: one comparison measured 73.1% against 65.4% correctness "at 26 times the per-query token cost" ([arXiv 2606.20898](https://arxiv.org/abs/2606.20898)). Prompt caching is what makes a large stable prefix affordable at all: cached reads bill at a fraction of the ordinary input rate ([OpenAI](https://developers.openai.com/api/docs/guides/prompt-caching), [Anthropic](https://claude.com/resources/articles/prompt-caching)).

### Managing the cache

A prompt cache reuses a request only where it is a byte-identical *prefix* of an earlier one. That single property decides the layout, and almost every rule below is a consequence of it. Order the request by how often each part changes, most stable first:

| Layer, in wire order | Changes when | Cache treatment |
|:--|:--|:--|
| Tool definitions | a deployment, or a tool-server upgrade | long-lived entry, breakpoint on the last tool |
| System prompt, stable part | a deployment | long-lived entry, breakpoint at its end |
| System prompt, tail: live capability state, tool servers' own instructions | per session | uncached, kept small |
| First user message: question, brief, output format | once per run | covered by the rolling breakpoint |
| History: model turns and tool results | every turn, by appending only | rolling breakpoint on the newest block, short-lived entry |
| Runtime notes | every turn, by appending only | carries the rolling breakpoint when it is the newest block |

```mermaid
flowchart LR
  T["Tools"] --> S["Stable system"] --> TAIL["Session tail"] --> U["First message"] --> H["History + notes, append-only"]
  S -.- B1["Long-lived breakpoint:<br/>shared by every session"]
  H -.- B2["Rolling breakpoint:<br/>moves forward every turn"]

  classDef stable fill:#e6f4ea,stroke:#1e8e3e
  classDef session fill:#fff4e5,stroke:#d98300
  classDef turn fill:#e8f0fe,stroke:#3b6fd4
  class T,S stable
  class TAIL,U session
  class H turn
  classDef mark fill:#f6f8fa,stroke:#8b949e,stroke-dasharray:4 3
  class B1,B2 mark
```

In this one diagram, colour shows volatility rather than role: green changes per deployment, orange per session or run, blue every turn.

**Two lifetimes, matched to two rates of reuse.** The tools-and-system prefix is identical for every session of a role, so it earns a long time-to-live: any user's next question hits it. History is reused only by the next turn of the same run, so it gets a short one, which each read refreshes. Turns inside a run rarely pause longer than that window; a follow-up arriving after it pays to rewrite the transcript once. Long-lived entries must precede short-lived ones, and providers cap the number of explicit breakpoints per request, so breakpoints are spent at the volatility boundaries and nowhere else.

**The invariants that keep the prefix intact:**

- **The stable prefix is byte-identical across sessions and across questions.** Nothing about the user, the time or the available tools is interpolated into it. Everything volatile goes in the tail or the first message.
- **Tools are bound in a canonical order.** Tool definitions open every cached prefix, and the order a server happens to list them in is not a contract. Sorting them is the cheapest cache fix there is.
- **History is append-only.** A refused answer, a budget warning or a finished background worker reaches the model as a *new note*, never as an edit, because an edit invalidates everything after it and drops evidence the final answer may need to cite.
- **Turning tools off does not remove them.** A wrap-up turn that must answer without calling tools keeps the same tool definitions and forbids their use through the tool-choice setting. Dropping the definitions would change the first bytes of the request and miss the whole cache on the last, largest turn.
- **Sampling settings are part of the key.** Changing reasoning effort mid-conversation invalidates the cache, which is the practical reason effort is fixed per role ([§1](#1-the-shape)) and not raised for hard turns.
- **A follow-up replays the transcript it continues.** The next question in a conversation is sent as the previous run's transcript plus one new message, so it extends a cached prefix instead of starting a new one. A forked conversation can hit its source's cache for the same reason.
- **Schemas stay constant across requests.** A worker's completion schema keys criteria by position rather than enumerating this request's criteria, so every delegation shares one cached prefix instead of splitting it per objective.
- **Each invariant has a named test.** The tests read the request that actually leaves the process, not the code that builds it.

**Cold starts and parallel workers.** A new cache entry is readable only once the response that wrote it starts streaming, so workers launched together on a cold prefix would each pay to write it. A single-flight fixes that:

```mermaid
sequenceDiagram
  participant W1 as Worker 1
  participant W2 as Worker 2
  participant W3 as Worker 3
  participant C as Prompt cache
  Note over W1,W3: same lane, same prefix, launched in one batch
  rect rgb(253,236,234)
    W1->>C: request: miss, writes the prefix
  end
  rect rgb(255,244,229)
    Note over W2,W3: wait, bounded, for the first token of Worker 1
  end
  C-->>W1: first token: the entry is now readable
  rect rgb(230,244,234)
    W2->>C: request: hit
    W3->>C: request: hit
  end
```

A warm prefix never waits.

**What caching does not cover.** A prefix below the model's minimum cacheable size caches nothing, so a small mechanical role gets no benefit and should not be designed around one. A single tool-free call, such as the gate, has no next turn to reuse it and sets no rolling breakpoint. Compaction rewrites history and costs one fully cold turn. And a missing cache counter in a provider's usage report is not a zero: treat unknown as unknown when pricing a run.

**The health check is one sentence.** Within a run, cached-read tokens per call should grow as history grows. If they stay flat or drop to zero, something is editing the prefix, and the usual culprits are a timestamp in the system prompt, unstable tool order, or a note that was rewritten instead of appended. Measure it per role, because a hub with a hot cache can hide a worker lane that never warms.

### Compaction, tuned to the shape of your runs

Compaction is on by default, and what it discards is the part most systems try hardest to keep. A compacted turn records the tool and the arguments it was called with, and not the result body. The finding still stands under its evidence ref, and a later turn reopens only the lines a claim still needs. A warm follow-up keeps the refs and drops the stored results.

That ordering follows from one rule: do not carry a tool result into a prompt, into state, or into a later turn unless a later step reads it. The result is not lost, it moved. The evidence store holds it whole under its ref, until its size bound evicts it, so compaction costs a lookup rather than a repeated call, which is the same arrangement that makes universal paging safe in [§7](#7-batching).

Compaction is also built to fail safely. The model is warned as context fills, before anything is rewritten. The system prompt and the user's messages are kept verbatim. If the summarizing call fails repeatedly, a deterministic skeleton of calls and refs is used instead. A summary that had to drop entries says how many. And a minimum-headroom rule stops a run from compacting, refilling and compacting again.

`[stance]` Treat the threshold as a setting, not a default. A run whose answer quotes many small reads wants to compact later; one whose workers return large pages wants to compact sooner. What you are trading is a cold cache turn, since compaction rewrites history and invalidates the prefix, against context pressure on the hub, the one agent whose history grows all run. Measure both on your own traffic, because the balance moves with how much your answers cite.

### Separation of domains is a caching decision

Which tools and instructions sit together in one agent looks like a taxonomy question. It is really the single decision that sets cost, latency and accuracy at once, because **an agent's bound tools and stable instructions are exactly the bytes that get cached**, and a cache entry is keyed by an exact prefix. Put two unrelated domains in one agent and every run pays, on every turn, for the half it is not using. Split them along the boundary the questions actually follow and each lane keeps a small, hot, byte-identical prefix that a new session starts warm against.

The clean test is: **would a question in domain A ever need a tool from domain B in the same turn?** If no, they belong to different agents. If yes, splitting them forces a handoff through the hub and costs more than it saves. That is the whole heuristic, not org charts, not vendor, not tidiness.

| What separation buys | Mechanism | Status |
|:--|:--|:--|
| **Context efficiency** | A lane binds only its dimension's schemas, so the characters an agent reads are the characters its question can use. | `[measured]` |
| **Caching efficiency** | Cache hits require a byte-identical prefix. A narrow prefix is stable across many more sessions than a broad one, because fewer things can change it. A shared "everything" prefix is invalidated by any domain's upgrade. | `[stance]`<br/>mechanism from vendor docs |
| **Cost** | Cached input bills at a fraction of the ordinary rate, so the win is the *share of the prefix that is cached*, not its absolute size. | `[published]`<br/>[OpenAI](https://developers.openai.com/api/docs/guides/prompt-caching), [Anthropic](https://claude.com/resources/articles/prompt-caching) |
| **Speed** | A warm prefix mostly buys time-to-first-token. It does not shorten the tool calls themselves, so latency gains are real but bounded. | `[published]`<br/>same sources |
| **Quality** | The strongest reason, and the least obvious: fewer confusable tools in scope means fewer wrong tool choices, the shadowing effect measured in *Count, not characters* above. Separation is primarily a correctness move that happens to be cheap. | `[published]` |
| **Benchmarks** | A lane is the only unit you can measure. With domains separated, a regression localizes to one lane's prompt or one server's schema; merged, every measurement is a blended average that moves for unattributable reasons. | `[stance]` |
| **Reflection loops** | Worker verdicts and critic findings arrive tagged with the lane that produced them, so a recurring defect points at an owner. A single all-purpose agent produces findings nobody can act on. | `[stance]` |
| **Modularity** | A new domain is a server, a card and one routing row ([§3](#3-the-delegation-contract)). Nothing existing is re-measured, re-budgeted or re-cached, because nothing existing shares a prefix with it. | `[measured]`<br/>by construction |

> [!CAUTION]
> **Where this cuts the other way.** Separation is not free, and the costs are the mirror of the benefits. Every split adds a hub round trip, and the hub is the serialized bottleneck ([§1](#1-the-shape)). Each lane needs its own warm prefix, so a rarely-used lane may never be warm when it is called, and a cold narrow prefix can cost more than a warm wide one. And over-splitting manufactures exactly the confusable-neighbour problem that splitting was meant to avoid: ten lanes with overlapping cards route worse than three with sharp ones. The failure modes sit on both ends, which is why the boundary should follow the questions rather than any other organizing idea.

> [!WARNING]
> **Critical note.** Re-baselining a budget to "measured + 3%" after each change makes the budget follow the code rather than constrain it: it is a drift detector, not a limit. It also measures size, not value. Nothing in this layer scores whether the characters bought a better answer; the only value evidence is per-decision and manual, like the graph comparison above.

---

## 10. The memory loop

> **TL;DR.** Memory stores *leads*, never facts to be trusted. One record is one claim with typed anchors, the coordinates of the reads behind it and a next check. It is written for free on the way out, admitted by machine checks, indexed as a small text projection, recalled by a lexical-plus-semantic search that only shortlists, and rated by the next run that uses it.

```mermaid
flowchart TB
  subgraph READ["Read path: start of a run, and again on a new system"]
    Q["Recall call: query, anchors, repository, query kind"] --> EX[Exact anchor lookup]
    Q --> SEM["Hybrid search: lexical + embedding"]
    EX --> FUSE[Rank fusion]
    SEM --> FUSE
    FUSE --> USE["Attach prior ratings; hide what misled"]
    USE --> LEAD["Leads: handle, prior confidence, source coordinates, next check"]
  end
  LEAD --> VERIFY[Run re-reads the source at the current revision]
  VERIFY --> ANS["Accepted answer + memory block: entries and ratings"]
  subgraph WRITE["Write path: end of a run, off the response path"]
    ANS --> AD{"Admission: shape, labels, cited reads exist, privacy"}
    AD -->|refused, silently| DROP["Dropped; a content-free code goes to monitors, never to the model"]
    AD -->|staged in run state| PERSIST[Run end: persist]
    PERSIST --> STORE[(Canonical store: versioned records)]
    PERSIST --> RATE[(Ratings, per record version)]
    STORE --> IDX[(Search projection: title + text)]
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

Five design choices worth copying, each expanded below:

1. **Writing memory costs no extra model call.** It rides the final answer as a metadata block. A system needing a separate "reflect and save" turn pays for memory on every run and gets it skipped under deadline pressure.
2. **Memory is staged only on an accepted answer.** A refused or clarifying answer stages nothing. The quality filter on memory is the quality filter on answers, reused.
3. **Admission is mechanical and silent.** A refused item is dropped and reported to monitors, *never back to the model*, so a bad memory item cannot become a retry loop that delays the answer.
4. **Recall returns a lead, not a fact.** `[stance]` A later run must re-read the source before treating a stored claim as current evidence. Stored coordinates describe a historical read, and branches move.
5. **The index routes; it does not answer.** `[stance]` Similarity decides *where the next run should look*, and the run's own reads decide what is true. It is the same shortlisting move the tool-routing evidence in [§9](#9-context-is-the-budget) supports, applied to memory instead of tools.

### What a record holds

A record is one claim, not a transcript and not a summary of a run. There are two types: a **fact** is one observed edge, subject → relation → object; a **lesson** is an anchored finding with no edge, the gotcha that does not fit a triple.

| Field | Holds | Written by |
|:--|:--|:--|
| `recordType` | `fact` or `lesson` | derived: an entry with a legal edge is a fact, anything else a lesson |
| `subject` | the anchor the finding is about: a kind and an exact name | model |
| `relation`, `object` | the edge and its other end: another anchor, or a literal value with a role | model, optional |
| `finding` | one claim the cited reads establish directly | model |
| `conditions` | qualifiers the behavior depends on (region, plan, flag), never dates or refs | model, optional |
| `applicability` | the repository the evidence was read in, and the date it was observed | model names the repository; the runtime derives the date from the reads |
| `evidenceStatus` | the confidence label, below | model, checked |
| `codeSources` | repository, path and revision of each cited read, taken from the read call's own arguments: the revision is whatever the call named, a commit only if the call pinned one, and `null` if it named none | **runtime**, copied from the ledger |
| `verifyNext` | the check a later reader runs before relying on the record | **runtime**: a match read of every cited source, in one batch; for a conflict, settling which source holds |
| `evidenceResultRefs` | the receipts of the direct reads the record rests on | model cites, runtime validates |

Three things are deliberately *not* stored. Tool-result bodies: provenance keeps the receipt, the tool and the observation time, and the source is re-read rather than replayed. The answer text: an answer is a composition, and a later question needs its parts. Anything personal or per-request: UUIDs, customer identifiers, credentials, request ids and personal payloads are rejected or redacted by a pattern policy on the way in *and* on the way out, with the answer contract covering what patterns miss, such as names.

The two fields the runtime writes are the ones that make a record a pointer. The model is good at stating what it learned and unreliable at transcribing a commit hash, so the coordinates are copied from the ledger's record of each read call and the next check is generated from them. They are only as precise as the call was: a read that named a branch stores a branch, which may have moved.

### The labels

Every label is a closed enumeration, because a free-text label cannot be validated, filtered or counted.

**Anchor kinds.** An anchor is a `{kind, name}` pair naming something that exists in a system: `repo`, `artifact`, `service`, `package`, `path`, `symbol`, `route`, `config`, `table`, `topic`, `permission`, `experiment`, `ticket`, `dashboard`, `indicator`. The name is spelled exactly as the evidence spells it and is never case-folded, because folding aliases distinct tables and symbols. The list is this deployment's; the mechanism is that each kind carries *traits*, and every rule reads the traits rather than the kind:

| Trait | Kinds that carry it | What it drives |
|:--|:--|:--|
| executable | repo, artifact, service, package, symbol, route | may read, write, require a permission, be gated |
| repository-bound | path, symbol, route, package | the record must name its repository, and recall scopes by it |
| stream | table, topic | legal object of `reads` and `writes` |
| built from a repository | artifact, service, package | legal subject of `built_from` |
| holds a value | experiment, symbol, config | legal subject of `observed_value` |
| documents | ticket, path, dashboard | legal subject of `documents` |
| scopes a repository | repo | as a recall anchor it filters the search instead of matching every record in it |

Adding a kind is one row in that table, and a kind with no row fails to compile.

**Relations.** Eight, each with the endpoint pairing it admits:

| Relation | Subject → object |
|:--|:--|
| `built_from` | artifact, service or package → repo |
| `reads`, `writes` | executable → table or topic |
| `requires_permission` | executable → permission |
| `gated_by` | executable → experiment |
| `observed_value` | experiment, symbol or config → literal, with a role: `configuration`, `experiment_variant`, `schema_constant` |
| `documents` | ticket, path or dashboard → any anchor |
| `alias_of` | same kind → same kind |

An edge no pairing admits is not refused. It is repaired: the finding is kept as a lesson, a reversed `reads`/`writes` is turned around, and a contradicted fact becomes a lesson. Co-occurring names never prove an edge; each edge needs its own cited read.

**Confidence.** The writer may use exactly two labels, and everything else is refused:

- `verified`: the cited reads establish the *whole* finding.
- `unresolved`: two sources disagree. The entry must cite the conflicting reads separately, and it is stored as a lesson naming both sides, never as a fact edge.

"Probably" is not a storable state. A finding that is only likely belongs in the answer, with its qualification, and not in a store that outlives the run. On the way out the stored status is shown on the same five-step scale the workers use ([§3](#3-the-delegation-contract)), prefixed `prior`, so a lead reads as *prior verified as of 2026-10-02* and never as *verified*.

**Rating verdicts.** How a recalled record served the run that used it:

| Verdict | Score | Means | Needs |
|:--|:--|:--|:--|
| `decided` | +2 | it settled a claim this run then verified | the reads that confirm it |
| `navigated` | +1 | it pointed at the right source | a reason |
| `unchecked` | 0 | the run did not test it | a reason |
| `irrelevant` | 0 | retrieval noise; says nothing about the record | nothing |
| `contradicted` | −2 | current evidence shows it wrong | the reads that refute it, and a reason |
| `unused` | 0 | recalled and never rated | written by the runtime |

`irrelevant` scoring zero is the detail that matters: a record retrieved for the wrong question was let down by the search, and penalizing it would teach the store to forget true things.

**Refusal codes.** Every dropped item carries one content-free code, because the refusal text can quote the finding and a monitor should not: `not_a_list`, `over_limit`, `malformed`, `duplicate`, `sensitive`, `repository_format`, `repository_missing`, `not_verified`, `no_direct_read`, `contradiction_without_read`, `record_invalid`, `unknown_recall`, `rating_without_reads`, `rating_without_reason`. Counted per run, they are the only view of what the write prompt is getting wrong.

### The write prompt: the model is the chunker

There is no chunking stage, no splitter and no overlap setting, and that is a decision rather than an omission. Splitting a document into windows produces fragments that are retrievable and meaningless. Here the unit of storage is fixed by the write contract instead: **one claim, at most 360 characters, at most three per answer**, each with its own anchors and its own receipts. The agent that did the research is the only component that knows where one claim ends, so it does the chunking, at the moment it writes the answer and at no extra model call.

### The memory prompts: store and get

Memory has no section of its own in the hub's instructions. Its wording lives next to the thing it governs, in three kinds of place that reach the model at different moments: the cached system prompt, the cached tool definition, and the tool result. The diagram shows the three; the exact text of each prompt follows.

```mermaid
flowchart LR
  subgraph STORE["STORE: writing memory"]
    SCH["Memory-block schema<br/><i>fields, limits, rules as descriptions</i>"] -->|"rendered at build time"| SP["Field guide inside the hub's answer contract<br/><i>cached system prompt</i>"]
    SCH -->|"the same schema"| ADM{"Admission"}
  end
  subgraph GET["GET: reading memory"]
    TD["Recall tool description<br/><i>when to call, what a lead is</i>"] --> TS["Tool definition<br/><i>cached with the tools</i>"]
    FD["Input field descriptions<br/><i>what to send</i>"] --> TS
    RH["Result header + notes<br/><i>what to do with these leads</i>"] --> TR["Tool result<br/><i>paid for only when recall runs</i>"]
  end
  SP --> HUB(["Hub"])
  TS --> HUB
  TR --> HUB
  HUB -->|"answer + memory block"| ADM

  classDef agent fill:#e8f0fe,stroke:#3b6fd4,stroke-width:2px
  classDef gate fill:#fff4e5,stroke:#d98300,stroke-width:2px
  classDef runtime fill:#e0f7f5,stroke:#0f8a80,stroke-width:1px
  classDef store fill:#f3f0ff,stroke:#7a5af5,stroke-width:1px
  class HUB agent
  class ADM gate
  class SCH,TD,FD,RH runtime
  class SP,TS,TR store
```

The store prompt and admission read the *same schema*, so what the prompt asks for and what the runtime accepts cannot drift apart. The memory block is message text rather than a tool call, so no provider would show the model a schema for it; rendering the schema into prompt lines is what gets it there.

The prompts below are the ones in use, copied from the source and from the renderer's output. Three things were changed for this note: long lines are wrapped, the `ticket` anchor kind stands in for the deployment's own tracker name, and two internal product names in the evidence rule are replaced by generic words. `<answer_meta>` is the metadata block at the end of the hub's final message, and `memory_get` is the recall tool.

#### Store: one prompt, in the hub's system prompt

| | |
|:--|:--|
| **Where it sits** | The answer contract in the hub's system prompt, inside the stable cached prefix. It is one bullet of the list describing the metadata block. |
| **When the model reads it** | Every turn, as part of the cached prefix. It acts on it once, while writing the final message. |
| **Who else reads it** | Nobody. Workers, the gate and the critic never see it, because only the hub writes memory. |
| **How it is produced** | The first sentence is authored. Everything under it is rendered from the memory-block schema, the same schema admission validates against. |

```text
- memory: {"entries", "ratings"}, never in the answer text; omit it when nothing qualifies and
  recall showed nothing. Only an accepted answer stores it, so a resend repeats it:
  - entries? (list, up to 3): New or corrected reusable findings, team and feature context
    first: who owns a flow (built_from), where it enters, what gates it, the document that
    settled the domain (documents); configuration constants too. Not search gaps, incident
    measurements, release status or personal data. Rate an unchanged recall instead of rewording
    or re-anchoring it. Each item:
    - finding: One claim refs establish directly, at most 360 chars; omit unchecked or
      search-only clauses.
    - subject ({kind:
      repo|artifact|service|ticket|experiment|table|permission|path|symbol|route|topic|dashboard|indicator|package|config;
      name (Exact name as the evidence spells it. Never a UUID/GUID (any form), requestId,
      personal name, email, secret or payload value.)}): The anchor the finding is about.
    - relation?
      (built_from|reads|writes|requires_permission|gated_by|documents|alias_of|observed_value):
      Fact edge, subject → object; omit with object for a lesson. built_from:
      artifact|service|package → repo; reads|writes: X → table|topic; requires_permission: X →
      permission; gated_by: X → experiment; alias_of: same kind; observed_value:
      experiment|symbol|config → literal; documents: ticket|path|dashboard → any anchor. X =
      repo|artifact|service|symbol|route|package.
    - object? ({kind: as subject.kind; name} or {kind: "literal"; value: string or number or
      boolean; valueRole: configuration|experiment_variant|schema_constant}): The edge's other
      end.
    - repository?: owner/repo the evidence was read in. Required when subject or object is a
      path, symbol, route, package, unless every ref was read in one repository (then taken from
      refs).
    - conditions? (list, up to 3): Omit unless the behavior holds only under a qualifier
      (region, plan, flag) the finding does not state; not dates or refs.
    - refs (list, up to 4): Refs of the direct reads behind it, verbatim (e4, helper:a1-1:h2).
    - contradictedBy? (list, up to 4): Refs of conflicting direct reads, not in refs; stored as
      an unresolved lesson, so name both sources and which holds, if settled.
    - confidence (verified|supported|candidate|unresolved|ruled out): verified: refs establish
      the whole finding; unresolved: requires contradictedBy. Other labels are refused.
  - ratings? (list, up to 64): One per memoryRef memory recall printed this run. Each item:
    - memoryRef: Verbatim as printed.
    - verdict (decided|navigated|unchecked|irrelevant|contradicted): decided: settled a verified
      claim; navigated: pointed to the right source; unchecked: not tested; irrelevant: about
      something else (does not count against it); contradicted: current evidence shows it wrong.
    - reason?: Omit for decided and irrelevant unless part of it stays unchecked; otherwise
      required: what it located, left unchecked or got wrong, at most 200 chars.
    - refs? (list, up to 4): Required for decided and contradicted: this run's reads that
      confirm or refute it.
```

Nothing else instructs the write. In particular, **the refusal messages are not a prompt**: admission's reasons for dropping an item go to monitors and are never shown to the model ([Admission](#admission-what-the-runtime-checks-and-what-it-cannot)).

#### Get: five prompts, at three distances from the call

A recall is steered by text in five places. The first two are always in context, the next two arrive with the tool definitions, and the last arrives only when a recall has run.

| # | Prompt | Where it sits | Job |
|:--|:--|:--|:--|
| 1 | Routing-map rows | hub system prompt, cached | *when* to recall, as a trigger and a next hop |
| 2 | The evidence rule | hub system prompt, cached | what a lead is worth, for every kind of lead |
| 3 | Tool description | tool definition, cached with the tools | the recall contract in one paragraph |
| 4 | Input field descriptions | tool definition, cached with the tools | what to send |
| 5 | Result header and notes | the tool result | what to do with *these* leads, and what limits them |

**1. Routing-map rows** (hub system prompt). Trigger and hand-off only; the map never explains how to call the tool.

```text
1 FIRST BATCH: memory_get on the anchors (not in a PR or commit review); off the quick path also
  ∥ … [the other first-batch calls]
  memory lead that answers a claim → match-read all its code_sources in one batch; they decide
  it, trace only the rest → rate it; new owner → memory_get again
```

**2. The evidence rule** (hub system prompt). Memory is one item in a list, deliberately: it gets no special standing beside a commit message or a search snippet.

```text
Leads locate; authorities prove. Leads (domain docs, guides, memory, tickets, error reports, PR
titles, commit messages, snippets, registry hits) support only their own text: check each at its
authority, via its verify_next or nextCheck when given. Authorities: owning code for behavior (a
PR's claim judged at its merge SHA); route or module config for who serves; runtime or business
records for a live outcome; an opened document for its own statement. Each load-bearing edge
(branch, callee, flag, analytics event, datastore, RPC, queue hop) needs its deciding lines or
record opened; a name or location proves no behavior.
```

**3. Tool description** (the recall tool's definition).

```text
Use in the first batch (except PR or commit reviews), and again when the trace reaches a new
owner or system, on its observed anchors. Leads are past runs' findings: they say where to read,
never prove. A lead that answers a claim is the fast path: match-read all its code_sources in
one batch at the current revision; what they show decides the claim, and the trace covers only
what stays open. A miss is not absence; never rephrase it. Never send PII, request IDs or
credentials. Rate each memoryRef shown in <answer_meta> memory; a contradicted one also gets its
corrected finding as an entry.
```

**4. Input field descriptions** (the recall tool's schema).

```text
query: The question with its exact system anchors and the behavior or symptom. No personal
    names, emails, user/site IDs, request IDs, or possible PII. Required unless memoryRef is
    set.
anchors: (list, up to 4, of {kind, name}) Observed system anchors the question names; findings
    about them rank first. Never guess a kind or name.
anchors[].kind: Must match the name: repo takes owner/repo, ticket an issue key.
anchors[].name: Exact name as the evidence spells it. Never a UUID/GUID (any form), requestId,
    personal name, email, secret or payload value.
repository: owner/repo of the code or config in question (a repo anchor does the same): drops
    findings from other repositories, keeps unscoped ones. Never a docs repository.
queryKind: (code|docs|mixed, default mixed) code for identifiers/paths, docs for concepts, mixed
    when unsure.
memoryRef: Expand one memoryRef this run printed, verbatim, when its summary lacks the context
    you need.
```

**5. Result header and notes** (the tool result). The first line echoes the query. The second is one of three, chosen by what came back:

```text
query: <the query, as sent>

<N> historical lead(s). One that answers a claim: match-read all its code_sources in one batch
at the requested or current revision; they decide it, research only what stays open. Rate each
in the final answer's <answer_meta> memory.

<N> stored note(s) matched the search; none bears on this query. A miss does not prove absence.

No prior research matched. A miss does not prove absence.
```

The leads follow, then one line per thing that limits them:

```text
note: get request failed for "<query>"; coverage is incomplete
note: no match passed the relevance threshold; these are weak matches, so check each names your
  system before using it
note: usage ratings unavailable for this get
note: <N> weaker or poorly rated match(es) not shown; get with narrower anchors to reach them
```

Two more strings complete the surface. Expanding a lead by its handle returns its fuller text under `Historical memory <handle>; verify current sources.`, so the caveat is restated at the moment the detail is read. And a call with an unknown key is refused with a message that teaches the schema:

```text
memory_get does not read `<key>`; it accepts only query, anchors, repository, queryKind,
memoryRef. Move that value into the matching field (anchors takes an array of { kind, name })
and call again.
```

What makes these prompts work is visible in their grammar:

| Technique | Where | Effect |
|:--|:--|:--|
| Say what *not* to store, by name | `entries` | Search gaps, incident numbers and release status are true for a week; naming them keeps them out. |
| Give the cheaper alternative | `entries`: "rate an unchanged recall instead of rewording" | Removes the main source of duplicates. |
| State the consequence, not just the rule | `confidence`: "other labels are refused" | The model stops hedging with labels the store will drop. |
| Close the retry loop in the prompt | tool: "a miss is not absence; never rephrase it" | No burst of paraphrased searches after an empty result. |
| Put the per-result instruction in the result | header: "match-read all its code_sources in one batch" | Read at the moment of use, and paid for only when recall runs ([§8](#8-how-tools-and-agents-talk)). |
| Make the input schema strict | recall input | An unknown key is intent under the wrong name; stripping it ran an unanchored search while the model believed its anchors applied. |

`[measured]` The limits were sized from logged final messages rather than chosen. Across 205 runs the memory block was about 17% of the final message; findings ran about 240 characters at the median and 350 at the 90th percentile, rating reasons 115 and 170, and refs at most 3 at the 90th percentile. The caps keep that body and cut the tail.

### Admission: what the runtime checks, and what it cannot

Each item is checked on its own when the answer is accepted, so one bad item drops alone. Every refusal exits with a content-free code:

```mermaid
flowchart TB
  IN(["Accepted answer's memory block"]) --> C1{"Shape<br/>parses, after a repair pass"}
  C1 -->|ok| C2{"Label<br/>verified, or unresolved<br/>with conflicting reads"}
  C2 -->|ok| C3{"Evidence<br/>cites a successful direct read<br/>this run's ledger holds"}
  C3 -->|ok| C4{"Scope<br/>repository-bound anchor<br/>names its repository"}
  C4 -->|ok| C5{"Privacy<br/>no sensitive identifier"}
  C5 -->|ok| DER["Runtime derives:<br/>source coordinates, next check, observed date"]
  DER --> ST["Staged in run state<br/>nothing written yet"]
  ST -->|"run end, after the response"| DB[(Canonical store)]

  C1 -->|fail| X1["not_a_list · malformed<br/>over_limit · duplicate"]
  C2 -->|fail| X2["not_verified<br/>contradiction_without_read"]
  C3 -->|fail| X3["no_direct_read"]
  C4 -->|fail| X4["repository_missing<br/>repository_format"]
  C5 -->|fail| X5["sensitive"]
  X1 & X2 & X3 & X4 & X5 -.-> MON["Monitor event: codes and counts<br/>never shown to the model"]

  classDef agent fill:#e8f0fe,stroke:#3b6fd4,stroke-width:2px
  classDef gate fill:#fff4e5,stroke:#d98300,stroke-width:2px
  classDef runtime fill:#e0f7f5,stroke:#0f8a80,stroke-width:1px
  classDef store fill:#f3f0ff,stroke:#7a5af5,stroke-width:1px
  classDef drop fill:#fdecea,stroke:#d93025,stroke-width:1px,stroke-dasharray:4 3
  classDef io fill:#f6f8fa,stroke:#8b949e
  class IN agent
  class C1,C2,C3,C4,C5 gate
  class DER,ST runtime
  class DB store
  class X1,X2,X3,X4,X5 drop
  class MON io
```

What counts as evidence at the third check: a read made by the hub, or by a collected worker whose receipts were promoted into the hub's ledger ([§3](#3-the-delegation-contract)). What never counts: a search hit, an answer, a worker's summary, a recalled memory, a failed call. Ratings pass a shorter version of the same path (`unknown_recall`, `rating_without_reads`, `rating_without_reason`).

### Identity, versions and what "the same memory" means

A record has two hashes. The **assertion id** covers what is being claimed: scope, record type, subject, relation, object, conditions and applicability. For a lesson it also covers the finding with case, punctuation and spacing stripped, so a re-punctuated copy lands on the same assertion. The **version id** covers the assertion plus the finding, the evidence status, the next check and the source coordinates.

```mermaid
flowchart LR
  NEW(["Admitted record"]) --> A{"Same assertion?<br/><i>subject, relation, object,<br/>conditions, scope</i>"}
  A -->|no| R1["New record"]
  A -->|yes| V{"Same version?<br/><i>finding, status,<br/>next check, source revision</i>"}
  V -->|yes| R2["Nothing new written<br/>ratings kept"]
  V -->|no| R3["New version beside the old one<br/>its own ratings"]

  classDef agent fill:#e8f0fe,stroke:#3b6fd4,stroke-width:2px
  classDef gate fill:#fff4e5,stroke:#d98300,stroke-width:2px
  classDef ok fill:#e6f4ea,stroke:#1e8e3e,stroke-width:2px
  classDef store fill:#f3f0ff,stroke:#7a5af5,stroke-width:1px
  class NEW agent
  class A,V gate
  class R2 ok
  class R1,R3 store
```

The consequences are the design:

- **Re-observing the same thing writes nothing new** and does not reset the record's ratings.
- **A changed finding, status or source revision is a new version**, with its own ratings. Different values never overwrite each other; the store keeps both and the rating loop sorts them out.
- **Paraphrases are not deduplicated.** Identity is structural, not semantic. Two differently worded lessons about one subject are two records, which is why the write prompt says to rate an unchanged recall rather than reword it.

### What gets indexed: a projection, not the record

The canonical record is structured and versioned. Search needs text. So each version is *projected* into one small document, and the projection is the only thing the search index ever sees:

```text
title:  billing-export gated_by export.retry.v2

text:   The export worker retries three times only when export.retry.v2 is on; otherwise it fails fast.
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

Each line is there for a retrieval reason:

- **The title is the edge**: subject, relation, object. An identifier lookup matches it verbatim.
- **The finding leads the text**, so the embedding is dominated by the claim and not by its metadata.
- **Typed footers** (`services:`, `tables:`, `paths:`, `names:`, one per group of anchor kinds) put every exact name into the lexical index under a label, which is what lets a keyword-weighted query find a record by an identifier the finding never spells out.
- **The status line travels inside the indexed text**, so even a consumer that reads the raw hit, bypassing the formatter, sees "historical observation; verify current sources".
- **The scope line is machine-read back out.** When the index cannot filter by repository, the recall path parses `scope:` from the returned text and filters after the fetch.

The index is a hybrid one, lexical scoring plus embedding similarity over the same document. Which embedding model computes the vector is the index's concern and is swappable; what this design controls is the text it embeds and the lexical-versus-semantic weighting per query. `[stance]` One projection per record, with the claim first and the identifiers in labelled footers, has served better here than tuning the embedding, but it has not been compared against alternatives.

### The read path: how recall is asked and answered

Only the hub recalls; workers never bind the tool. When to call and what to send are owned by the get prompt above, not repeated here.

**How the search runs.**

```mermaid
flowchart LR
  IN["query + anchors + kind"] --> P["Primary query<br/><i>weights by declared kind</i>"]
  IN --> A["Up to 2 anchor-name queries<br/><i>always keyword-weighted</i>"]
  IN --> E["Exact lookup on anchor keys<br/><i>canonical store</i>"]
  P --> F["Reciprocal rank fusion<br/><i>primary 0.65, anchors 0.35</i>"]
  A --> F
  E --> F
  F --> S["Scope: drop other repositories, tombstones"]
  S --> R["Attach ratings; hide misleaders; rated-below-zero last"]
  R --> OUT["At most 8 leads + coverage notes"]
  P -.->|"strict miss, anchors named, not docs"| WK["One retry at a weak floor;<br/>keep only hits naming an anchor"]
  WK -.-> F

  classDef agent fill:#e8f0fe,stroke:#3b6fd4,stroke-width:2px
  classDef gate fill:#fff4e5,stroke:#d98300,stroke-width:2px
  classDef store fill:#f3f0ff,stroke:#7a5af5,stroke-width:1px
  classDef runtime fill:#e0f7f5,stroke:#0f8a80,stroke-width:1px
  classDef ok fill:#e6f4ea,stroke:#1e8e3e,stroke-width:2px
  classDef drop fill:#fdecea,stroke:#d93025,stroke-width:1px,stroke-dasharray:4 3
  classDef io fill:#f6f8fa,stroke:#8b949e
  class IN agent
  class P,A,E store
  class F,S,R runtime
  class WK gate
  class OUT ok
```

1. **Declared intent sets the weighting.** The model does not write a search query in a query language; it declares a kind, and the kind maps to a lexical weight on title and text: `code` 3.0 (keyword-dominant, because identifiers match verbatim), `mixed` 1.0, `docs` 0.3 (embedding-dominant, because a conceptual question is rarely phrased in the stored words, so keyword overlap is a weak and sometimes misleading signal).
2. **The question fans out.** The primary query runs with the declared kind. Up to two distinct anchor names run as their own queries, always keyword-weighted, because an anchor is an identifier whatever the question is. In parallel, an exact lookup hits the canonical store by anchor key, following at most one alias hop, so a record still waiting to be indexed is found anyway.
3. **A relevance floor, and one bounded retry.** Hits below the floor (0.7) are dropped. If the primary query succeeded and everything came back empty, one retry runs at a weak floor (0.4, never zero), only when the call named anchors and the kind is not `docs`, and only hits that name one of those anchors are kept and labelled weak. A zero floor returned another system's leads; an unanchored weak retry returns whatever is nearby. A *failed* query is never retried as if it were empty: an outage is not a miss.
4. **Ranks are fused, not scores.** Backends return scores on incomparable scales, so fusion uses position: each list contributes `weight / (60 + rank)`, with the primary list weighted 0.65 and the anchor lists sharing 0.35. Exact anchor hits are ordered by word overlap with the query and take at most half the slots when semantic search also answered, so a busy anchor that every finding names cannot crowd out the findings about the question. None of these scores measures truth.
5. **Scope is applied after the fetch.** A repository-scoped call over-fetches (twice the wanted count, capped at 20) and drops records scoped elsewhere, because the index cannot filter on it. A repository given as an *anchor* is converted into scope rather than matched, since as an anchor it would match every record in that repository.
6. **Prior use decides what is shown.** Ratings are attached to the top candidates. A record averaging −1.5 or worse over at least two rated uses is not shown; one rated below zero is shown after the others. At most eight leads are rendered.

**What the model receives.** A lead, in a fixed shape:

```text
query: why does the billing export retry three times
2 historical lead(s). One that answers a claim: match-read all its code_sources in one batch
at the requested or current revision; they decide it, research only what stays open.
Rate each in the final answer's memory block.

- memoryRef=3fa9c1d2e07b4a66; fact; prior verified as of 2026-10-02
  service:billing-export gated_by experiment:export.retry.v2
  The export worker retries three times only when export.retry.v2 is on; otherwise it fails fast.
  scope: repository=acme/billing
  code_source: acme/billing src/export/retry.ts (ref=9c1e4ab)
  verify_next: Confirm the finding by a match read of src/export/retry.ts in acme/billing before relying on it.
  prior use: rated 1.5 over 2 use(s); last decided: confirmed at the retry guard

note: 1 weaker or poorly rated match(es) not shown; get with narrower anchors to reach them
```

Every part is an instruction by position. The handle is what the run will rate. `prior` marks the confidence as history. The coordinates say where to read and at which revision the claim was true. The `prior use` line carries the last run's reason forward, and a `caution` line appears when an earlier run contradicted the record and that is not already the use shown. The trailing notes are the four-status rule of [§4](#4-every-tool-owns-a-dimension) applied to memory: a failed sub-query, weak matches, unavailable ratings and held-back results each say so, and an empty result says "a miss does not prove absence" instead of nothing.

Two closing details. Expansion by handle returns the fuller text only for a record this run was actually shown; a guessed handle is refused, so the handle cannot be used to enumerate the store. And the tool is declared to the runtime as producing a *lead*, not evidence, and admission refuses a new entry whose only support is a recalled memory: memory cannot launder itself into evidence.

### The rating loop

The run that used a record is the only observer that knows whether it helped, so the answer's memory block carries one rating per handle recall printed. Ratings attach to one version and never edit the record. A `contradicted` rating is expected to arrive with the corrected finding as a new entry, so the next recall shows the correction beside the caution rather than waiting for a second downvote to hide the old record. `[measured]` In one sample of local runs, 16 of 18 answers carrying a `contradicted` rating also carried the correction.

A repeated delivery of the same run's rating is ignored, so a retried job cannot count as a second observation.

### Persisting off the response path

At run end, staged entries are persisted after completed investigations and ratings after completed or partial ones. Where the run has a durable job id, both go onto a queue, so the answer is delivered first and the next turn never waits on a store write. The consumer checks an edit/delete fence before writing: an answer edited or a conversation deleted while the write was in flight stores nothing.

The store itself has three properties worth copying:

- **Canonical first, index second.** The versioned record is saved, then projected into the index. If indexing fails, a recovery worker retries it with leases and backoff, and exact lookup finds the record in the meantime.
- **Origins and tombstones.** Each saving run is an *origin* of the record version. Deleting a conversation removes its origin; deleting the last origin tombstones the version, which suppresses recall immediately and retries the index deletion until it lands. A deleted version is never reinserted.
- **One outcome event per run, with no content.** Findings and ratings staged, items refused by code, and how the write was scheduled. It reports what was handed off, not that it landed; the durable task reports the landing separately. Without it, a silent admission path is invisible by construction.

**Deletion is part of the design, not an operation.** Every record family has a stated retention. Deleting a conversation cascades to its replay, its jobs, its continuation and its memory origins, and a deletion marker stops a late worker from recreating what was removed. A memory deletion reports *pending* until the index cleanup lands, rather than claiming a deletion it has not finished.

### The pointer rule is a stance, not a result

Nothing published compares pointer-style memory against storing the answer. What *is* documented is the failure mode it guards against: a store that has accumulated both "the service runs on port 8000" and, after a migration, "the service runs on port 8080" will return both to a similarity query ([arXiv 2606.26511](https://arxiv.org/html/2606.26511)). Established designs score recall on "relevance, recency, and importance" rather than correctness ([arXiv 2304.03442](https://arxiv.org/html/2304.03442v2)), which is a ranking rule, not a truth rule. Competing memory products reach incompatible scores on the same public benchmarks and publicly dispute each other's methodology ([Zep](https://www.getzep.com/blog/lies-damn-lies-statistics-is-mem0-really-sota-in-agent-memory/), [Atlan](https://atlan.com/know/zep-vs-mem0/)), so benchmark numbers cannot settle a memory design today. Underneath all of it sits the structural gap Karpathy names: a model has no equivalent of the consolidation that happens during sleep, "some process of distillation into the weights" ([interview notes](https://podbrain.app/notes/dwarkesh-patel/andrej-karpathy-were-summoning-ghosts-not-building-animals), secondary). External memory is a workaround for a missing capability, not a solved problem.

> [!WARNING]
> **Critical note.** Admission never reads the content of the reads it checks. A plausible-but-wrong finding paired with a real but unrelated read is admitted, and so is a `verified` label the reads do not earn. The design accepts this, and it is precisely why recall is a lead, but it means the *only* corrective is the rating loop, and that loop is self-graded: the same model that used a memory decides whether it helped. The ranking is conservative by construction: only an explicit `contradicted` verdict scores negative, and a record is hidden only when it averages −1.5 or worse across at least two rated uses, so bad memory decays slowly. Structural identity means paraphrased duplicates accumulate. And in the measured snapshot there were **75 memory entries across 2,072 sessions**. The write path is near-dormant, so almost none of this loop has run under load.

---

## 11. The reflection loops

> **TL;DR.** Three of them, at different distances from the run. Only the innermost can change an answer, and even it gives up after two tries.

```mermaid
flowchart TB
  subgraph MID["MIDDLE · during research · advisory, and consequential"]
    direction LR
    W(["Worker"]) -->|"verdict per criterion + next check"| HUB(["Hub"])
    HUB -->|"re-plans: route the next check, message, or disclose"| W
  end
  subgraph INNER["INNER · before publishing · deterministic, blocking"]
    direction LR
    DRAFT(["Final message"]) --> FA{"Answer checks"}
    FA -->|"refuse, at most twice"| NOTE["Typed note appended;<br/>history untouched"]
    NOTE --> DRAFT
    FA -->|"accept"| PUB["Published"]
    FA -->|"third refusal of a finished answer"| PUBD["Published anyway,<br/>defect recorded"]
  end
  subgraph OUTER["OUTER · after publishing · off the response path"]
    direction LR
    CRIT["Critic<br/>sees request, answer, metrics;<br/>no tool results"] --> LEARN[(Learnings store)]
    LEARN -.->|"hint on a later ask"| USER([User])
    LEARN -.->|"read in an audit"| ENG([Engineering])
  end
  HUB --> DRAFT
  PUB -.->|"timed-out, slow, tool-heavy runs + a sample"| CRIT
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
  class LEARN store
  class PUB ok
  class PUBD drop
  class USER,ENG io
  style MID fill:#f5f9ff,stroke:#3b6fd4
  style INNER fill:#fffaf2,stroke:#d98300
  style OUTER fill:#faf8ff,stroke:#7a5af5
```

| Loop | Triggered by | Sees | Its output goes to | Can it change this answer? |
|:--|:--|:--|:--|:--|
| **Middle**: worker verdicts | every collected worker | per-criterion verdicts, evidence, the next check | the hub, which re-plans | **Yes.** The only reflection that is both in-run and consequential. |
| **Inner**: answer checks | every final message | the message, the evidence ledger, worker states | the model, as an appended note | **Yes, twice per turn.** The next refusal of a finished answer publishes it, recording what it was still refused for. |
| **Outer**: post-run critic | timed-out, slow (≥2 min) or tool-heavy (≥30 calls) completed runs, plus a 10% sample by default | request, answer, run metrics; **no tool results** | a store, then a human or a later hint | **No.** It fails open and never sends the answer back. |

**What the inner loop checks is deliberately narrow.** Deterministic checks own *form and provenance*; wording, citation quality and size belong to the prompt.

| Check | On failure |
|:--|:--|
| No answer text; a clarification that also carries an answer; metadata fields that break their contract | refused, every time |
| Output shape: unparseable JSON, a missing named key, a mismatch with a schema or example the user supplied, or an answer not in the requested format | refused, up to the cap |
| Unfinished workers while the delegation window is open | refused, every time |
| A citation with no matching read in this run, or one spanning far more of a file than was needed (over 120 lines of a file longer than 150) | refused **once per run**, then annotated |
| An unreadable metadata block | not refused: the block is dropped with its memory, and the answer stands |

**Provenance: disclose, do not refuse.** A citation is backed only when this run's ledger holds a read of the same repository and path, at an agreeing revision, covering the cited lines. The check asks whether a ref *resolves to a read*, never merely whether a ref is present. The first unbacked citation sends one note naming each one: read them in a single batch, or drop or label the claims. After that the runtime stops refusing and, in a markdown answer, marks the citation as not opened in this run. The runtime also names what the model would rather leave out: workers that never finished, sources that failed, checks that never ran.

**Where it stops is the design decision.** After two refusals in a turn, the next refusal of a finished answer publishes it. A markdown answer carries the defect in its text; a structured format has nowhere to put it, so the defect is recorded as an event instead. A research agent that cannot publish is worse than one that publishes with a recorded defect, but that is a liveness choice and should be stated rather than discovered. The things that keep refusing are the ones with nothing to publish: no answer text, a clarification tangled with an answer, a broken metadata contract.

**What the outer loop can audit** follows from what it sees: coverage, unrun deciding checks, internal consistency and uncited load-bearing claims. Without the tool results it cannot check whether a claim is true.

> [!WARNING]
> **Critical note.** The outer loop is not a loop. Its findings land in a store and surface as a refinement hint on a later ask, or as input to a human reading an audit. Nothing in the running system consumes them. Calling it a self-improvement loop would be a category error: it is instrumentation with a model attached, and its value depends entirely on someone reading it.

**Introspection and verification are different things.** `[published]` The distinction explains which of the three loops earns its cost. A model reacting to an external signal, such as a failed check, a tool result or a missing citation, is verification, and that is what the inner loop does. A model re-reading its own output is introspection, and the evidence there is genuinely mixed: one well-known result found that models "struggle to self-correct their responses without external feedback, and at times, their performance even degrades after self-correction" ([arXiv 2310.01798](https://arxiv.org/html/2310.01798)), while iterative self-refinement with a single model has reported gains ([arXiv 2303.17651](https://arxiv.org/abs/2303.17651)) and a later study measured large intrinsic improvements on some models and tasks alongside large losses ([arXiv 2609.35832](https://arxiv.org/html/2609.35832)). Treat intrinsic gains as model- and task-dependent, not as a property of reflection.

The outer loop's deeper problem is that it grades itself. A model judging text is known to prefer output matching its own distribution and to favour longer answers independently of whether the extra words help ([LLM judge biases](https://ai-tldr.dev/learn/evaluation-safety/llm-as-judge/llm-judge-biases/), secondary). Combined with a grading corpus that contains no failures ([§12](#12-the-improvement-loop)), the safest reading is that critic output describes the rubric at least as much as the defect. The repair follows from the same distinction: **every recurring critic theme that can be written as a deterministic check belongs in the inner loop**, where it becomes verification. What cannot be written as a check stays documentation.

Persisting lessons is the one part with supporting results: a skill library of stored action programs "compounds capability over time" ([Voyager](https://arxiv.org/html/2305.16291)) and induced reusable workflows have improved success rates and reduced steps ([Agent Workflow Memory](https://huggingface.co/papers/2409.07429)). Both are authors evaluating their own methods, so weigh them accordingly, but they are the reason a learnings store is worth keeping even while nothing consumes it automatically.

---

## 12. The improvement loop

> **TL;DR.** Offline, human-gated, and measured several different ways because no single measurement is trustworthy.

| Instrument | Reads | Answers |
|:--|:--|:--|
| Run-log analysis | run event logs | where latency, batch width, orientation and refusals regressed |
| Cache analysis | per-turn cache events | what the prefix and TTL policy actually save, per role |
| Answer evaluation | replayed fixed cases | did answer quality move, against a baseline |
| Memory evaluation | two labeled captures | does a memory change pass its rollout gates |
| Context budgets | assembled prompts and tool surfaces | did anyone's context grow, and which half |
| Production audit | the system's own run history | what the deployed system actually does at scale |
| Pinned invariants | the request as it leaves the process; each agent's assembled context, byte-compared | did a cache, ownership or contract rule break: tools reordered, a lane naming a tool, a capped result with no cursor |
| Agent interviews | one agent's assembled context, given to a cheap model | what would this agent do next in a named scenario, before any run is paid for |

The answer evaluation has the most teeth and the most caveats. It replays fixed cases, matches every line citation against the lines that run actually read, and asks a strong judge three times for factual accuracy, citation accuracy, completeness and source quality, keeping the median score and the majority verdict. A case that forbids certain tools fails on the execution trace regardless of how good the answer reads. Routing is checked separately from prose, which is the right call.

**Agent interviews** are the cheapest of the eight. A small model is handed exactly what one agent would see and asked what it would call next in a scripted situation. The grading key is written before any answer is read, every flagged claim is checked against the source before anything is changed, the fix goes to whichever layer owns the rule, and only the failed scenarios are re-run. `[measured]` About one flagged claim in three turned out to be the interviewer misreading, which is why the source check is not optional.

**Make silent paths loud.** Several designs in this note fail quietly on purpose: a memory item is dropped, a citation is annotated, a run publishes with unfinished work. Each has a named degraded event, so a quiet path is still a counted one. Events carry the turn and batch they belong to, consumers key on a tool's declared contract rather than its name, and every internal model task has its own spend source, so cost is attributed per role rather than per run.

Its caveats are the transferable part:

- **A single run per case is noise.** One definitional case, re-run three times on one build, passed twice and failed once. Per-case means with intervals, or pairwise judging of repeated answers, are the minimum.
- **Grader changes invalidate history.** Three prompt changes over six weeks moved the critic's "strength share" from 45.3% to 9.7% *while findings per session nearly doubled*. Nothing got worse; the rubric got stricter, and the daily series steps cleanly on the merge dates. Any score spanning a rubric change is not a KPI.
- **A grading corpus is not a sample.** In the production audit, the 30.6% of runs carrying a critique contained **zero failures**, twice the tool calls and three times the answer length of the rest. Every theme percentage describes long successful investigations; the failed runs and the short lookups, together the majority of traffic, have no quality signal at all. Prioritizing engineering work by those percentages systematically over-weights the deep path.
- **The instrument describes itself.** The top improvement theme, "run the deciding check", is the exact rule a prompt change added to the critic weeks earlier. Finding your own checklist at the top of your findings is not a discovery.
- **Human feedback is effectively absent.** 20 thumbs across 5,115 runs, all positive. Self-grading carries the entire quality signal.

> [!IMPORTANT]
> **The uncomfortable conclusion.** On several of the design questions in this note, our own A/B measurements turned out to be stronger evidence than anything in the public literature, the graph comparison in [§4](#4-every-tool-owns-a-dimension) being the clearest case. The public literature is strong on *mechanisms* (long-context degradation, tool shadowing, judge bias) and weak on *architectures*. So the lever is not reading more; it is running more of your own comparisons, because almost nobody publishes the one you need.

---

## 13. One question, end to end

> **TL;DR.** Every mechanism above, in the order one real question touches them. The interesting parts are where the system refuses to conclude.

Take a question of the kind this system exists for: *which services call the billing service, and did the retry change ship to production?* It is two questions wearing one sentence, and they settle in different dimensions.

```mermaid
sequenceDiagram
  autonumber
  participant U as User
  participant G as Gate
  participant H as Hub
  participant M as Memory
  participant T as Tool servers
  participant W as Workers
  U->>G: message
  G->>H: brief: goal, depth, output shape, deciding checks
  par first batch
    H->>M: recall on the question's anchors
    M-->>H: leads: prior confidence, source coordinates, next check
  and
    H->>T: orientation reads
    T-->>H: results, each under an evidence ref
  end
  H->>T: re-read each lead's source at the current revision
  loop until every deciding check is run or disclosed
    H->>W: objective + success criteria
    W->>T: scoped tool turns
    W-->>H: a verdict per criterion, evidence, next check
    H->>M: recall again when the trace reaches a new system
  end
  H->>H: final message, checked: citations, shape, open workers
  H-->>U: answer
  H-)M: after the response: admitted entries + a rating per recalled lead
```

1. **The gate shapes it.** One cheap call, no tools. It returns a brief: the restated goal, a depth, markdown output, and two deciding checks, the caller list and whether the retry change is deployed. Naming them here is what later lets the critic ask whether they ran.
2. **The hub orients before it searches.** It recalls memory, which returns a lead with prior confidence and a next check rather than an answer, and reads the owning domain's entry document from its map. Neither is evidence yet. Both narrow where to look.
3. **The graph answers the first question directly.** One call resolves the artifact, a second lists its inbound edges, and the callers come back with owner, repository and path. The result carries a `LIMIT` hint: these are declared edges, not live traffic. The hub keeps that limit attached to the claim.
4. `[measured]` **The hub does not stop there, because the dimension says what it cannot see.** Of three services declaring the generated client package in their manifest, one reaches only the package's unresolved node and never the service's inbound edges, and two have no artifact in the graph at all. A complete caller list therefore also searches the package name through code search. This is the whole architecture in one step: the graph is fastest, it states its own blind spot, and a second dimension closes it.
5. **The second question is history, so it leaves the code lane.** A scout reading current source can see the retry logic exists; it cannot see when it arrived. It returns that as a next check rather than guessing, and the hub routes it to the history lane, which reads the pull request at its merge commit rather than trusting the discussion on it.
6. **A release is still not a deployment.** The history lane can prove the change is in a tagged release and no further. That is a dimension boundary, so the claim moves again, to runtime observation, where a deploy annotation in the relevant window is the only thing that settles it.
7. **The answer is a message with no tool call.** Each claim cites the ref the read reported. If the deploy annotation never came back, the answer still publishes, with the deciding check named as unrun and the caller list carrying its declared-edges limit.
8. **The run pays its memory forward in the same message.** The answer's metadata block carries what a later run can reuse: a fact, *billing-client package `built_from` its repository*, and a lesson, *the call graph misses consumers that depend on the generated client; search the package name too*, each citing the reads behind it. It also rates the lead recalled in step 2: `navigated` if it pointed at the right repository, `contradicted` with the refuting read if the code had moved. What it does not store is the deployment status, which is true this week, or the caller list, which is a measurement. Admission checks the cited reads exist, the write is queued after the response, and the next run that asks about this service starts one hop further in.

What the trace shows is mostly restraint, and memory obeys the same rule from both ends: the recalled lead was re-read before anything rested on it, and what was written back is a pointer with a next check, not a conclusion. Four separate times the system declined to convert evidence it had into an answer it wanted: declared edges are not traffic, current source is not history, a merged pull request is not a release, a release is not a deployment. Each refusal is a disclaimer living in the server that owns the data, not a rule in a prompt, which is why the same discipline holds when a new dimension is added by a team that never read this note.

---

## 14. Where this breaks

> **TL;DR.** The honest list, so none of it has to be rediscovered.

1. **The hub is a bottleneck and a single point of context pressure.** Every handoff, anchor and result passes through one agent whose history grows all run. Compaction keeps it alive but costs a cold cache turn and summarizes the very thing the answer must cite. [§1](#1-the-shape)
2. **No reflection output changes the run that produced it.** The critic is post-publication by design; worker verdicts are the only in-run feedback with teeth; the answer checks surrender after two tries. [§11](#11-the-reflection-loops)
3. **Evidence verification is structural, not semantic, everywhere.** Citation checks compare call arguments against cited coordinates; memory admission checks that a cited read exists. Neither reads content. A confident claim attached to a real but irrelevant read passes every gate in the system. [§3](#3-the-delegation-contract), [§10](#10-the-memory-loop)
4. **Self-grading dominates.** With near-zero human feedback, the system's view of its own quality is a model reading another model's output, on a biased subset of runs, under a rubric that has changed three times. [§12](#12-the-improvement-loop)
5. **Budgets are drift detectors, not limits, and they count the wrong quantity.** Re-baselining to measured + 3% means the ceiling follows the code, nothing ties context spend to answer quality, and the measured driver of wrong tool choice is the number of confusable tools rather than the characters they occupy. [§9](#9-context-is-the-budget)
6. **The hint vocabulary is convention, not contract.** Nothing rejects an untagged or mistagged hint. [§8](#8-how-tools-and-agents-talk)
7. **Batch-as-superstep has head-of-line blocking.** One slow call delays its whole batch; the wake signal mitigates waits, not reads. [§7](#7-batching)
8. **Memory is barely exercised, and its identity is structural.** A loop with 75 entries against thousands of sessions has not been tested at the scale its ranking and decay rules were designed for. Paraphrased lessons are separate records, so the store will accumulate near-duplicates as it grows, and nothing consolidates them. [§10](#10-the-memory-loop)
9. **Depth is guessed once, by the cheapest agent on the response path,** before any evidence exists. Nothing re-opens that estimate when the investigation turns out larger than the brief assumed. [§2](#2-why-there-is-a-gate-before-the-hub)
10. **There are more hand-set numbers than data feeders.** The parts of this design that scale are the ones where behavior is fed by declared data: a lane renders its own routing card into the delegation schema, a server declares its page size and what its results mean, a capability declares its own turn defaults. The constants sitting beside them do not scale, and there are many: batch caps, three concurrency gates, the refusal cap, the critic's sampling thresholds, the memory decay floor, the recall relevance floors and fusion weights, the compaction trigger. Each was set once by hand against one deployment's traffic. None is derived from what a tool declares or from what the run observes, so each is a thing to re-tune rather than a thing that configures itself, and a reader copying this design inherits the numbers without the traffic that justified them. [§7](#7-batching), [§11](#11-the-reflection-loops)
11. **The evidence store is bounded, and stored coordinates are only as exact as the call that made them.** A long run can evict a result a late claim still wants to reopen, which costs a repeated call. And a memory record's revision is whatever the read call named: a branch name is stored as a branch, so the pointer can drift with it. [§7](#7-batching), [§10](#10-the-memory-loop)

---

## 15. The transferable rules

> **TL;DR.** What to copy if you are building a different research agent.

| | Rule |
|:--|:--|
| | **Shape and delegate** |
| 1 | **Shape the request in a cheap model before the expensive one sees it**, and make that step name the checks that would change the answer. |
| 2 | **Fix the model and the reasoning effort per role, not per request.** Offload to the cheapest agent whose contract still proves the claim, and spend what that saves where a wrong choice is expensive. |
| 3 | **Make delegation a contract**: one question, observable done-conditions, a verdict per condition, and a named next check for what is missing. Derive the status; never let a worker declare its own success. |
| 4 | **Give every tool result a receipt the agent must cite**, and validate citations against receipts that agent actually received. |
| 5 | **Give the hub a lifecycle, not just a spawn.** Return from spawn at once, wait for the first finding rather than the join, show a running worker's progress, steer by message before cancelling, and keep one specialist per lane so follow-ups reuse its context. Coordination is free; observation is charged. |
| 6 | **Design every exit.** Keep the last refused answer as a held draft, salvage workers' verdicts into a partial result without a model call, record work before dispatching it, and decide per role whether it fails open or closed. |
| 7 | **Close a run in stages.** A soft checkpoint, then a reserve where nothing new starts but work in flight is still collected, then one tools-off turn that names what was left unfinished. |
| 8 | **Move information between agents only as typed messages through the hub**: an objective down, verdicts and receipts up, a delta by message. A worker starts from its objective alone, and the hub never reads a worker's raw transcript. |
| | **Let tools carry their own truth** |
| 9 | **Define servers by dimension and disclaimer.** Put the disclaimer in the server, not in the agent prompt, so it cannot drift. |
| 10 | **Distinguish "ran and found nothing" from "did not run".** Four statuses, not one empty. |
| 11 | **Budget tool turns, not tool calls.** It prices thinking and rewards parallelism. |
| 12 | **Let results steer the next step** through a small, shared hint vocabulary, and let every call state its goal and reason on the way out. Required to the model, optional to the runtime. |
| 13 | **Give everything the model reads a trust level.** Outside text is data inside a marked frame with its markers defused; runtime-generated settings sit outside it; only a server the lane binds may instruct. |
| 14 | **Repair, then clamp, then refuse.** Fix mechanical slips toward the advertised schema, run what fits of an oversized list, and refuse only input that carries intent under the wrong name. Never repair a security-relevant value. |
| 15 | **Treat a lane as a security boundary.** The runtime's identity authorizes nobody: the server re-checks the original caller, enforces its guards twice, and takes no credential from the model. |
| 16 | **Emit protocol structure only when it carries information.** A field that always appears teaches nothing. |
| 17 | **Add a dimension before you make one search smarter.** Most confident wrong answers come from inferring across a gap in evidence, not from failing to find a file. |
| 18 | **Put a multi-call workflow in the server's instructions**, where it is written once and reaches every client, rather than in each tool description or in one agent's prompt. |
| 19 | **Page every result and truncate nothing.** Keep the whole result addressable under its ref in a bounded store, so a later turn reopens lines instead of re-running the call, and say so plainly when a result has been evicted. |
| | **Spend context deliberately** |
| 20 | **Measure context in two halves**, prose you wrote and surface you bound, because the repairs are different. Expect the tool surface to be the larger half, and budget how many confusable tools an agent binds, not only how many characters they cost. |
| 21 | **Never trim history to correct the model.** Append a typed note; a cache miss costs more than the correction saves. |
| 22 | **Order the request by volatility and treat every prefix byte as a cache decision.** Tools in a canonical order, a stable system prefix with nothing per-user in it, long-lived entries on what every session shares and a rolling short-lived one on history. Turn tools off by tool choice, not by removing them, and keep sampling settings fixed. |
| 23 | **Single-flight a cold prefix, and watch cached reads grow.** Parallel calls sharing a new prefix should wait for the first to write it; within a run, cached-read tokens that stop growing mean something is editing the prefix. |
| 24 | **Compact arguments, not results.** Record which call was made and leave the body in the evidence store under its ref, so a later turn reopens lines instead of carrying them. |
| 25 | **Split agents along the boundary the questions follow**, because that boundary is also the cache key. Ask only whether one question would ever need both domains in the same turn. |
| 26 | **Let the capability list reach the model through the delegation tool's schema.** Keep the hub's prompt to a one-screen routing map of trigger and next hop, with a test that fails on a missing row. Then a new domain is a server, a routing card and one row. |
| | **Close the loops honestly** |
| 27 | **Treat memory as leads with an expiry check**, written for free on an accepted answer, and rated by whoever uses it next. Let the runtime, not the model, copy the source coordinates and write the next check. |
| 28 | **Make the writer the chunker.** Store one claim per record, sized by contract and labelled from closed enumerations, with the prompt rendered from the schema that admission enforces. |
| 29 | **Index a projection, search by declared intent, fuse ranks.** Put the claim first and the exact identifiers in labelled footers; let the caller say whether the question is an identifier or a concept; never compare scores across backends, and never let a retrieval score stand in for truth. |
| 30 | **Assume your grader is the thing that changed.** Version rubrics, re-grade baselines, and never compare scores across a rubric edit. |
| 31 | **Know which of your loops are actually loops.** Instrumentation nobody consumes is not self-improvement. |
| 32 | **Label your own claims** measured, published, or stance. The folklore in agent design is mostly unlabelled stance, repeated until it sounds settled. |

---

## 16. Evidence

> **TL;DR.** Every `[published]` claim above, with what it actually supports. Read the source before you rely on it; several are weaker than the sentence they back.

Sources are grouped by what they settle. Dates are the page's own. "Vendor" means the organisation is describing its own system and has an interest in the result; "secondary" means the page reports work published elsewhere. A row marked *further reading* backs no sentence above: it is here because it is the strongest counter-case or the nearest adjacent work, and a reader deciding against this design should see it.

### Agent structure and delegation

| Source | Supports | Type, date |
|:--|:--|:--|
| [arXiv 2611.12953: controlled architecture evaluation](https://arxiv.org/html/2611.12953v1) | No universal best architecture; implementation quality outweighs the single- versus multi-agent choice | Primary, 2026-11-07 |
| [arXiv 2611.17041: coordination in multi-agent deep research](https://arxiv.org/html/2611.17041) | Delegation keeps long tool traces out of the main agent's context, and helps only when coordinated | Primary, 2026-11-12 |
| [Anthropic: multi-agent research system](https://www.anthropic.com/research/multi-agent-research-system) | Breadth-first queries benefit; token usage explains 80% of variance; coding is less parallelizable | Vendor, 2025-06-13 |
| [Cognition: don't build multi-agents](https://cognition.com/blog/dont-build-multi-agents) | *Further reading.* A subagent's investigative work need not remain in the main agent's history | Expert, 2025-06-12 |
| [Cognition: multi-agents working](https://cognition.com/blog/multi-agents-working) | Context rot; multi-agent works best when writes stay single-threaded | Expert, 2026-04-22 |
| [LangChain: how and when to build multi-agent systems](https://www.langchain.com/blog/how-and-when-to-build-multi-agent-systems) | Conflicting writes produce far worse outcomes than conflicting reads | Vendor, 2025-06-16 |

### Tool surface and context

| Source | Supports | Type, date |
|:--|:--|:--|
| [arXiv 2605.24050: skill-library scaling](https://arxiv.org/html/2605.24050v1) | Up to 21% degradation as a library grows; shadowing is the cause, context overhead indistinguishable from zero | Primary, 2026-06-23 |
| [arXiv 2606.17519: tool routing at catalog scale](https://arxiv.org/html/2606.17519v1) | Routing F1 drops 16–23pp; embedding shortlisting recovers 10–11pp | Primary, 2026-06-16 |
| [Google: Gemini API tool retrieval](https://blog.google/innovation-and-ai/technology/developers-tools/gemini-api-tool-retrieval/) | Full schemas on every request inflate tokens, add latency, lower tool-selection accuracy | Vendor, 2026-11-19 |
| [arXiv 2505.10570: long context in tool calling](https://arxiv.org/abs/2505.10570) | 7–91% degradation in answer retrieval as tool responses lengthen | Primary, 2025-04-30 |
| [arXiv 2510.10276: lost in the middle](https://arxiv.org/abs/2510.10276) | Degradation when crucial information sits mid-context | Primary, 2025-10-11 |
| [arXiv 2606.20898: long context versus retrieval](https://arxiv.org/abs/2606.20898) | 73.1% vs 65.4% correctness at 26× the per-query token cost | Primary, 2026-06-17 |
| [arXiv 2501.01880: long context versus RAG by information shape](https://arxiv.org/html/2501.01880v1) | *Further reading.* Long context wins on self-contained material, retrieval on fragmented | Primary, 2024-12-27 |
| [OpenAI: prompt caching](https://developers.openai.com/api/docs/guides/prompt-caching) | Cached reads bill at a fraction of the ordinary input rate | Official docs, undated |
| [Anthropic: prompt caching](https://claude.com/resources/articles/prompt-caching) | Cost and latency reductions on long prompts | Vendor, 2024-12-17 |

### Memory

| Source | Supports | Type, date |
|:--|:--|:--|
| [arXiv 2606.26511: conflicting facts in retrieval](https://arxiv.org/html/2606.26511) | A similarity query returns both the superseded and the current value | Primary, 2026-06-25 |
| [arXiv 2304.03442: generative agents](https://arxiv.org/html/2304.03442v2) | Recall scored on relevance, recency and importance | Primary, 2023-08-06 |
| [Zep: on a competitor's benchmark](https://www.getzep.com/blog/lies-damn-lies-statistics-is-mem0-really-sota-in-agent-memory/) | Methodology disputes between memory vendors | Vendor on a competitor, 2025-05-06 |
| [Atlan: Zep vs Mem0](https://atlan.com/know/zep-vs-mem0/) | The benchmark dispute and its corrections | Review, 2026-04-08 |
| [Letta: memory blocks](https://www.letta.com/blog/memory-blocks/) | *Further reading.* Self-editing in-context memory blocks: the counter-design to pointers | Vendor, 2025-05-14 |
| [Karpathy interview notes](https://podbrain.app/notes/dwarkesh-patel/andrej-karpathy-were-summoning-ghosts-not-building-animals) | No model equivalent of consolidation during sleep | Expert, secondary, 2025-10-25 |

### Reflection and evaluation

| Source | Supports | Type, date |
|:--|:--|:--|
| [arXiv 2310.01798: LLMs cannot self-correct reasoning yet](https://arxiv.org/html/2310.01798) | Performance can degrade after self-correction without external feedback | Primary, 2023-10-03 |
| [arXiv 2303.17651: Self-Refine](https://arxiv.org/abs/2303.17651) | Iterative refinement with one model and no external signal | Primary, authors on own method, 2023-05-25 |
| [arXiv 2609.35832: intrinsic self-correction](https://arxiv.org/html/2609.35832) | Large intrinsic improvements alongside large losses | Primary, 2026-09-23 |
| [arXiv 2305.16291: Voyager](https://arxiv.org/html/2305.16291) | A stored skill library compounds capability over time | Primary, authors on own method, 2023-10-19 |
| [Agent Workflow Memory](https://huggingface.co/papers/2409.07429) | Reusable induced workflows improve success rates and reduce steps | Primary, authors on own method, 2024-09-11 |
| [LLM judge biases](https://ai-tldr.dev/learn/evaluation-safety/llm-as-judge/llm-judge-biases/) | Self-preference and verbosity bias in model-as-judge | Secondary explainer, 2026-06-12 |

### Retrieval topology

| Source | Supports | Type, date |
|:--|:--|:--|
| [bardak.ai: GraphRAG vs RAG evidence](https://bardak.ai/posts/graphrag-vs-rag-evidence) | Graph methods lead on reasoning and summaries; vector with a reranker matches on plain facts | Expert blog, single origin, 2026-10-29 |
| [TERAG: token-efficient graph construction](https://openresearch.sh/abs/2509.18667) | Large reductions in construction output tokens | Primary, undated page |

### What nothing settles

Eleven ideas this note relies on are `[stance]`: nothing published supports or refutes them, and no measurement here does either. Each is paired with the comparison that would decide it, because a stance is only worth holding if you know what would change it. The first is the architecture's central bet, and it is as unproven as the rest.

| Open question | The comparison that would settle it |
|:--|:--|
| One hub and no worker-to-worker messaging | One traffic mix through both topologies, scored on answer quality against hub latency and cost per answer. |
| Writing prompts against capabilities rather than tool names | Pin one lane to tool names, leave another at capability level, and count what breaks across a year of upstream releases. |
| Pointer-style memory versus storing the answer | One corpus, two stores, one holding leads and one holding values. Measure correctness after a stored source changes. |
| A vector index that routes versus one that answers | Answer accuracy when the index supplies the value directly, against when it only shortlists and the run re-reads. |
| One claim-first projection per record versus other indexing shapes | Recall precision on a fixed query set against the same records indexed as raw findings, as windowed chunks of the answer, and with a tuned embedding. |
| Context isolation versus token volume as delegation's mechanism | Hold total tokens constant and vary only whether the worker's trace enters the hub's context. |
| Narrow per-lane prefixes versus one broad prefix | Cache-hit *share* over identical traffic under both layouts. The pricing mechanism is documented; this comparison is not. |
| A lane as the unit of attribution | Whether an injected regression localizes faster with lanes split than with one blended agent. |
| Which lookups stay direct on the hub rather than delegated | The same questions with the cheap lookups delegated and with them direct, scored on hub context growth, latency and cost per answer. |
| Model and effort fixed per role | Per-request adaptation against fixed assignment, scored on answer quality per unit cost. |
| Where a compaction threshold belongs | Sweep the threshold on one traffic mix against cold-cache turns and hub context pressure. |

They are reasonable, they work here, and they are unproven. Treat any of them repeated elsewhere as a preference until one of these comparisons exists.
