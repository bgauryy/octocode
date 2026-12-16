#!/usr/bin/env node
// Tallies skill-activation runs: the first Skill call per host stream-json run, classified against the expected skill.

import { readdirSync, readFileSync, statSync } from 'node:fs';
import { basename, dirname, isAbsolute, join, relative, resolve, sep } from 'node:path';
import { fail, errorMessage } from './lib/fail.mjs';
import { wordCount } from './reply-guard.mjs';
import { isMainModule } from './lib/entrypoint.mjs';

const HELP = `Classify skill-activation runs and count outcomes per request set and arm.

Usage:
  node scripts/activation-tally.mjs <runs-dir | run.jsonl>... --expected <requests.jsonl> [--strict]

Inputs:
  --strict     Also fail on unfinished runs, a missed, wrong or unexpected activation, malformed events or a failed or unscored requested check (length, context, sequence or text).
  --expected   JSONL, one request per line: {"id":"r1","set":"tuning","expected":"octocode-debugging"}
               expected is the skill that must load first, or null for a no-skill request.
               Optional expectedSkills lists all top-level skill names in order, starting with expected, or [] for none.
               Optional requiredText lists required literals. Alternatively exactText checks the full trimmed reply.
               Optional maxWords is an inclusive positive integer ceiling for the final answer.
               Optional contextFiles lists exact project-relative files to Read once each. [] permits only Skill.
  runs         Host stream-json files (claude -p ... --output-format stream-json --verbose), one run per file,
               named <arm>/<id>.jsonl or <arm>/<id>.<repeat>.jsonl. The parent folder names the arm. Directories
               are searched recursively for *.jsonl; the --expected file is skipped.

Reading a run: the first top-level tool_use named "Skill" (parent_tool_use_id empty) gives firstSkill = input.skill.
A loaded "plugin:skill" matches an expected "skill". The run is complete when it has a result event with is_error false.
Outcomes: correct (expected skill first), wrongRoute (another skill first), miss (complete run, no skill, one expected),
correctRejection (complete run, no skill, none expected), falseTrigger (a skill for a no-skill request),
runError (no skill call and the run is incomplete or failed: not a miss).

Output (stdout JSON): runs[] {file, arm, id, repeat, set, expected, firstSkill, outcome, hostVersion, model, costUsd,
complete, badLines, optional lengthCheck {words, maxWords, passed}}. Words are whitespace-separated. An absent, empty
or failed answer has null words and passed. Length affects the exit status only with --strict.
Optional sequenceCheck {calls, failed, passed} requires exact order and successful tool results matched by ID.
Optional textCheck {passed, missing?} lists missing request items by zero-based index. Long flags match whole names.
Optional contextCheck {missing, extraCalls, passed} checks top-level non-Skill calls against contextFiles.
Missing or malformed trace evidence gives null passed. This check affects the exit status only with --strict.
sets[] per set and arm {set, arm, runs, correct, miss, wrongRoute, correctRejection, falseTrigger, runError,
winners (wrong-route and false-trigger skill counts), costUsd summed over costRuns runs that report it}; missing[] {arm, id} requests with no run in an arm.
Exit codes: 0 coverage complete, 1 incomplete coverage or strict checks failed, 2 invalid input.
With --strict, ok reflects the verdict. Otherwise ok means the input was tallied.`;

const isObject = (value) => Boolean(value) && typeof value === 'object' && !Array.isArray(value);

