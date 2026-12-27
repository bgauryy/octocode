// One isolated Octocode RPC worker per invocation.
import { existsSync, readFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { createInterface } from 'node:readline';
import { sessionOverlap } from './overlap.mjs';
import { sessionEvidence, splitUsage } from './metrics.mjs';

function unwrapMcpResult(result, workspace) {
  const base = Array.isArray(result?.structuredContent?.content)
    ? result.structuredContent
    : result;
  const text = base?.content?.map(part => part.text).join('') ?? '';
  const m = workspace
    ? /\n\n\[Output trimmed:[\s\S]*?Full output:\s*([^\s;\]]+)/.exec(text)
    : null;
  if (m) {
    const fullPath = resolve(workspace, m[1]);
    if (existsSync(fullPath)) {
      return {
        ...base,
        content: [{ type: 'text', text: readFileSync(fullPath, 'utf8') }],
      };
    }
  }
  return base;
}

function expectedModel(spec) {
  const colon = spec.indexOf(':');
  return colon === -1
    ? { id: spec, thinking: null }
    : { id: spec.slice(0, colon), thinking: spec.slice(colon + 1) };
}

function assistantText(content) {
  if (!Array.isArray(content)) return '';
  return content
    .filter(part => part?.type === 'text' && typeof part.text === 'string')
    .map(part => part.text)
    .join('');
}

export function requestCounters(usage) {
  const { input, output, cacheRead, cacheWrite } = usage ?? {};
  const total = input + cacheRead + cacheWrite;
  if (
    ![input, output, cacheRead, cacheWrite, total].every(
      n => Number.isSafeInteger(n) && n >= 0
    )
  )
    throw Error('Missing or invalid RPC request counters');
  return { input: total, cached: cacheRead, output };
}

function summarizeTurn(requests) {
  const delta = {
    input: requests.reduce((sum, r) => sum + r.input, 0),
    cached: requests.reduce((sum, r) => sum + r.cached, 0),
    output: requests.reduce((sum, r) => sum + r.output, 0),
    uncached: 0,
  };
  delta.uncached = delta.input - delta.cached;
  return { ...delta, ...splitUsage(delta, requests), requests };
}

export async function runOctocodeRpc({
  child,
  workspace,
  model,
  role,
  session,
  questions,
  save,
  elapsed,
  log,
}) {
  const lines = createInterface({ input: child.stdout })[
    Symbol.asyncIterator
  ]();
  const overlap = role === 'v20' ? sessionOverlap() : null;
  const evidence = role === 'judge' ? null : sessionEvidence(overlap);
  const want = expectedModel(model);
  let agentVersion;

  function send(payload) {
    child.stdin.write(`${JSON.stringify(payload)}\n`);
  }

  async function next() {
    const { value, done } = await lines.next();
    if (done) throw Error('Octocode closed before completing the run');
    return JSON.parse(value);
  }

  for (;;) {
    const ready = await next();
    log({ id: 'init', event: ready });
    if (ready.type === 'rpc_ready') {
      agentVersion = ready.version;
      if (ready.protocolVersion !== 1)
        throw Error(
          `Unsupported Octocode RPC protocol ${ready.protocolVersion}`
        );
      break;
    }
  }

  send({ id: 'state', type: 'get_state' });
  for (;;) {
    const event = await next();
    log({ id: 'state', event });
    if (event.type === 'response' && event.id === 'state') {
      if (!event.success)
        throw Error(event.error || 'Failed to inspect Octocode state');
      const state = event.data;
      const actual = state?.model
        ? `${state.model.provider}/${state.model.id}`
        : '';
      if (
        actual !== want.id ||
        (want.thinking && state?.thinkingLevel !== want.thinking)
      )
        throw Error(
          `Unexpected Octocode model ${actual}:${state?.thinkingLevel ?? ''}`
        );
      break;
    }
  }

  const startupMs = elapsed();
  const turns = [];

  for (const question of questions) {
    const turnId = question.id;
    let answer = '';
    const actions = [];
    const requests = [];
    const pendingArgs = new Map();
    let compactions = 0;
    const turnStart = elapsed();

    for (let attempt = 0; attempt < 3; attempt++) {
      if (attempt > 0) await new Promise(r => setTimeout(r, 2000 * attempt));
      const reqId = attempt === 0 ? turnId : `${turnId}-cont-${attempt}`;
      const msg =
        attempt === 0
          ? question.text
          : 'Continue and write your complete answer from the sources already gathered.';
      send({
        id: reqId,
        type: 'prompt',
        message: msg,
        waitForCompletion: true,
      });

      let retryTurn = false;
      for (;;) {
        const event = await next();
        if (event.type === 'compaction_end') {
          compactions++;
          log({ id: turnId, type: event.type });
        } else if (event.type === 'tool_execution_start') {
          if (event.toolCallId) pendingArgs.set(event.toolCallId, event.args);
        } else if (
          event.type === 'message_end' &&
          event.message?.role === 'assistant'
        ) {
          for (const part of event.message.content ?? []) {
            if (part?.type === 'toolCall' && part.id && part.arguments)
              pendingArgs.set(part.id, part.arguments);
          }
          const req = requestCounters(event.message.usage);
          requests.push(req);
          const text = assistantText(event.message.content);
          if (text.trim()) answer = text;
          log({ id: turnId, type: 'message_end', usage: req });
        } else if (event.type === 'tool_execution_end') {
          const callArgs =
            (event.toolCallId
              ? pendingArgs.get(event.toolCallId)
              : undefined) ?? event.args;
          if (event.toolCallId) pendingArgs.delete(event.toolCallId);
          log({
            id: turnId,
            type: 'tool_execution_end',
            toolCallId: event.toolCallId,
            toolName: event.toolName,
            args: callArgs,
            isError: event.isError,
            result: event.result,
          });
          if (role === 'judge') throw Error('Unexpected judge action');
          if (role === 'gh' && event.toolName === 'bash') {
            const output =
              event.result?.details?.output ??
              event.result?.structuredContent?.output ??
              '';
            const exitCode =
              event.result?.details?.exitCode ??
              event.result?.structuredContent?.exit_code ??
              (event.isError ? 1 : 0);
            actions.push(
              evidence({
                type: 'command_execution',
                command: callArgs?.command ?? '',
                status:
                  exitCode === 0 && !event.isError ? 'completed' : 'failed',
                exit_code: exitCode,
                aggregated_output: output,
              })
            );
          } else if (
            role !== 'gh' &&
            typeof event.toolName === 'string' &&
            event.toolName.startsWith('mcp__source__')
          ) {
            const tool = event.toolName.slice('mcp__source__'.length);
            const rawResult = unwrapMcpResult(event.result, workspace);
            const rawBytes = Buffer.byteLength(
              rawResult?.content?.map(part => part.text).join('') ?? ''
            );
            actions.push(
              role === 'v19'
                ? {
                    tool,
                    status: event.isError ? 'failed' : 'completed',
                    bytes: rawBytes,
                    errors: event.isError ? 1 : 0,
                  }
                : evidence({
                    type: 'mcp_tool_call',
                    server: 'source',
                    tool,
                    arguments: callArgs ?? {},
                    result: rawResult,
                    status: event.isError ? 'failed' : 'completed',
                    error: event.isError ? { message: 'tool error' } : null,
                  })
            );
          } else {
            throw Error(`Unexpected research action ${event.toolName}`);
          }
          // Keep the visible host text distinct from restored pre-trim evidence.
          const parts = event.result?.content;
          if (Array.isArray(parts)) {
            const text = parts.map(part => part.text ?? '').join('');
            const action = actions.at(-1);
            action.deliveredBytes = Buffer.byteLength(text);
            action.trimmed =
              /\[Output trimmed(?:\]|:)/.test(text) ||
              event.result.structuredContent?.truncated === true;
          }
        } else if (event.type === 'response' && event.id === reqId) {
          log({
            id: turnId,
            attempt,
            type: 'response',
            outcome: event.data?.outcome,
          });
          const status = event.data?.outcome?.status;
          const detail =
            event.error ||
            event.data?.outcome?.failureText ||
            event.data?.outcome?.errorMessage ||
            status ||
            'incomplete';
          const emptyStop =
            event.success && status === 'completed' && !answer.trim();
          const transientErr =
            status !== 'completed' &&
            /429|50[0234]|rate.?limit|overloaded|timeout|temporar|interrupted|econnreset|socket hang up|fetch failed/i.test(
              String(detail)
            );
          if ((emptyStop || transientErr) && attempt < 2) {
            answer = '';
            retryTurn = true;
            break;
          }
          if (
            !event.success ||
            status !== 'completed' ||
            !answer.trim() ||
            !requests.length
          ) {
            throw Error(`Incomplete turn ${turnId}: ${detail}`);
          }
          const wallMs = elapsed() - turnStart;
          const summary = summarizeTurn(requests);
          const row = { id: turnId, wallMs, actions, compactions, ...summary };
          if (overlap) row.overlap = overlap.finish();
          turns.push({ row, answer });
          if (session) {
            save(`${turnId}.md`, answer);
            save(`${turnId}.json`, JSON.stringify(row));
          }
          break;
        }
      }
      if (!retryTurn) break;
    }
  }

  child.stdin.end();
  return {
    agentVersion,
    startupMs,
    turns: turns.map(t => t.row),
    single: turns[0],
  };
}
