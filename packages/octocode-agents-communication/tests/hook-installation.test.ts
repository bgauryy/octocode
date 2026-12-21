// Exercise the public launcher, the skill installer and the resulting commands together.
import assert from 'node:assert/strict';
import { execFileSync, execSync } from 'node:child_process';
import { existsSync, readFileSync } from 'node:fs';
import { join } from 'node:path';
import { test } from 'node:test';
import { root, tempWorkspace } from './helpers.ts';
import type { JsonRecord } from './json-record.ts';

const launcher = join(root, 'bin/octocode-agents-communication.mjs');
const installer = join(root, '../../skills/octocode-agentic/scripts/hook-merge.mjs');
const presets = {
  claude: '.claude/settings.local.json',
  codex: '.codex/hooks.json',
  cursor: '.cursor/hooks.json',
  grok: '.grok/hooks/communication.json',
  octocode: '.octocode/hooks.json',
  antigravity: '.agents/hooks.json',
};

for (const [vendor, path] of Object.entries(presets)) {
  test(`${vendor}: install twice, deliver once and complete through the CLI`, t => {
    const cwd = tempWorkspace(t, 'hook install ', { real: true });
    const file = join(cwd, path);
    const database = join(cwd, 'shared mail.sqlite');
    const options = { cwd, encoding: 'utf8', stdio: 'pipe' } as const;
    const cli = (...args: string[]): JsonRecord => JSON.parse(execFileSync(process.execPath,
      [launcher, '/cli', ...args, '--workspace', cwd, '--database', database, '--json'], options));
    const config = cli('host-config', '--vendor', vendor);
    const merge = (...args: string[]) => JSON.parse(execFileSync(process.execPath,
      [installer, '--file', file, '--add', '-', ...args], { ...options, input: JSON.stringify(config) }));
    assert.deepEqual(merge('--dry-run').settings, config);
    assert.equal(existsSync(file), false);
    assert.equal(merge().written, true);
    assert.equal(merge().written, false);
    const installed = JSON.parse(readFileSync(file, 'utf8'));
    assert.deepEqual(installed, config);
    assert.equal(existsSync(database), false);

    const hooks = installed.hooks ?? installed['octocode-agents-communication'];
    const host = 'isolated-host';
    const invoke = (event: string) => {
      const entry = hooks[event][0];
      const handler = entry.hooks?.[0] ?? entry;
      const input = vendor === 'cursor' ? { hook_event_name: event, conversation_id: host, workspace_roots: [cwd] }
        : vendor === 'antigravity' ? { hookEventName: event, conversationId: host, workspacePaths: [cwd], cwd }
        : vendor === 'grok' ? { hookEventName: event, sessionId: host, workspaceRoot: cwd }
        : { hook_event_name: event, session_id: host, cwd };
      return JSON.parse(execSync(handler.command, { ...options, input: JSON.stringify(input) }));
    };
    invoke(vendor === 'cursor' ? 'sessionStart' : 'SessionStart');
    const peers = cli('peers').items;
    assert.equal(peers.length, 1);
    const recipient = peers[0].id;
    const sender = cli('join', JSON.stringify({ name: 'sender', vendor: 'fixture' })).id;
    const sent = cli('send_message', JSON.stringify({ to: recipient, parts: [{ text: 'Verify fixture', intent: 'request' }],
      replyRequired: true, reasoning: 'Test installed route' }), '--session', sender);
    const delivery = vendor === 'antigravity' ? 'PreInvocation' : vendor === 'cursor' ? 'postToolUse' : 'PostToolUse';
    const injected = JSON.stringify(invoke(delivery));
    assert.match(injected, /Verify fixture/);
    assert.match(injected, /intent[\\":\s]+request/);
    assert.deepEqual(invoke(delivery), {});
    const answer = cli('complete', JSON.stringify({ message: sent.id, outcome: 'completed',
      reply: [{ text: 'Verified', intent: 'answer' }] }), '--session', recipient);
    const inbox = cli('inbox', JSON.stringify({ intent: 'answer' }), '--session', sender).items;
    assert.equal(inbox.length, 1);
    assert.equal(inbox[0].replyTo, sent.id);
    assert.equal(inbox[0].id, answer.id);
    cli('complete', JSON.stringify({ message: answer.id }), '--session', sender);
    assert.deepEqual(cli('inbox', '{}', '--session', sender).items, []);
    if (vendor !== 'antigravity') {
      invoke(vendor === 'cursor' ? 'sessionEnd' : 'SessionEnd');
      assert.deepEqual(cli('peers').items.map((p: JsonRecord) => p.id), [sender]);
    }
  });
}