export function parseRequests(text, file = 'requests') {
  const requests = new Map();
  text.split('\n').forEach((line, index) => {
    if (!line.trim()) return;
    let row;
    try { row = JSON.parse(line); }
    catch { throw new Error(`${file}:${index + 1}: not JSON`); }
    if (!isObject(row) || typeof row.id !== 'string' || !row.id || typeof row.set !== 'string' || !row.set ||
      !(row.expected === null || (typeof row.expected === 'string' && row.expected))) {
      throw new Error(`${file}:${index + 1}: need {id, set, expected: skill name or null}`);
    }
    if (requests.has(row.id)) throw new Error(`${file}:${index + 1}: duplicate id ${row.id}`);
    const request = { id: row.id, set: row.set, expected: row.expected };
    for (const key of ['expectedSkills', 'requiredText']) {
      const items = row[key];
      if (items === undefined) continue;
      if (!Array.isArray(items) || items.some(item => typeof item !== 'string' || !item.trim()) ||
          new Set(items).size !== items.length || (key === 'requiredText' && !items.length)) {
        throw new Error(`${file}:${index + 1}: ${key} needs unique nonblank strings`);
      }
      if (key === 'expectedSkills' && (items[0] ?? null) !== row.expected) {
        throw new Error(`${file}:${index + 1}: expectedSkills must start with expected, or be empty for null`);
      }
      request[key] = items;
    }
    if (row.exactText !== undefined) {
      if (typeof row.exactText !== 'string' || !row.exactText.trim() || row.requiredText !== undefined) {
        throw new Error(`${file}:${index + 1}: exactText requires nonblank text and excludes requiredText`);
      }
      request.exactText = row.exactText.trim();
    }
    if (row.maxWords !== undefined) {
      if (!Number.isSafeInteger(row.maxWords) || row.maxWords < 1) {
        throw new Error(`${file}:${index + 1}: maxWords must be a positive integer`);
      }
      request.maxWords = row.maxWords;
    }
    if (row.contextFiles !== undefined) {
      const files = row.contextFiles;
      if (!Array.isArray(files) || new Set(files).size !== files.length ||
        files.some(path => typeof path !== 'string' || !path.trim() || isAbsolute(path) || path.includes('\\') ||
          path.split('/').some(part => !part || part === '.' || part === '..'))) {
        throw new Error(`${file}:${index + 1}: contextFiles must list unique project-relative paths`);
      }
      request.contextFiles = files;
    }
    requests.set(row.id, request);
  });
  if (!requests.size) throw new Error(`${file}: no requests`);
  return requests;
}

// Keep only the requested paths in the output. Match results by call ID, never by basename or order.
function contextTracker(files) {
  const missing = new Set(files);
  const pending = new Map();
  const seen = new Set();
  let cwd;
  let uncertain = false;
  let extraCalls = 0;
  return {
    observe(event) {
      if (event.parent_tool_use_id) return;
      if (event.type === 'system' && event.subtype === 'init') cwd = event.cwd;
      if (!Array.isArray(event.message?.content)) return;
      for (const block of event.message.content) {
        if (event.type === 'assistant' && block?.type === 'tool_use' && block.name !== 'Skill') {
          if (block.name !== 'Read') { extraCalls++; continue; }
          const path = block.input?.file_path;
          if (typeof block.id !== 'string' || !block.id || seen.has(block.id) || typeof path !== 'string' || !path ||
              typeof cwd !== 'string' || !isAbsolute(cwd)) {
            uncertain = true;
            continue;
          }
          seen.add(block.id);
          const key = relative(cwd, resolve(cwd, path)).split(sep).join('/');
          if (!files.includes(key)) extraCalls++;
          else pending.set(block.id, key);
        } else if (event.type === 'user' && block?.type === 'tool_result' && pending.has(block.tool_use_id)) {
          const key = pending.get(block.tool_use_id);
          pending.delete(block.tool_use_id);
          if (block.is_error !== undefined && typeof block.is_error !== 'boolean') uncertain = true;
          if (block.is_error || !missing.delete(key)) extraCalls++;
        }
      }
    },
    finish(run) {
      const unknown = !cwd || !run.complete || run.badLines || uncertain || pending.size;
      return { missing: [...missing], extraCalls, passed: unknown ? null : !missing.size && !extraCalls };
    },
  };
}

// Call order determines routing. Result order can differ. Neither arguments nor tool output are reported.
function sequenceTracker(expected) {
  const ids = new Map();
  let calls = 0;
  let failed = 0;
  let ordered = true;
  let uncertain = false;
  return {
    observe(event) {
      if (event.parent_tool_use_id || !Array.isArray(event.message?.content)) return;
      for (const block of event.message.content) {
        if (event.type === 'assistant' && block?.type === 'tool_use' && block.name === 'Skill') {
          const name = block.input?.skill;
          const wanted = expected[calls++];
          if (!wanted || typeof name !== 'string' || !matches(name, wanted)) ordered = false;
          if (typeof block.id !== 'string' || !block.id || ids.has(block.id)) uncertain = true;
          else ids.set(block.id, false);
        } else if (event.type === 'user' && block?.type === 'tool_result' && ids.has(block.tool_use_id)) {
          if (ids.get(block.tool_use_id) || (block.is_error !== undefined && typeof block.is_error !== 'boolean')) uncertain = true;
          ids.set(block.tool_use_id, true);
          if (block.is_error === true) failed++;
        }
      }
    },
    finish(run) {
      const unknown = uncertain || !run.complete || run.badLines || [...ids.values()].includes(false);
      return { calls, failed, passed: unknown ? null : ordered && calls === expected.length && failed === 0 };
    },
  };
}

