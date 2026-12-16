Load when dispatching a diverger or a critic. Other briefs: [gatherer](brief-gatherer.md), [debaters and judge](briefs-debate.md). A brief carries the decision and constraints, and a gatherer writes a [claim ledger](claim-ledger.md). Who sees what and what you recheck: [workers](workers.md).

# Worker briefs: diverger and critic

## Diverger brief

One pass of [exploration](phases.md#understand-and-diverge): its own lens, persona or constraint, in a fresh context containing only the shared frame and its assignment ([why](method-evidence.md#independent-passes)). A same-context fallback is a separate perspective, not an independent pass.

```text
Objective: generate options for <decision>; you do not research, rank or choose.
Frame: <decision, constraints, success criteria, permitted evidence, deciding facts with locations, what the user ruled out>.
Your pass: <pass name>: <lens question>, thinking as <persona or under constraint>.
Ownership: <run>/passes/<pass>.jsonl; write only this file and spawn no actors.

List ideas, then revise until the options differ in how they work. For an evidence-backed comparison, include the assumption that matters most for each option. Omit claim for ideas only.
Do not read other passes, search results or earlier option lists: they anchor yours.
Write one JSON line per option:
  {"id":"<pass initial><n>","pass":"<pass name>","origin":"yours","option":"<short name>","claim":"<what must be true for it to win>"}
Return: the file path, and the option whose feasibility you doubt most, with why.
```

## Critic brief

Dispatch when the [workers](workers.md) table says to; one critic may cover several directions, and it never gathered the evidence it checks ([independence](judging.md#independence-and-incentives)).

```text
Review <conclusion and verified ledger> before reading others' verdicts.
Look for overclaims, incentives, mismatched conditions, shared sources, weak baselines and counterevidence. Name the strongest rival option and the constraint that could reverse the choice. For formal proof, check premises and proof obligations.
Return material issues with claim references, consequence and repair, plus the strongest objection and earned confidence. Reopen supplied evidence at its exact location. Public evidence needs an opened URL and a verified quote; label unchecked gaps.
```
