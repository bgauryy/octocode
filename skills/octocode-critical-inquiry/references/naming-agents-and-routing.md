Load when naming autonomous agents, verifiers, routers, handoff relays or compact CLI/package commands without colliding with standard SDK keywords.

# Non-English Naming Guide: Agents, Orchestration & Shortlist

## 3. Strong "Agent / Doer / Discerner" Persona Words (Non-English)

English `agent`, `worker` and `runner` are saturated across every SDK; these terms natively denote an autonomous actor, proxy or judge without colliding with `Agent` base classes.

| Word | Language | English Representation | Why It Beats the English Equivalent |
| :--- | :--- | :--- | :--- |
| **`Karta`** | Sanskrit (`कर्तृ` / `कर्ता`) | The autonomous doer; grammatical/causal agent | Root grammatical term for *the agent that initiates an action* — short, memorable, zero overlap with `agent`. |
| **`Wakil`** | Arabic (`وكيل`) | Authorized proxy, steward, entrusted representative | Captures *bounded agency* — trusted to execute on the user's behalf within defined authority, richer than `proxy`. |
| **`Krites`** | Classical Greek (`κριτής`) | Judge, evaluator, discerner | Two syllables; avoids negative "critic" connotations while keeping the root of *criterion* (deciding by a strict standard). |
| **`Takumi`** | Japanese (`匠`) | Master artisan, domain specialist | More evocative than `SpecialistSubagent` — signals deep, deterministic craft in a narrow domain. |
| **`Daiko`** | Japanese (`代行`) | Proxy execution; acting on another's behalf | Five letters (`daiko`); means *executing a task in place of the principal* — ideal for background/sandboxed subagent runners. |
| **`Duta`** | Sanskrit (`दूत`) | Dispatched envoy, messenger between realms | Four letters (`duta`); clean, lightweight name for an inter-process or A2A protocol courier. |

## 4. Reassigning, Switching & Orchestration Words (Non-English)

Reassignment, routing and handoff identifiers that avoid reserved language keywords (`switch`) and generic `Router` / `Dispatcher` names:

| Word | Language | English Representation | Why It Beats the English Equivalent |
| :--- | :--- | :--- | :--- |
| **`Relais`** | French | Relay station; fresh runner taking over workload | Visually close to English *relay* yet distinct as a package identifier; captures context-window handoff cleanly. |
| **`Weiche`** | German | Railway track switch / junction point | Avoids reserved keyword `switch`; names a physical railway junction diverting a heavy workload onto a new track. |
| **`Aiguilleur`** | French | Railway switchman / air-traffic router | Names *the intelligent operator working the switches* rather than a passive mechanical `router`. |
| **`Tenkan`** | Japanese (`転換`) | Pivot, context switch, directional reassignment | Crisp two-syllable engineering/martial-arts term for redirecting momentum onto a new line during adaptive replanning. |
| **`Sutradhara`** | Sanskrit (`सूत्रधार`) | "Thread-holder" — stage director coordinating actors | Ties together execution *threads* and specs (`Sutra`) under one coordinator vs. 12-letter overused `orchestrator`. |

## 5. Quick CLI & Package Shortlist (3–5 Letters)

- **`rao`** (Catalan — *reason/logic*): Fastest 3-letter CLI command.
- **`aql`** (Arabic — *tethered intellect*): Reads like a native query/reasoning DSL.
- **`nous`** (Greek — *first-principles intellect*): Cleanest 4-letter core engine name.
- **`hetu`** (Sanskrit — *logical proof ground*): Ideal for root-cause analysis and debugging.
- **`vett`** (Old Norse — *sound wit/judgment*): Doubles visually as "vetting" code or claims.
- **`tarka`** (Sanskrit — *counterfactual testing*): Punchy name for a critic/verifier loop.
- **`svara`** (Aramaic — *pure deduction*): Distinct 5-letter name for zero-shot reasoning.
- **`razum`** (Slavic — *rational mind*): Bridges *reason* and *resume* in 5 letters.
- **`karta`** (Sanskrit — *autonomous doer*): Direct replacement for `agent` or `worker`.
- **`daiko`** (Japanese — *proxy execution*): Clean handle for delegated subagents.
