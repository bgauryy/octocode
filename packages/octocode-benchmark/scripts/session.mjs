// One Codex app-server thread per arm. Only the caller chooses the question order.
import { createInterface } from 'node:readline';
import { sessionOverlap } from './overlap.mjs';
import { sessionEvidence, splitUsage } from './metrics.mjs';

const counters = usage => ({
  input: usage.inputTokens,
  cached: usage.cachedInputTokens,
  output: usage.outputTokens,
});

// The provider reports cumulative thread totals, even after a new user turn.
export function sessionUsage() {
  let previous = { input: 0, cached: 0, output: 0 };
  let opening = previous;
  let requests = [];
  const keys = Object.keys(previous);
  return {
    record({ total, last }) {
      const now = counters(total);
      if (keys.every(k => now[k] === previous[k])) return;
      const request = counters(last);
      if (keys.some(k => now[k] !== previous[k] + request[k]))
        throw Error('Incomplete session usage history');
      requests.push(request);
      previous = now;
    },
    finish() {
      const delta = Object.fromEntries(
        keys.map(k => [k, previous[k] - opening[k]])
      );
      delta.uncached = delta.input - delta.cached;
      const summary = splitUsage(delta, requests);
      const result = { ...delta, ...summary, requests };
      opening = previous;
      requests = [];
      return result;
    },
  };
}

export async function runSession({
  child,
  model,
  system,
  role,
  cwd,
  questions,
  save,
  elapsed,
  log,
}) {
  const lines = createInterface({ input: child.stdout })[
    Symbol.asyncIterator
  ]();
  const usage = sessionUsage();
  const overlap = role === 'v20' ? sessionOverlap() : null;
  const evidence = sessionEvidence(overlap);
  let sequence = 0;
  function send(method, params, id) {
    child.stdin.write(`${JSON.stringify({ method, params, id })}\n`);
  }
  async function next() {
    const { value, done } = await lines.next();
    if (done) throw Error('Codex closed before completing the session');
    const message = JSON.parse(value);
    if (message.error) throw Error(message.error.message);
    if (message.method && message.id != null)
      throw Error(`Unexpected server request ${message.method}`);
    return message;
  }
  async function request(method, params) {
    send(method, params, ++sequence);
    for (;;) {
      const event = await next();
      if (event.id === sequence) return event.result;
      observe(event);
    }
  }
  let answer, id, actions, compactions;
  function observe({ method, params }) {
    if (method === 'thread/tokenUsage/updated') {
      log({ id, method, usage: params.tokenUsage });
      usage.record(params.tokenUsage);
    } else if (method === 'item/completed') {
      const item = params.item;
      if (item.type === 'agentMessage') {
        if (item.phase !== 'commentary') answer = item.text;
      } else if (
        [
          'commandExecution',
          'mcpToolCall',
          'contextCompaction',
          'webSearch',
          'fileChange',
        ].includes(item.type)
      ) {
        log({ id, method, item });
        if (item.type === 'contextCompaction') compactions++;
        else if (role === 'gh' && item.type === 'commandExecution')
          actions.push(
            evidence({
              ...item,
              type: 'command_execution',
              exit_code: item.exitCode,
              aggregated_output: item.aggregatedOutput,
            })
          );
        else if (
          role !== 'gh' &&
          item.type === 'mcpToolCall' &&
          item.server === 'source'
        ) {
          actions.push(
            role === 'v19'
              ? { tool: item.tool, status: item.status }
              : evidence({ ...item, type: 'mcp_tool_call' })
          );
        } else throw Error(`Unexpected research action ${item.type}`);
      }
    } else if (
      [
        'error',
        'warning',
        'model/rerouted',
        'thread/compacted',
        'mcpServer/startupStatus/updated',
      ].includes(method)
    ) {
      log({ id, method, params });
      if (method === 'model/rerouted') throw Error('Unexpected model change');
    }
  }
  await request('initialize', {
    clientInfo: { name: 'research_benchmark', version: '1.0' },
  });
  send('initialized', {});
  const started = await request('thread/start', {
    model,
    baseInstructions: system,
    cwd,
    sandbox: role === 'gh' ? 'workspace-write' : 'read-only',
    approvalPolicy: 'never',
    ephemeral: false,
  });
  if (started.model !== model || started.instructionSources?.length)
    throw Error('Unexpected session model or instructions');
  const startupMs = elapsed();
  const turns = [];
  for (const question of questions) {
    id = question.id;
    answer = undefined;
    actions = [];
    compactions = 0;
    const start = elapsed();
    const { turn } = await request('turn/start', {
      threadId: started.thread.id,
      input: [{ type: 'text', text: question.text }],
      effort: 'low',
    });
    for (;;) {
      const event = await next();
      observe(event);
      if (event.method !== 'turn/completed') continue;
      const finished = event.params.turn;
      if (
        finished.id !== turn.id ||
        finished.status !== 'completed' ||
        !answer?.trim()
      )
        throw Error(`Incomplete turn ${id}`);
      const wallMs = elapsed() - start;
      save(`${id}.md`, answer);
      const row = { id, wallMs, actions, compactions, ...usage.finish() };
      if (overlap) row.overlap = overlap.finish();
      turns.push(row);
      save(`${id}.json`, JSON.stringify(row));
      break;
    }
  }
  child.stdin.end();
  return { startupMs, turns };
}
