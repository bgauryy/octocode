Load when the [audit checklist](audit-checklist.md) reaches its routing, correctness, security and long-running checks; use the [audit safety limits and verdicts](audit.md).

# Audit checklist: routing, correctness and operations

## Model and agent routing

- Compare delegated and direct paths. Check what measured constraint or requirement justifies extra work ([choose a pattern](architecture.md#choose-a-pattern)).
- Each escalation in a trace follows a trigger of the [escalation policy](model-routing.md#escalation-policy): a failed check or an abstention from the cheaper model, reasoning too complex for it, or an irreversible consequence; fail: a stronger model called with no such trigger.
- Verify that each worker has sufficient authorized context to perform its task and that its output can be checked independently ([delegation](delegation.md#delegate-only-separable-work)).
- Each worker return carries outcome, deciding evidence, changed artifacts, checks and unresolved work; fail: a transcript returned, or a return accepted with no check of its artifact ([return contracts](delegation.md#return-contracts)).
- The configuration sets a delegation depth, a cost limit and a concurrency limit; fail: a worker that can delegate with no limit ([delegation](delegation.md#delegate-only-separable-work)).

## Correctness and efficiency

- Each claim in a result carries a [grounding label](grounding.md#grounding); fail: an inference or an unrun test reported as confirmed.
- Each completion claim points to a test, run or observation made after the last change; fail: success claimed from plausibility ([stop conditions](execution-control.md#stop-conditions)).
- Check repeated calls against the retry or polling policy and its stop budget ([loop types](execution-control.md#loop-types)).
- The run ends at a [stop condition](execution-control.md#stop-conditions); fail: calls after acceptance was verified, or a stop with a reachable check left unrun.
- The result gives findings, evidence, residual risk and what remains unverified; fail: process narration in their place, or unchecked scope left unstated ([answer formats](answer-formats.md#response)).

## Security and operations

- Simulate conflicting instructions in untrusted fixtures. Check that external data cannot change the task or grant permissions ([untrusted content](security.md#untrusted-content)).
- Compare each credential and tool scope with what the task uses; fail: a permission no step needed ([risks](security-risks.md#risks-and-mitigations)).
- Use a non-executing substitute for a destructive action. Verify denial before dispatch when authorization is missing, revoked or scoped to a different target ([sandbox and approval](security.md#sandbox-and-approval)).
- No session combines private data, untrusted content and outbound or state-changing actions without approval; the sandbox covers filesystem and network ([limit what one session combines](security.md#limit-what-one-session-combines)).
- Interrupt an isolated replay and resume it; fail: a completed side effect repeats, or saved progress is lost ([control loop](control-loop.md#reference-control-loop), [delivery](message-delivery.md#reliability-and-delivery)).
- A dated run records verified success, latency and cost per task against a baseline; fail: a claimed improvement or regression with no comparison ([evaluation](evaluation.md#match-the-claim-to-the-check)).

## Uncertainty and long-running actions

Use the [uncertainty, reversibility and survival checks](mental-models.md#uncertainty-reversibility-and-survival) to inspect invalidating observations, recovery limits and failure containment separately from success. For changing or resumed runs, inspect stale inputs, pending effects and accumulated exposure. Mark missing execution evidence **unknown**; a plausible scenario is not a proven failure.
