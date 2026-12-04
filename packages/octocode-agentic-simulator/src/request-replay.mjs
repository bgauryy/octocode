import { createHash } from 'node:crypto';

const fields = [
  'agent',
  'span',
  'model',
  'stream',
  'messages',
  'tools',
  'raw',
  'usage',
];

function canonical(value) {
  if (Array.isArray(value)) return value.map(canonical);
  if (value && typeof value === 'object')
    return Object.fromEntries(
      Object.keys(value)
        .sort()
        .map(key => [key, canonical(value[key])])
    );
  return value;
}

function fingerprint(value) {
  return createHash('sha256')
    .update(JSON.stringify(canonical(value)) ?? 'undefined')
    .digest('hex');
}

/**
 * Compare complete normalized request snapshots from a capture and an offline
 * rerun. Preserve array order and skip object key order. Report hashes instead
 * of returning prompt or tool result bodies.
 * @param {any} expectedTrace
 * @param {any} rerunTrace
 */
export function compareRequestReplay(expectedTrace, rerunTrace) {
  for (const trace of [expectedTrace, rerunTrace]) {
    if (
      trace?.cut ||
      !Array.isArray(trace?.requests) ||
      trace.requests.length === 0
    )
      throw new Error('Request replay needs two nonempty, uncut traces');
    for (const request of trace.requests)
      if (
        !Array.isArray(request?.messages) ||
        !Array.isArray(request.tools) ||
        !request.raw ||
        typeof request.raw !== 'object'
      )
        throw new Error(
          'Each request needs messages, tools, and a captured wire body'
        );
  }
  const expected = expectedTrace.requests;
  const actual = rerunTrace.requests;
  for (
    let index = 0;
    index < Math.max(expected.length, actual.length);
    index++
  ) {
    if (!expected[index] || !actual[index])
      return {
        match: false,
        index,
        field: 'request-count',
        expected: expected.length,
        actual: actual.length,
      };
    for (const field of fields) {
      const left = fingerprint(expected[index][field]);
      const right = fingerprint(actual[index][field]);
      if (left !== right)
        return {
          match: false,
          index,
          field,
          expectedHash: left,
          actualHash: right,
        };
    }
  }
  return { match: true, compared: actual.length };
}

/**
 * Replay the full captured model context independently for each agent/span.
 * Usage remains the observed estimate or measurement supplied by the capture.
 * @param {any} trace
 */
export function* replayRequestContexts(trace) {
  if (
    trace?.cut ||
    !Array.isArray(trace?.requests) ||
    trace.requests.length === 0
  )
    throw new Error('Context replay needs a nonempty, uncut trace');
  const contexts = new Map();
  for (const [index, request] of trace.requests.entries()) {
    if (!Array.isArray(request?.messages) || !Array.isArray(request.tools))
      throw new Error(`Request ${index} needs messages and tools`);
    const agent = request.agent ?? null;
    const span = request.span ?? null;
    if (
      (agent !== null && typeof agent !== 'string') ||
      (span !== null && typeof span !== 'string')
    )
      throw new Error(
        `Request ${index} needs a string agent and span when provided`
      );
    const key = JSON.stringify([agent, span]);
    const current = request.messages.map(fingerprint);
    const previous = contexts.get(key) ?? [];
    let retainedPrefix = 0;
    while (
      retainedPrefix < previous.length &&
      retainedPrefix < current.length &&
      previous[retainedPrefix] === current[retainedPrefix]
    )
      retainedPrefix++;
    contexts.set(key, current);
    yield {
      index,
      agent,
      span,
      retainedPrefix,
      removed: previous.length - retainedPrefix,
      added: current.length - retainedPrefix,
      messages: structuredClone(request.messages),
      tools: structuredClone(request.tools),
      usage: structuredClone(request.usage ?? null),
    };
  }
}
