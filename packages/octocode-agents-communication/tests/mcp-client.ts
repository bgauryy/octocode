import assert from 'node:assert/strict';
import { once } from 'node:events';
import { join } from 'node:path';
import { createInterface } from 'node:readline';
import type { TestContext } from 'node:test';
import { root, spawn } from './helpers.ts';
import type { JsonRecord } from './json-record.ts';

/** Real package entry, private database, maintained identity; no CLI calls after connection. */
export async function connect(t: TestContext, workspace: string, agentName: string, { selection, vendor = 'generic', session }: { selection?: string; vendor?: string; session?: string } = {}) {
  const binding = session ? ['--session', session] : ['--managed', '--vendor', vendor, '--name', agentName];
  const child = spawn(process.execPath, [join(root, 'bin/octocode-agents-communication.mjs'),
    ...binding, '--workspace', workspace,
    '--database', join(workspace, 'communication.sqlite'), ...(selection ? ['--tools', selection] : [])]);
  let stderr = '';
  child.stderr.on('data', chunk => stderr += chunk);
  const exited = once(child, 'close');
  t.after(async () => {
    if (child.exitCode === null) child.kill('SIGKILL');
    await exited;
  });
  const lines = createInterface({ input: child.stdout })[Symbol.asyncIterator]();
  let id = 0;
  const request = async (method: string, params: object = {}): Promise<JsonRecord> => {
    child.stdin.write(`${JSON.stringify({ jsonrpc: '2.0', id: ++id, method, params })}\n`);
    const line = await lines.next();
    assert.equal(line.done, false, stderr);
    const response: JsonRecord = JSON.parse(line.value);
    assert.equal(response.id, id);
    assert.equal(response.error, undefined, JSON.stringify(response));
    return response.result;
  };
  const initialized = await request('initialize', {
    protocolVersion: '2024-11-05', capabilities: {}, clientInfo: { name: 'workflow-test', version: '1' },
  });
  child.stdin.write(`${JSON.stringify({ jsonrpc: '2.0', method: 'notifications/initialized' })}\n`);
  const tools: JsonRecord[] = (await request('tools/list')).tools;
  const call = async (name: string, type: string, input: object = {}): Promise<JsonRecord> => {
    const result = await request('tools/call', { name, arguments: { type, input } });
    assert.equal(result.isError, undefined, result.content[0].text);
    return JSON.parse(result.content[0].text);
  };
  const close = async () => {
    child.stdin.end();
    const [code] = await exited;
    assert.equal(code, 0, stderr);
  };
  return { initialized, tools, request, call, close };
}
