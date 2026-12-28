// Count observations only. Correctness needs a separate, blinded source check.
import { createHash } from 'node:crypto';
import { diagnose } from './diagnostics.mjs';
import { isDeepStrictEqual } from 'node:util';

// Only counts reach the profile. Keep canonical digests inside one session,
// including the command or full input (cursor, filters and response budget).
function identity(...values) {
  const encoded = JSON.stringify(values, (_, value) =>
    value && typeof value === 'object' && !Array.isArray(value)
      ? Object.fromEntries(
          Object.keys(value)
            .sort()
            .map(k => [k, value[k]])
        )
      : value
  );
  return createHash('sha256').update(encoded).digest('hex');
}

export function sessionEvidence(overlap) {
  const successful = new Set();
  const pending = new Map();
  const pages = new Set();
  return item => {
    let reply;
    const action = diagnose(item, parsed => {
      reply = parsed;
      overlap?.record(item, parsed);
    });
    const shell = item.type === 'command_execution';
    const input = shell ? item.command : item.arguments;
    const request = identity(action.tool, input);
    // Count an issued page once, even if fetching it requires a retry.
    if (!shell) {
      action.followed = Number(pages.delete(request));
      const next = reply?.next;
      if (next?.input?.cursor)
        pages.add(identity(next.tool ?? action.tool, next.input));
    }
    // A provider can ask for a retry via the failed cursor or a new cursor.
    // A failed attempt never establishes that evidence was already delivered.
    const failed = pending.get(request);
    if (failed) for (const key of failed) pending.delete(key);
    action.retry = Number(Boolean(failed));
    action.duplicate = 0;
    if (action.errors) {
      const keys = new Set([request]);
      const rows = Array.isArray(reply?.results) ? reply.results : [];
      for (const row of [reply, ...rows]) {
        const retry = row?.data?.next?.retry;
        if (retry?.tool === action.tool && retry.input)
          keys.add(identity(retry.tool, retry.input));
      }
      for (const key of keys) pending.set(key, keys);
    } else if (action.hasData && !action.cliErrorText) {
      // Preserve nested evidence fields, head SHAs, warnings and page links.
      // Only the expiry on the transport envelope changes independently.
      if (!shell) delete reply.expiresAt;
      const evidence = identity(
        request,
        shell ? item.aggregated_output : reply
      );
      action.duplicate = Number(successful.has(evidence));
      successful.add(evidence);
    }
    return action;
  };
}

export function measure(events, arm) {
  if (!['gh', 'v20'].includes(arm)) throw Error('Unexpected research arm');
  const completed = events.filter(e => e.type === 'turn.completed');
  if (completed.length !== 1 || events.at(-1) !== completed[0])
    throw Error('Expected one complete turn');
  const {
    input_tokens: input,
    cached_input_tokens: cached,
    cache_write_input_tokens: writes = null,
    output_tokens: output,
  } = completed[0].usage;
  if (
    ![input, cached, output].every(n => Number.isSafeInteger(n) && n >= 0) ||
    (writes !== null && (!Number.isSafeInteger(writes) || writes < 0)) ||
    cached > input
  )
    throw Error('Missing or invalid token counts');
  const actions = [];
  const alerts = [];
  const tools = {},
    byTool = {},
    successful = new Map();
  let calls = 0,
    queries = arm === 'gh' ? null : 0,
    evidence = false,
    failed = 0,
    bytes = 0,
    answer;
  for (const { type, item } of events) {
    if (type !== 'item.completed') continue;
    if (item.type === 'agent_message') {
      answer = item.text;
      continue;
    }
    if (item.type === 'reasoning') continue;
    if (arm === 'gh') {
      // A shell action may run a pipeline or a loop. Count the action once,
      // never infer a number of provider requests from this command text.
      const cmd = item.command ?? '';
      if (item.type !== 'command_execution') {
        alerts.push('Unexpected CLI action');
        continue;
      }
      if (/\b(?:octocode-mcp|curl|wget)\s/.test(cmd))
        alerts.push('Review CLI source');
      calls++;
      const action = diagnose(item);
      actions.push(action);
      bytes += action.bytes;
      tools[action.tool] = (tools[action.tool] ?? 0) + 1;
      failed += action.errors;
      // A registry lookup is data, but cannot establish GitHub access.
      evidence ||= action.hasData && action.tool !== 'npm';
      continue;
    }
    if (
      item.type !== 'mcp_tool_call' ||
      item.server !== 'source' ||
      !/^(gh[A-Z]|artifactSearch$)/.test(item.tool)
    ) {
      alerts.push('Unexpected tool or host action');
      continue;
    }
    calls++;
    queries += item.arguments?.queries?.length ?? 1;
    tools[item.tool] = (tools[item.tool] ?? 0) + 1;
    const text = item.result?.content?.map(c => c.text).join('') ?? '';
    bytes += Buffer.byteLength(text);
    const action = diagnose(item);
    actions.push(action);
    if (action.hasData) evidence = true;
    const stats = (byTool[item.tool] ??= {
      calls: 0,
      queries: 0,
      failed: 0,
      repeated: 0,
      bytes: 0,
    });
    const batch = item.arguments?.queries ?? [item.arguments];
    stats.calls++;
    stats.queries += batch.length;
    stats.bytes += Buffer.byteLength(text);
    if (
      item.status !== 'completed' ||
      item.error ||
      !text ||
      item.result.isError ||
      action.errors
    ) {
      failed++;
      stats.failed++;
    } else {
      // Only compare with earlier fully successful batches on the same tool.
      const prior = successful.get(item.tool) ?? [];
      stats.repeated += batch.filter(q =>
        prior.some(p => isDeepStrictEqual(p, q))
      ).length;
      successful.set(item.tool, prior.concat(batch));
    }
  }
  if (!answer?.trim()) throw Error('Missing final answer');
  return {
    arm,
    evidence,
    alerts,
    actions,
    answerBytes: Buffer.byteLength(answer),
    input,
    cached,
    uncached: input - cached,
    writes,
    output,
    calls,
    queries,
    failed,
    bytes,
    tools,
    ...(arm === 'v20' ? { byTool } : {}),
  };
}

export function splitUsage(row, requests) {
  for (const { input, cached, output } of requests) {
    if (
      !Number.isSafeInteger(output) ||
      output < 0 ||
      !Number.isSafeInteger(input) ||
      !Number.isSafeInteger(cached) ||
      cached < 0 ||
      cached > input
    )
      throw Error('Invalid request counters');
  }
  for (const key of ['input', 'cached', 'output']) {
    if (
      !requests.length ||
      requests.reduce((sum, r) => sum + r[key], 0) !== row[key]
    )
      throw Error('Request usage disagrees with turn totals');
  }
  const { input: firstInput, cached: firstCached } = requests[0];
  return {
    requests: requests.length,
    firstInput,
    firstCached,
    firstFresh: firstInput - firstCached,
    laterFresh: row.uncached - (firstInput - firstCached),
  };
}
