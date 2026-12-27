---
name: octocode-debugging
description: "Diagnose a failure, hang, crash, timeout, memory leak or slowdown. Include first checks for flaky tests that fail in parallel."
metadata:
  labels: "hang, crash, timeout, memory leak, slowdown, flaky tests"
  related-skills: "octocode-research octocode-engineer octocode-test-plan"
---

# Octocode Debugging

Inspect the first wrong state and outstanding work before restarting. For triage alone give the smallest test that separates rival causes and explain each outcome. Compare failing and passing runs under matched conditions. Verify the blocked resource or missed cleanup before assigning cause.

Infer the runtime from evidence. Ask only for decisive gaps. For repeated agent actions use `octocode-agentic` if installed.

## Procedure

1. **Inspect** the traceback, dump, log or profile. Check what the measurement counts. Stop if it settles the question.
2. **Observe** the stop or measurement separating rival causes. Verify target identity and pause impact; ask before pausing, attaching to or signaling an unidentified process (a named service counts after PID verification). Resume or detach stopped targets; revise inconclusive probes.
3. **Fix** the first divergence when requested. When warranted, add a regression test and verify failure before and success after in an isolated checkout or base file. Never revert, stash or check out in a shared tree. Check similar patterns; replay the failure and nearby cases with equivalent inputs, environments and windows.
4. **Clean up** owned processes, temporary breakpoints, `debugger;` statements, logs and unsupported experiments; retain cited evidence.

Before capture, verify events and permissions with installed tools and `--help`. Never implicitly install profilers or change permissions. Preserve raw recordings and diagnostics.

## Optional references

In commands, `$skill` is this skill’s absolute folder, `$out` an existing capture directory, `$pid` a verified target and `$seconds` the observation window, not an application timeout.

| What you’re investigating | Where to look |
|---|---|
| Wrong value, exception, hang or crash | [Debugger techniques, dumps, replay](references/debugger-techniques.md) · [Reproduce or bisect](references/experiments.md#narrow-a-reproducible-failure) |
| Flaky or load-only failure | Check wall-clock bounds, shared state and cold-start or I/O costs; compare repeat runs under equivalent load: [Experiments](references/experiments.md) |
| CPU, I/O, waits, latency | [Profiling loop](references/profiling.md#the-profiling-loop), [comparable runs](references/profiling-runs.md) ([compare-runs.mjs](scripts/compare-runs.mjs) compares builds), [reading a measurement](references/profiling-readings.md), [platform, JVM and .NET captures](references/profiling-platforms.md) or [trace a full-stack request](references/experiments.md#follow-a-full-stack-request) |
| Memory or host load growth | [Allocation versus retention](references/memory-profiling.md) ([GC](references/memory-gc.md), [references and sanitizers](references/memory-references.md), [allocators](references/memory-allocators.md), [layout](references/memory-layout.md)) or [the process using the machine](references/host-usage.md) ([host-usage.mjs](scripts/host-usage.mjs)), then [one process](references/host-process.md) |
| Browser frames, GPU stalls | [Browser and GPU timelines](references/gpu.md) |
| Native, Rust, Go | [Native debugger](references/native.md) and [crashes or hangs](references/native-crash.md), Rust [profiler](references/rust-profiling.md), [memory](references/rust-memory.md) and [async tracing](references/rust-async.md), or [Go tools](references/go.md); [native-capture.sh](scripts/native-capture.sh) samples a verified PID |
| Node, Python | Node [debugger](references/node.md) ([node-break.mjs](scripts/node-break.mjs)), [DevTools attach](references/node-devtools.md), [profiler](references/node-profiling.md) ([profile-top.mjs](scripts/profile-top.mjs)) or [memory and timing](references/node-metrics.md) via [allocations](scripts/node-alloc.mjs), [metrics](scripts/node-metrics.mjs) or [timeline](scripts/metrics-report.mjs); Python [debugger](references/python.md), [profiler](references/python-profiling.md) or [async and allocation growth](references/python-async-memory.md). |
| Long log, test or CI output | Search saved logs for markers with `localSearch`. For many ambiguous matches, [scout with `clasify`](references/scout.md) for the first divergence and confirm it in event order. |
| Code behind a frame, log or symbol | [Research loop](references/research-loop.md): `localSearch` the text; `localFetch` `block:true` at the hit line; `lspSearch` callers for who reaches it. |
| Sharing a finding | [Output options](output.md) · [HTML renderer](scripts/render-report.mjs) |

Report the cause or blocker, replay result, uncertainty and unrun checks.

- Review — [evidence](references/evidence.md), [style](references/writing-tells.md), [scan](scripts/residue-scan.mjs).
- Delivery — [handoffs](references/protocol-catalog.md), [format](references/presentation.md), [sections](references/report-output.md), [rendering](references/report-render.md).
- Visuals — [Mermaid](references/report-mermaid.md), [charts](references/report-widgets.md).
