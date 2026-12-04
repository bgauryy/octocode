const eventKinds = new Set([
  'model_tool_call',
  'answer',
  'tool_exec',
  'tool_error',
  'skill_load',
  'memory_read',
  'memory_write',
  'spawn',
  'report',
  'compaction',
  'cut',
  'guard',
]);

const validCount = value => Number.isSafeInteger(value) && value >= 0;

/** Inspect an Octocode agentic-testkit Trace.toJSON() result without altering its messages.
 * Counts only supplied usage; absent usage is reported as unknown, never estimated here.
 * @param {any} trace
 */
export function inspectHarnessTrace(trace) {
  if (!trace || typeof trace !== 'object' || Array.isArray(trace))
    throw new Error('Expected an agentic-testkit trace object');
  if (!Array.isArray(trace.requests) || !Array.isArray(trace.events))
    throw new Error('Trace needs requests and events arrays');
  const calls = new Set();
  const results = new Set();
  const duplicateCallIds = new Set();
  const duplicateResultIds = new Set();
  const outOfOrderResults = new Set();
  const contexts = new Map();
  let observedPromptTokens = 0;
  let estimatedPromptTokens = 0;
  let observedCompletionTokens = 0;
  let estimatedCompletionTokens = 0;
  let observedCachedTokens = 0;
  let estimatedCachedTokens = 0;
  let unknownCacheRequests = 0;
  let unknownUsage = 0;
  let requestBytes = 0;
  const models = new Set();
  for (const [index, request] of trace.requests.entries()) {
    if (
      !request ||
      typeof request !== 'object' ||
      !Array.isArray(request.messages)
    )
      throw new Error(`Request ${index} needs an ordered messages array`);
    for (const key of ['span', 'agent'])
      if (request[key] != null && typeof request[key] !== 'string')
        throw new Error(`Request ${index} needs a string ${key}`);
    const requestCalls = new Set();
    const requestResults = new Set();
    const resultsBeforeLocalCall = new Set();
    const requestScope = JSON.stringify([
      request.span ?? '',
      request.agent ?? '',
    ]);
    for (const [messageIndex, message] of request.messages.entries()) {
      if (
        !message ||
        !['system', 'user', 'assistant', 'tool'].includes(message.role)
      )
        throw new Error(
          `Request ${index} message ${messageIndex} has an invalid role`
        );
      if (
        message.tool_calls !== undefined &&
        (message.role !== 'assistant' || !Array.isArray(message.tool_calls))
      )
        throw new Error(
          `Request ${index} message ${messageIndex} has invalid tool calls`
        );
      for (const call of message.tool_calls ?? []) {
        if (typeof call?.id !== 'string' || !call.id)
          throw new Error(`Request ${index} has a tool call without an ID`);
        const scopedId = JSON.stringify([requestScope, call.id]);
        if (requestCalls.has(call.id)) duplicateCallIds.add(scopedId);
        if (resultsBeforeLocalCall.has(call.id))
          outOfOrderResults.add(scopedId);
        calls.add(scopedId);
        requestCalls.add(call.id);
      }
      if (message.role === 'tool') {
        if (typeof message.tool_call_id !== 'string' || !message.tool_call_id)
          throw new Error(
            `Request ${index} message ${messageIndex} has a tool result without an ID`
          );
        const scopedId = JSON.stringify([requestScope, message.tool_call_id]);
        if (requestResults.has(message.tool_call_id))
          duplicateResultIds.add(scopedId);
        results.add(scopedId);
        if (!requestCalls.has(message.tool_call_id)) {
          resultsBeforeLocalCall.add(message.tool_call_id);
          if (!calls.has(scopedId)) outOfOrderResults.add(scopedId);
        }
        requestResults.add(message.tool_call_id);
      }
    }
    const bytes = validCount(request.bytes) ? request.bytes : 0;
    requestBytes += bytes;
    if (typeof request.model === 'string') models.add(request.model);
    const usage = request.usage;
    const validUsage =
      validCount(usage?.promptTokens) &&
      validCount(usage?.completionTokens) &&
      typeof usage?.estimated === 'boolean';
    const validCacheUsage =
      validUsage &&
      validCount(usage.cachedTokens) &&
      usage.cachedTokens <= usage.promptTokens;
    if (!validCacheUsage) unknownCacheRequests++;
    else if (usage.estimated) estimatedCachedTokens += usage.cachedTokens;
    else observedCachedTokens += usage.cachedTokens;
    if (!validUsage) unknownUsage++;
    else if (usage.estimated) {
      estimatedPromptTokens += usage.promptTokens;
      estimatedCompletionTokens += usage.completionTokens;
    } else {
      observedPromptTokens += usage.promptTokens;
      observedCompletionTokens += usage.completionTokens;
    }
    const key = JSON.stringify([request.span ?? '', request.agent ?? '']);
    const context = contexts.get(key) ?? {
      span: request.span ?? '',
      agent: request.agent ?? '',
      requests: 0,
      bytes: 0,
      observedPromptTokens: 0,
      estimatedPromptTokens: 0,
      observedCompletionTokens: 0,
      estimatedCompletionTokens: 0,
      observedCachedTokens: 0,
      estimatedCachedTokens: 0,
      unknownCacheRequests: 0,
      unknownUsage: 0,
    };
    context.requests++;
    context.bytes += bytes;
    if (!validUsage) context.unknownUsage++;
    else if (usage.estimated) {
      context.estimatedPromptTokens += usage.promptTokens;
      context.estimatedCompletionTokens += usage.completionTokens;
    } else {
      context.observedPromptTokens += usage.promptTokens;
      context.observedCompletionTokens += usage.completionTokens;
    }
    if (!validCacheUsage) context.unknownCacheRequests++;
    else if (usage.estimated)
      context.estimatedCachedTokens += usage.cachedTokens;
    else context.observedCachedTokens += usage.cachedTokens;
    contexts.set(key, context);
  }

  const eventCounts = {};
  let inferredEvents = 0;
  let explicitCompactions = 0;
  let inferredCompactions = 0;
  for (const [index, event] of trace.events.entries()) {
    if (!event || !eventKinds.has(event.kind))
      throw new Error(`Event ${index} has an unsupported kind`);
    eventCounts[event.kind] = (eventCounts[event.kind] ?? 0) + 1;
    const inferred = event.data?.inferred === true;
    if (inferred) inferredEvents++;
    if (event.kind === 'compaction') {
      if (inferred) inferredCompactions++;
      else explicitCompactions++;
    }
  }

  const displayId = scopedId => {
    const [scope, id] = JSON.parse(scopedId);
    const [span, agent] = JSON.parse(scope);
    return { span, agent, id };
  };
  const callIds = calls;
  const resultIds = results;
  return {
    source: 'octocode-agentic-testkit',
    requests: trace.requests.length,
    events: trace.events.length,
    spans: Array.isArray(trace.spans) ? trace.spans.length : null,
    agents: [...contexts.values()].sort(
      (a, b) => a.span.localeCompare(b.span) || a.agent.localeCompare(b.agent)
    ),
    models: [...models].sort(),
    requestBytes,
    tokenUsage: {
      observedPromptTokens,
      estimatedPromptTokens,
      observedCompletionTokens,
      estimatedCompletionTokens,
      observedCachedTokens,
      estimatedCachedTokens,
      unknownCacheRequests,
      unknownRequests: unknownUsage,
    },
    eventCounts,
    inferredEvents,
    compactions: {
      explicit: explicitCompactions,
      inferred: inferredCompactions,
    },
    toolProtocol: {
      calls: calls.size,
      results: results.size,
      unmatchedCalls: [...callIds]
        .filter(id => !resultIds.has(id))
        .map(displayId),
      unmatchedResults: [...resultIds]
        .filter(id => !callIds.has(id))
        .map(displayId),
      duplicateCallIds: [...duplicateCallIds].map(displayId),
      duplicateResultIds: [...duplicateResultIds].map(displayId),
      outOfOrderResults: [...outOfOrderResults].map(displayId),
    },
    probes: Array.isArray(trace.probes) ? [...trace.probes] : [],
    cut: trace.cut === true,
  };
}
