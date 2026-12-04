import { Simulator } from './engine.mjs';
import { replayRequestContexts } from './request-replay.mjs';

/**
 * Schedule captured requests using an explicit one-to-one mapping.
 * @param {any} flow
 * @param {any} trace
 * @param {{task: string, agent: string}[]} bindings
 * @param {{allowEstimated?: boolean}} [options]
 */
export function replayScheduledRequests(
  flow,
  trace,
  bindings,
  { allowEstimated = false } = {}
) {
  const frames = Array.from(
    replayRequestContexts(trace),
    ({ messages, tools, ...frame }) => ({
      ...frame,
      messageCount: messages.length,
      toolCount: tools.length,
    })
  );
  if (!Array.isArray(bindings) || bindings.length !== frames.length)
    throw new Error(
      'Bind every captured request to exactly one graph model task'
    );
  const nodes = new Map(flow.nodes.map(node => [node.id, node]));
  const inputs = new Map();
  for (const [index, frame] of frames.entries()) {
    const binding = bindings[index];
    const node = nodes.get(binding?.task);
    if (
      !node ||
      node.type !== 'llm' ||
      node.agentPool ||
      inputs.has(node.id) ||
      frame.agent !== binding.agent
    )
      throw new Error(`Invalid or ambiguous binding for request ${index}`);
    const usage = frame.usage;
    if (
      !Number.isSafeInteger(usage?.promptTokens) ||
      usage.promptTokens < 0 ||
      (usage.estimated !== false &&
        !(allowEstimated && usage.estimated === true))
    )
      throw new Error(
        `Request ${index} needs observed prompt usage or explicit estimate opt-in`
      );
    if (
      usage.cachedTokens !== undefined &&
      (!Number.isSafeInteger(usage.cachedTokens) ||
        usage.cachedTokens < 0 ||
        usage.cachedTokens > usage.promptTokens)
    )
      throw new Error(`Request ${index} has invalid cached usage`);
    inputs.set(node.id, {
      input: usage.promptTokens,
      cached: usage.cachedTokens,
    });
  }
  const sim = new Simulator(flow, inputs).run();
  const attemptsByTask = new Map();
  for (const span of sim.spans) {
    if (span.kind !== 'llm' || !inputs.has(span.task)) continue;
    const attempts = attemptsByTask.get(span.task) ?? [];
    attempts.push({
      start: span.start,
      end: span.end,
      status: span.status,
      input: span.input,
      cached: span.hit,
    });
    attemptsByTask.set(span.task, attempts);
  }
  const scheduled = frames.map((frame, index) => ({
    ...frame,
    task: bindings[index].task,
    attempts: attemptsByTask.get(bindings[index].task) ?? [],
  }));
  return { status: sim.status, scheduled, findings: sim.findings };
}
