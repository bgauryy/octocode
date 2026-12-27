# Interpreting historical results

Use this checklist only for a supplied simulation report or trace. Identify the modeled scenario, version, inputs and assumptions. Label any missing information.

- Compare alternatives only when the required work and evidence obligations match. Include failed work, queueing, retries and dropped results. A cheaper incomplete run cannot establish a gain.
- Keep virtual time, estimated tokens, byte counts and assumed costs separate from measured latency, provider usage and actual charges. Report which values were observed, inferred or unknown.
- In recorded traces, preserve event order and correlate each call and result within its agent and span. Exclude raw message bodies and credentials from reports.
- For team coordination, distinguish delivery, receipt in context, completed work and accepted output. A fixed task graph may omit new work, lost acknowledgements, cancellation or restart.
- For compaction, compare what survived the context change and what was lost. Verify recovery on the real harness before recommending a policy.

State which conclusions hold only under the model and which require a live comparison.
