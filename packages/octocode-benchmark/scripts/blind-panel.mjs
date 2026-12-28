// node blind-panel.mjs ROUND [--watch] [--jobs 1|2]
// Each launch attempts missing scores once. Keep failed attempts for cost review.
import { spawn } from 'node:child_process';
import { createHash, randomInt } from 'node:crypto';
import {
  existsSync,
  mkdirSync,
  readFileSync,
  readdirSync,
  symlinkSync,
  writeFileSync,
  unlinkSync,
} from 'node:fs';
import { join, resolve } from 'node:path';
import { setTimeout as delay } from 'node:timers/promises';
import { parseArgs } from 'node:util';

export const judges = [
  'gemini-custom/gemini-4-carbon:low',
  'gemini-custom/gemini-4-neon:low',
];
export const baselines = ['gh', 'v19'];
export const modelDir = model =>
  model.replaceAll('/', '__').replaceAll(':', '-');
export const sessionDir = (round, arm) =>
  join(round, modelDir(judges[0]), arm, 'session');
const read = path => readFileSync(path, 'utf8');
const json = file => JSON.parse(read(file));
const digest = value =>
  createHash('sha256').update(JSON.stringify(value)).digest('hex');

export function parseScore(text) {
  const body = text
    .trim()
    .replace(/\s*\x60{3}$/, '')
    .trim();
  // Parse only an object at the end. A quoted example in the reasoning cannot win.
  for (const { index } of [
    ...body.matchAll(/\{\s*"(?:X|Y|preference)"\s*:/g),
  ].reverse()) {
    let score;
    try {
      score = JSON.parse(body.slice(index));
    } catch {
      continue;
    }
    if (
      ['X', 'Y', 'tie'].includes(score.preference) &&
      [score.X, score.Y].every(
        s =>
          s &&
          typeof s.supported === 'boolean' &&
          Number.isFinite(s.quality) &&
          s.quality >= 0 &&
          s.quality <= 10 &&
          Number.isFinite(s.depth) &&
          s.depth >= 0 &&
          s.depth <= 5
      )
    )
      return score;
  }
  throw Error('Missing or invalid final score');
}

export function makeOrder(ids) {
  const order = {};
  for (const arm of baselines) {
    const shuffled = [...ids];
    for (let i = ids.length - 1; i > 0; i--) {
      const j = randomInt(i + 1);
      [shuffled[i], shuffled[j]] = [shuffled[j], shuffled[i]];
    }
    order[arm] = Object.fromEntries(
      shuffled.map((id, i) => [id, i % 2 ? arm : 'v20'])
    );
  }
  return order;
}

function questions(round) {
  const ids = readdirSync(join(round, 'questions'))
    .filter(q => /^Q[1-9]\d*\.md$/.test(q))
    .map(q => q.slice(0, -3))
    .sort((a, b) => Number(a.slice(1)) - Number(b.slice(1)));
  if (
    !ids.length ||
    ids.some(id => !read(join(round, 'keys', `${id}.md`)).trim())
  )
    throw Error('Expected questions with complete keys');
  return ids;
}

// Keep score formatting in a private judge-only instruction. The existing
// agent disables all tools and sends only the question, key and anonymous X/Y.
function stage(panel) {
  const scripts = join(panel, 'scripts');
  const instructions = join(panel, 'instructions');
  mkdirSync(scripts, { recursive: true });
  mkdirSync(instructions, { recursive: true });
  const system = read(
    join(import.meta.dirname, '../instructions/judge.md')
  ).trim();
  const rubric = system.replace(
    'Choose your own format.',
    'Explain concisely. End with one JSON line containing X and Y objects, each with numeric quality and depth and boolean supported (all required claims supported), and preference ("X", "Y" or "tie").'
  );
  if (rubric === system)
    throw Error('Review the judge instructions before running');
  const agent = join(scripts, 'agent.mjs');
  for (const [path, text] of [
    [join(instructions, 'judge.md'), rubric],
    [agent, read(join(import.meta.dirname, 'agent.mjs'))],
  ]) {
    if (!existsSync(path)) writeFileSync(path, text, { flag: 'wx' });
    if (read(path) !== text)
      throw Error('Judge harness changed, use a fresh round');
  }
  for (const name of readdirSync(import.meta.dirname)) {
    const target = join(scripts, name);
    if (name.endsWith('.mjs') && !existsSync(target))
      symlinkSync(join(import.meta.dirname, name), target);
  }
  return agent;
}

function tasks(round) {
  const ids = questions(round);
  const panel = join(round, 'panel');
  const order = json(join(panel, 'order.json'));
  const all = [];
  for (const id of ids)
    for (const arm of baselines) {
      const first = order[arm][id];
      if (![arm, 'v20'].includes(first)) throw Error('Invalid blind order');
      const second = first === arm ? 'v20' : arm;
      for (const [i, model] of judges.entries()) {
        const [x, y] = i ? [second, first] : [first, second];
        const paths = [
          join(sessionDir(round, x), `${id}.md`),
          join(sessionDir(round, y), `${id}.md`),
          join(round, 'questions', `${id}.md`),
          join(round, 'keys', `${id}.md`),
        ];
        all.push({
          arm,
          id,
          model,
          x,
          y,
          paths,
          root: join(panel, arm, id, modelDir(model)),
        });
      }
    }
  return all;
}

function fingerprint(task) {
  return digest([task.id, task.model, task.x, task.y, ...task.paths.map(read)]);
}

function inspect(task) {
  const { root, id, model } = task;
  const attempts = [];
  const hash = fingerprint(task);
  for (let i = 0; existsSync(join(root, String(i))); i++) {
    const dir = join(root, String(i));
    const out = join(dir, modelDir(model), 'judge', id);
    if (read(join(dir, 'digest')) !== hash)
      throw Error(`Frozen inputs changed for ${id}`);
    let meta, score;
    try {
      meta = json(join(out, 'metrics.json'));
      if (
        meta.completed &&
        meta.exit === 0 &&
        meta.role === 'judge' &&
        meta.id === id &&
        meta.model === model &&
        meta.actions?.length === 0
      )
        score = parseScore(read(join(out, 'answer.md')));
    } catch {
      /* Invalid attempts remain private and are retried only on resume. */
    }
    attempts.push(meta);
    if (score) return { score, attempts };
  }
  return { attempts };
}

export function readPanel(round) {
  return tasks(round).map(task => {
    const { score, attempts } = inspect(task);
    if (!score) throw Error(`Panel incomplete for ${task.id}`);
    return { ...task, score, attempts };
  });
}

function runJudge({ agent, dir, model, id, paths }) {
  return new Promise((ok, fail) => {
    const child = spawn(
      process.execPath,
      [agent, dir, model, 'judge', id, ...paths],
      { stdio: 'ignore' }
    );
    child.once('error', fail);
    child.once('close', ok);
  });
}

function ready(task) {
  return task.paths
    .slice(0, 2)
    .every(path => existsSync(path.replace(/\.md$/, '.json')));
}

export async function runPanel(
  round,
  { jobs = 2, watch = false, launch = runJudge, signal, log = () => {} } = {}
) {
  if (![1, 2].includes(jobs)) throw Error('Use one or two reviewer slots');
  const panel = join(round, 'panel');
  mkdirSync(panel, { recursive: true });
  const lock = join(panel, 'running');
  writeFileSync(lock, String(process.pid), { flag: 'wx' });
  try {
    const agent = stage(panel);
    const order = join(panel, 'order.json');
    if (!existsSync(order))
      writeFileSync(order, JSON.stringify(makeOrder(questions(round))), {
        flag: 'wx',
      });
    const list = tasks(round);
    let failed = 0;
    const worker = async queue => {
      while (queue.length) {
        if (signal?.aborted) return;
        const i = queue.findIndex(ready);
        if (i < 0) {
          if (
            !watch ||
            [...baselines, 'v20'].every(arm =>
              existsSync(join(sessionDir(round, arm), 'metrics.json'))
            )
          ) {
            failed += queue.length;
            return;
          }
          await delay(2000);
          continue;
        }
        const [task] = queue.splice(i, 1);
        const { score, attempts } = inspect(task);
        if (score) continue;
        const dir = join(task.root, String(attempts.length));
        mkdirSync(dir, { recursive: true });
        writeFileSync(join(dir, 'digest'), fingerprint(task), { flag: 'wx' });
        await launch({ ...task, agent, dir });
        const passed = Boolean(inspect(task).score);
        if (!passed) failed++;
        log(
          [
            task.arm,
            task.id,
            task.model,
            passed ? 'complete' : 'incomplete',
          ].join(' ')
        );
      }
    };
    // At most one live invocation per model. Drain both before releasing the lock.
    const queues =
      jobs === 1
        ? [list]
        : judges.map(model => list.filter(t => t.model === model));
    const results = await Promise.allSettled(queues.map(worker));
    for (const result of results)
      if (result.status === 'rejected') throw result.reason;
    if (failed || signal?.aborted)
      throw Error(
        'Incomplete panel. Resume this round to retry missing verdicts.'
      );
  } finally {
    unlinkSync(lock);
  }
}

if (import.meta.main) {
  process.umask(0o077);
  const {
    values,
    positionals: [round],
  } = parseArgs({
    allowPositionals: true,
    options: {
      jobs: { type: 'string', default: '2' },
      watch: { type: 'boolean' },
    },
  });
  if (!round)
    throw Error('Usage: node blind-panel.mjs ROUND [--watch] [--jobs 1|2]');
  const controller = new AbortController();
  for (const name of ['SIGINT', 'SIGTERM'])
    process.once(name, () => controller.abort());
  await runPanel(resolve(round), {
    jobs: Number(values.jobs),
    watch: values.watch,
    signal: controller.signal,
    log: console.log,
  });
}
