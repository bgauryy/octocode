# Proof of concept (POC)

A POC is a short, throwaway run that shows whether a technical claim holds on a real machine: it works, how long it
takes and how good its output is. Sources say what should happen; a POC shows what does.

## When to offer one

Offer a POC when a deciding claim is technical and can be run cheaply: a library, API, tool, model, command,
configuration, algorithm or integration behaves as documented, is fast enough, or produces output of the needed
quality. Skip it when the claim is not executable (pricing, licensing, adoption), when existing execution evidence
already settles it, or when it would need production systems, real user data or credentials the user has not offered.

## Ask first

Never start a POC unasked. Ask the user once, before running anything, with:

| Field | What to state |
|---|---|
| Claim | The one deciding claim it tests and the result that would refute it |
| Run | What it installs, calls or executes, and where |
| Cost | Expected time; money, quota or paid API calls; network access; anything it installs |
| Measures | Works or fails, timing, and the quality check (sample output, error rate, a comparison) |

Offer "run it", "skip it" and "change scope". Without an answer, continue without the POC and record the claim as
unverified by execution.

## Run it

- Smallest code that exercises the claim: one script or a few commands, minutes not hours.
- Work in a `poc/<name>/` folder inside the skill's scratch folder, never the user's project files; pin versions; record the exact commands, versions and machine.
- Measure what was promised: success or failure with the real error, wall time (median of a few runs when timing
  decides) and a quality check on real output, not only an exit code.
- Stop at the first result that settles the claim; never extend a POC into the implementation.
- Release everything it started (processes, servers, containers) and delete installed scratch dependencies when done.

## Report it

A POC result is execution evidence for that environment only. Report the claim, the commands, the versions, what
worked, the measured timing and quality, and what it does not cover (scale, other platforms, edge cases). Mark the
claim `proven`, `contradicted` or `unresolved` by that result, and keep the source evidence beside it.
