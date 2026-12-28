Load when checking code quality, change risk, retest scope or migration order from a saved graph.

# Code-quality checks and multi-query flows

## Counterchecks for agents

- Start at `region ENTRY TARGET`. Run the `countercheck` query under `next` to remove one required file under the same filters. A bypass weakens the claim. No route speaks only for the saved model.
- Compare `cycle --count` with `cycle --eager --count`. Inspect deferred and type-only edges before diagnosing a startup loop. Check `impact FILE depth 2 --tests` at each depth and verify an incoming witness before widening test scope.
- Follow a partial caller result with `next.confirm`. A reference to a handler table can identify a registration. Read the dispatch site and selected operation. Keep live answers separate from historical evidence.
- Rank structural leads with `critical functions`. Measure actual CPU stacks with `hot paths` on a matching recorded workload. Neither rank establishes dead code.

## Code-quality checks

Start with `overview` to check the scope and find a group. Batch independent questions in one load (`--stdin`). For current code, refresh first. Report the decision, the cited lines behind it, the missing evidence and the next check.

| Check | Ask | Signal | Next step |
|---|---|---|---|
| Critical functions to test first | <!-- graph-example: query -->`critical functions 30` | High PageRank or many transitive callers | `callers <fn> --tests`: `stats.testCalls` counts its callers in test files; zero means no direct test caller was observed in scope |
| Choke points | <!-- graph-example: query -->`top betweenness 10`, <!-- graph-example: query -->`critical points` | One file carries many routes or holds a part together | <!-- graph-example: query -->`about <file>`; inspect the routes and test the contract before changing the interface |
| Potentially mixed responsibilities | <!-- graph-example: query -->`top inweight 20`, <!-- graph-example: query -->`about <file>` | Heavy use plus many declarations whose callers sit in different communities | Check whether callers use disjoint APIs before proposing a split |
| Cycles | <!-- graph-example: query -->`cycle <file>`, <!-- graph-example: query -->`order <file> --imports` | A set that must move together; ring rows carry each hop's weight | Read the ring and check which edge can move without changing initialization order |
| Stability violations | Read `data.json` field `metrics.packages`; `diff` flags `againstStability` | A low-instability package depends on a higher-instability one | Check the intended dependency direction and actual change history |
| Change risk | <!-- graph-example: query -->`impact <file> depth 3`, <!-- graph-example: query -->`critical path <file> --up` | Many dependents or a long chain above | Run the tests on that chain first |
| Layering | `model.json` layers, then <!-- graph-example: cli -->`octocode-graph render --data <data.json>` | `upward_imports` in the brief | Read each upward import at its line |
| Dead code candidates | <!-- graph-example: query -->`about <file>` (0 dependents), native `issues` | No dependents and not an entry point | Confirm with `lspSearch` references; dynamic loading is invisible |
| Module boundaries | <!-- graph-example: query -->`community <file>` | Low purity: the community spans chunks | Compare with the packages a change touches |
| Architecture rule ("the CLI reaches storage only through the service layer") | <!-- graph-example: query -->`path <cli-file> <store-file> --avoid <service-dir>` | A route found: the rule is broken at each cited hop | Fix the crossing import, or record an allowed exception in `model.json` |
| A critical flow | <!-- graph-example: query -->`region <entry> <outcome>` (files) or `region <a#fn> <b#fn>` (functions) | `mustPass` steps: checkpoints on every modeled route | Look for a bypass with `path --avoid` and verify actual execution with a trace |

## Flows that need more than one query

| Question | Flow |
|---|---|
| What should we retest? | `impact <file...> depth 2` lists dependents; `impact <file> --tests` adds the tests that reach it. Native `impact` with `changed` or `since: "main"` lists `testsToRun` and `affectedEntrypoints`. Record actual coverage or a test run separately. |
| Which seed reaches a consumer? | One `impact a b depth 2` gives each file its minimum distance from any seed; ask one query per seed over `--stdin` to attribute it. |
| Fewest boundaries or strongest coupling? | `path a b --hops` against `path a b` ([path](query-walks.md)): a strongly coupled route can be longer. Keep the same filters for both. |
| What should move together? | `cycle <file> --imports`, then <!-- graph-example: query -->`order <file> --imports`: condensation groups each strongly connected set; read the crossing witnesses before choosing the first group to move. |
| Did two modules evolve together? | Native `cochange` on a file gives commit coupling; compare it with direct imports, and with `diff` across builds for structure. |
| Is a hotspot slow, untested or on a mandatory path? | Attach a [provider](providers.md) (coverage, control flow, traces) and `trace test:<id> COVERS` or `trace workload:<name> OBSERVED EXECUTES_FILE`. Mandatory-path claims need control-flow evidence. |

Native detectors run on one snapshot scope with `graphQuery` `issues`: [operations](operations.md) lists them, and [read the rows](build-and-read.md#read-the-rows) says how to check a finding.

Rows are evidence candidates: before a claim, confirm each as [evidence](evidence.md) says.
