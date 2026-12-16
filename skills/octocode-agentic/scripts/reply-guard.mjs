#!/usr/bin/env node
import { readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { isMainModule } from './lib/entrypoint.mjs';
import { fail } from './lib/fail.mjs';

const help = `Check a final answer locally or guide one host request.

Usage: node scripts/reply-guard.mjs --max-words N [--hook | --claude-settings]
       node scripts/reply-guard.mjs --instructions [--max-words N]
Input: N is the inclusive word ceiling. For "under 50" pass 49.
Default: read plain text on stdin, print JSON {ok, words, maxWords}. Never print the draft.
--instructions  Print routing guidance without reading stdin. Omit the limit for uncapped requests.
--claude-settings Print per-request Claude Code hooks as JSON for a POSIX shell.
--hook          Read UserPromptSubmit or Stop JSON on stdin. Print host hook JSON.
                Request at most one rewrite. Check the final text separately before delivery.
Exit: 0 within budget or guidance emitted, 1 empty or over budget, 2 invalid arguments or input.
No settings, transcripts or draft files are read or written.`;

export function wordCount(text) {
  return text.trim() ? text.trim().split(/\s+/u).length : 0;
}

function guidance(limit) {
  const route = [
    'Before answering, match each requested deliverable to the most specific skill description, including brief advice and drafts.',
    'Short questions still count. Match by intent, even when the words differ. Use one match per distinct deliverable. Invoke each once in request order using the Skill tool when available. Otherwise read their SKILL.md files.',
    'Reuse loaded skills. Do not load adjacent skills for incidental topics or steps inside a single task. If no skill fits, answer directly.',
    'Use supplied evidence first. Check each proposed option against every stated constraint. Keep unsupported conditions unknown. Ask only for information that blocks progress. Respect advice-only scope.',
    'Honor the requested format. For an exact reply or a draft, return only the requested content. Omit unrequested questions or explanations from that output.',
  ].join(' ');
  if (limit === undefined) return route;
  const target = Math.max(1, Math.floor(limit / 2));
  return `${route} Keep the entire reply within ${limit} words including labels and bullets. Aim for ${target} words. Preserve required facts and caveats. Count and shorten before sending.`;
}

function hook(event, limit) {
  if (event?.hook_event_name === 'UserPromptSubmit') {
    return { hookSpecificOutput: { hookEventName: 'UserPromptSubmit', additionalContext: guidance(limit) } };
  }
  if (event?.hook_event_name !== 'Stop' || event.stop_hook_active || typeof event.last_assistant_message !== 'string') return {};
  const words = wordCount(event.last_assistant_message);
  if (words > 0 && words <= limit) return {};
  return {
    decision: 'block',
    reason: `The draft has ${words} words. Rewrite only the final answer within ${limit} words. Aim for ${Math.max(1, Math.floor(limit / 2))}. Preserve required facts and recheck every constraint. Do not repeat actions or call tools.`,
  };
}

// Quote the executable and module independently. Never interpolate the request or draft.
function claudeSettings(limit) {
  if (process.platform === 'win32') fail('unsupportedShell', 'Use --instructions or configure hooks for the host shell.', 2);
  const quote = value => `'${value.replaceAll("'", `'"'"'`)}'`;
  const executable = [process.execPath, fileURLToPath(import.meta.url)].map(quote).join(' ');
  const command = `${executable} --hook --max-words ${limit}`;
  const handler = [{ hooks: [{ type: 'command', command, timeout: 5 }] }];
  return { hooks: { UserPromptSubmit: handler, Stop: handler } };
}

function main(args) {
  if (args.includes('--help') || args.includes('-h')) return console.log(help);
  if (args.length === 1 && args[0] === '--instructions') return console.log(guidance());
  const index = args.indexOf('--max-words');
  const raw = args[index + 1];
  if (index < 0 || !/^[1-9]\d*$/.test(raw) || !Number.isSafeInteger(Number(raw))) {
    fail('invalidArguments', '--max-words requires a positive integer', 2);
  }
  const limit = Number(raw);
  args.splice(index, 2);
  if (args.length === 1 && args[0] === '--instructions') return console.log(guidance(limit));
  if (args.length === 1 && args[0] === '--claude-settings') return console.log(JSON.stringify(claudeSettings(limit)));
  if (args.length > 1 || (args.length && args[0] !== '--hook')) fail('invalidArguments', 'See --help for supported options', 2);
  const input = readFileSync(0, 'utf8');
  if (args[0] === '--hook') {
    let event;
    try { event = JSON.parse(input); } catch { fail('invalidInput', 'Expected a hook event as JSON', 2); }
    return console.log(JSON.stringify(hook(event, limit)));
  }
  const words = wordCount(input);
  const ok = words > 0 && words <= limit;
  console.log(JSON.stringify({ ok, words, maxWords: limit }));
  if (!ok) process.exitCode = 1;
}

if (isMainModule(import.meta.url)) main(process.argv.slice(2));
