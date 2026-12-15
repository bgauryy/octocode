import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { mkdtempSync, mkdirSync, copyFileSync, rmSync } from 'node:fs';
import { join, dirname } from 'node:path';
import { tmpdir } from 'node:os';
import { fileURLToPath } from 'node:url';
import { test } from 'node:test';

const file = fileURLToPath(new URL('../reply-guard.mjs', import.meta.url));
function guard(args, input = '') {
  const { stdout, status } = spawnSync(process.execPath, [file, ...args], { input, encoding: 'utf8' });
  return { status, body: JSON.parse(stdout) };
}

test('count all whitespace-separated words, never print the draft and reject invalid limits', () => {
  const check = input => guard(['--max-words', '3'], input);
  assert.deepEqual(check('  one  two\nthree '), { status: 0, body: { ok: true, words: 3, maxWords: 3 } });
  assert.deepEqual(check('# private\nanswer here'), { status: 1, body: { ok: false, words: 4, maxWords: 3 } });
  assert.equal(check('  ').status, 1);
  for (const limit of ['0', '-1', '1.1', '2x', 'Infinity', '9007199254740992']) {
    assert.equal(guard(['--max-words', limit]).status, 2);
  }
});

test('request hook gives the host a budget without embedding user text or forcing irrelevant skills', () => {
  const { body } = guard(['--hook', '--max-words', '33'], JSON.stringify({ hook_event_name: 'UserPromptSubmit', prompt: 'private text' }));
  assert.equal(body.hookSpecificOutput.hookEventName, 'UserPromptSubmit');
  const message = body.hookSpecificOutput.additionalContext;
  assert.match(message, /33 words/);
  assert.match(message, /no skill/i);
  assert.match(message, /Skill tool/);
  assert.match(message, /advice-only/);
  assert.match(message, /requested format/);
  assert.doesNotMatch(message, /private text/);
});

test('stop hook requests one rewrite only, never repeats actions or reveals the draft', () => {
  const stop = (text, active = false) => guard(['--hook', '--max-words', '2'], JSON.stringify({
    hook_event_name: 'Stop', last_assistant_message: text, stop_hook_active: active,
  }));
  const result = stop('private long answer');
  assert.equal(result.status, 0);
  assert.equal(result.body.decision, 'block');
  assert.match(result.body.reason, /3 words/);
  assert.doesNotMatch(result.body.reason, /private/);
  assert.deepEqual(stop('already short').body, {});
  assert.deepEqual(stop('still too long', true).body, {});
  assert.deepEqual(stop(undefined).body, {});
  assert.equal(guard(['--hook', '--max-words', '5'], '{').status, 2);
});

test('portable guidance matches the hook and keeps a one-word answer possible', () => {
  const args = ['--max-words', '1'];
  const result = spawnSync(process.execPath, [file, ...args, '--instructions'], { encoding: 'utf8' });
  assert.equal(result.status, 0);
  const { body } = guard([...args, '--hook'], JSON.stringify({ hook_event_name: 'UserPromptSubmit' }));
  assert.equal(result.stdout.trim(), body.hookSpecificOutput.additionalContext);
  assert.doesNotMatch(result.stdout, /\b0\b/);
});

test('uncapped routing guidance imposes no word limit and never reads a prompt', () => {
  const output = spawnSync(process.execPath, [file, '--instructions'], { input: 'private draft', encoding: 'utf8' });
  assert.equal(output.status, 0);
  assert.match(output.stdout, /Skill tool/);
  assert.doesNotMatch(output.stdout, /private draft|NaN|undefined|\d+ words/);
  assert.equal(guard(['--hook'], '{}').status, 2);
});

test('per-request hooks work from quoted paths without carrying user content', { skip: process.platform === 'win32' }, t => {
  const dir = mkdtempSync(join(tmpdir(), "agent's $folder "));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  mkdirSync(join(dir, 'lib'));
  for (const name of ['reply-guard.mjs', 'lib/fail.mjs', 'lib/entrypoint.mjs']) {
    copyFileSync(join(dirname(file), name), join(dir, name));
  }
  const args = ['--claude-settings', '--max-words', '2'];
  const run = spawnSync(process.execPath, [join(dir, 'reply-guard.mjs'), ...args], { encoding: 'utf8' });
  const { hooks } = JSON.parse(run.stdout);
  assert.deepEqual(Object.keys(hooks), ['UserPromptSubmit', 'Stop']);
  for (const event of Object.keys(hooks)) {
    const { command } = hooks[event][0].hooks[0];
    const input = JSON.stringify({ hook_event_name: event, last_assistant_message: 'private long answer' });
    const result = spawnSync('/bin/sh', ['-c', command], { input, encoding: 'utf8' });
    assert.equal(result.status, 0, result.stderr);
    assert.doesNotMatch(result.stdout, /private/);
    const data = JSON.parse(result.stdout);
    if (event === 'Stop') assert.equal(data.decision, 'block');
    else assert.match(data.hookSpecificOutput.additionalContext, /2 words/);
  }
  assert.equal(guard([...args, '--hook']).status, 2);
  assert.equal(guard(['--claude-settings', '--max-words', '1; echo']).status, 2);
});