function checkText(answer, items) {
  const missing = [];
  const flags = new Set(answer.match(/(?<![\w-])--[\w-]+/gu));
  items.forEach((item, index) => {
    const found = /^--[\w-]+$/u.test(item) ? flags.has(item) : answer.includes(item);
    if (!found) missing.push(index);
  });
  return { missing, passed: answer ? !missing.length : null };
}

/** Reads one stream-json run: first top-level Skill call, completion and run metadata. */
export function readRun(text, contextFiles, { expectedSkills, requiredText, exactText } = {}) {
  const sequence = expectedSkills && sequenceTracker(expectedSkills);
  const context = contextFiles && contextTracker(contextFiles);
  const run = { firstSkill: null, skillCall: false, complete: false, words: null, hostVersion: null, model: null, costUsd: null, badLines: 0 };
  for (const line of text.split('\n')) {
    if (!line.trim()) continue;
    let event;
    try { event = JSON.parse(line); }
    catch { run.badLines++; continue; }
    if (!isObject(event)) { run.badLines++; continue; }
    context?.observe(event);
    sequence?.observe(event);
    if (event.type === 'system' && event.subtype === 'init') {
      run.hostVersion ??= event.claude_code_version ?? event.version ?? null;
      run.model ??= event.model ?? null;
    } else if (event.type === 'assistant' && !run.skillCall && !event.parent_tool_use_id) {
      const blocks = event.message?.content;
      const call = Array.isArray(blocks) && blocks.find((block) => block?.type === 'tool_use' && block.name === 'Skill');
      if (call) {
        run.skillCall = true;
        run.firstSkill = typeof call.input?.skill === 'string' ? call.input.skill : null;
      }
    } else if (event.type === 'result' && !event.parent_tool_use_id) {
      run.complete = event.is_error === false;
      const answer = run.complete && typeof event.result === 'string' ? event.result.trim() : '';
      run.words = answer ? wordCount(answer) : null;
      if (exactText) run.textCheck = { passed: answer ? answer === exactText : null };
      if (requiredText) run.textCheck = checkText(answer, requiredText);
      run.costUsd = typeof event.total_cost_usd === 'number' ? event.total_cost_usd : null;
    }
  }
  if (sequence) run.sequenceCheck = sequence.finish(run);
  if ((requiredText || exactText) && (!run.textCheck || run.badLines || !run.complete)) run.textCheck = { passed: null };
  if (context) run.contextCheck = context.finish(run);
  return run;
}

const matches = (loaded, expected) => loaded === expected || (!expected.includes(':') && loaded.split(':').at(-1) === expected);

export function outcome(run, expected) {
  if (run.skillCall) {
    if (expected === null) return 'falseTrigger';
    return run.firstSkill !== null && matches(run.firstSkill, expected) ? 'correct' : 'wrongRoute';
  }
  if (!run.complete) return 'runError';
  return expected === null ? 'correctRejection' : 'miss';
}

function runFiles(paths, skip) {
  const files = [];
  const walk = (path) => {
    if (statSync(path).isDirectory()) {
      for (const entry of readdirSync(path).toSorted()) walk(join(path, entry));
    } else if (path.endsWith('.jsonl') && resolve(path) !== skip) files.push(path);
  };
  for (const path of paths) {
    if (!statSync(path).isDirectory() && !path.endsWith('.jsonl')) throw new Error(`${path}: run files end in .jsonl`);
    walk(path);
  }
  return files;
}

function identify(file, requests) {
  const stem = basename(file, '.jsonl');
  if (requests.has(stem)) return { id: stem, repeat: null };
  const repeated = /^(.*)\.(\d+)$/.exec(stem);
  if (repeated && requests.has(repeated[1])) return { id: repeated[1], repeat: Number(repeated[2]) };
  throw new Error(`${file}: file name names no request id in --expected`);
}

const OUTCOMES = ['correct', 'miss', 'wrongRoute', 'correctRejection', 'falseTrigger', 'runError'];

export function tally(requests, files) {
  const runs = files.map(({ file, text }) => {
    const { id, repeat } = identify(file, requests);
    const request = requests.get(id);
    const run = readRun(text, request.contextFiles, request);
    const { maxWords } = request;
    const { words } = run;
    return {
      ...(run.sequenceCheck && { sequenceCheck: run.sequenceCheck }),
      ...(run.textCheck && { textCheck: run.textCheck }),
      ...(run.contextCheck && { contextCheck: run.contextCheck }),
      ...(maxWords === undefined ? {} : { lengthCheck: {
        words, maxWords, passed: words === null ? null : words <= maxWords,
      } }),
      file, arm: basename(dirname(resolve(file))), id, repeat, set: request.set, expected: request.expected,
      firstSkill: run.firstSkill, outcome: outcome(run, request.expected), hostVersion: run.hostVersion,
      model: run.model, costUsd: run.costUsd, complete: run.complete, badLines: run.badLines,
    };
  });
  const groups = new Map();
  for (const run of runs) {
    const key = `${run.set}\u0000${run.arm}`;
    if (!groups.has(key)) groups.set(key, { set: run.set, arm: run.arm, runs: 0, ...Object.fromEntries(OUTCOMES.map((o) => [o, 0])), winners: {}, costUsd: 0, costRuns: 0 });
    const group = groups.get(key);
    group.runs++;
    group[run.outcome]++;
    if (run.outcome === 'wrongRoute' || run.outcome === 'falseTrigger') {
      const winner = run.firstSkill ?? '(Skill call without input.skill)';
      group.winners[winner] = (group.winners[winner] ?? 0) + 1;
    }
    if (run.costUsd !== null) { group.costUsd = Number((group.costUsd + run.costUsd).toFixed(6)); group.costRuns++; }
  }
  const arms = [...new Set(runs.map((run) => run.arm))].toSorted();
  const missing = arms.flatMap((arm) => [...requests.keys()]
    .filter((id) => !runs.some((run) => run.arm === arm && run.id === id)).map((id) => ({ arm, id })));
  const sets = [...groups.values()].toSorted((a, b) => a.set.localeCompare(b.set) || a.arm.localeCompare(b.arm));
  return { ok: true, requests: requests.size, arms, sets, missing, runs };
}

function main(argv) {
  if (!argv.length || argv.includes('--help') || argv.includes('-h')) {
    console.log(HELP);
    if (!argv.length) process.exitCode = 2;
    return;
  }
  const paths = [];
  let expectedFile;
  for (let i = 0; i < argv.length; i++) {
    if (argv[i] === '--strict') continue;
    if (argv[i] === '--expected') {
      expectedFile = argv[++i];
      if (!expectedFile || expectedFile.startsWith('--')) fail('invalidArguments', '--expected requires a file', 2);
    } else if (argv[i].startsWith('--')) fail('invalidArguments', `Unknown option: ${argv[i]} (see --help)`, 2);
    else paths.push(argv[i]);
  }
  if (!expectedFile || !paths.length) fail('invalidArguments', 'give run files or directories and --expected <requests.jsonl>', 2);
  let result;
  try {
    const requests = parseRequests(readFileSync(expectedFile, 'utf8'), expectedFile);
    const files = runFiles(paths, resolve(expectedFile)).map((file) => ({ file, text: readFileSync(file, 'utf8') }));
    if (!files.length) throw new Error('no *.jsonl run files found');
    result = tally(requests, files);
  } catch (error) {
    fail('invalidInput', errorMessage(error), 2);
  }
  const incomplete = result.missing.length > 0 || result.runs.some((run) => run.outcome === 'runError');
  if (argv.includes('--strict')) {
    result.ok = !incomplete && result.runs.every(run =>
      (run.outcome === 'correct' || run.outcome === 'correctRejection') &&
      run.complete && !run.badLines &&
      (!run.sequenceCheck || run.sequenceCheck.passed === true) &&
      (!run.textCheck || run.textCheck.passed === true) &&
      (!run.lengthCheck || run.lengthCheck.passed === true) &&
      (!run.contextCheck || run.contextCheck.passed === true));
  }
  console.log(JSON.stringify(result, null, 1));
  process.exitCode = incomplete || !result.ok ? 1 : 0;
}

if (isMainModule(import.meta.url)) main(process.argv.slice(2));
