// One coordinator per workspace. The revision prevents overwriting a newer handoff.
import { createHash } from 'node:crypto';
import {
  closeSync,
  lstatSync,
  mkdirSync,
  openSync,
  readFileSync,
  realpathSync,
  renameSync,
  unlinkSync,
  writeFileSync,
} from 'node:fs';
import { join, isAbsolute } from 'node:path';

const help = {
  cwd: 'Run at the confirmed project root. Only use non-sensitive project files.',
  read: 'node brain.mjs read TOPIC [FILE...] — read only. Supply proposed source files before checking evidence for a save. Returns absent, unchanged or stale for one topic and its revision.',
  save: 'node brain.mjs save TOPIC REVISION FILE... — read JSON from stdin. Create or replace that topic in .octocode/brain.mv and verify it. Use the revision from read with the same files.',
  note: 'Supply exactly goal, decision, evidence, limits and next as nonempty strings. FILE paths are relative to the root.',
  exit: '0 result, 1 conflict or unavailable storage, 2 invalid input. Output is JSON.',
};
const root = realpathSync('.');
const dir = join(root, '.octocode');
const file = join(dir, 'brain.mv');
const digest = value => createHash('sha256').update(value).digest('hex');
const project = digest(root);
const topicOK = s => typeof s === 'string' && /^[a-z0-9][a-z0-9-]*$/.test(s);
const hashOK = s => typeof s === 'string' && /^[a-f0-9]{64}$/.test(s);
const text = s => typeof s === 'string' && s.trim().length > 0;
const object = x => x !== null && typeof x === 'object' && !Array.isArray(x);
const fields = (x, names) =>
  object(x) &&
  Object.keys(x).length === names.length &&
  names.every(k => Object.hasOwn(x, k));
const validNote = n =>
  fields(n, ['goal', 'decision', 'evidence', 'limits', 'next']) &&
  Object.values(n).every(text);
const validPath = p =>
  text(p) &&
  !isAbsolute(p) &&
  !/[\\:\0]/.test(p) &&
  p.split('/').every(part => part && !['.', '..', '.octocode'].includes(part));

function requireState(condition, reason = 'invalid') {
  if (!condition) throw new Error(reason);
}

function sourceHash(p) {
  const path = join(root, p);
  requireState(
    realpathSync(path) === path && lstatSync(path).isFile(),
    'unsafe-path'
  );
  return digest(readFileSync(path));
}

function load() {
  const folder = lstatSync(dir, { throwIfNoEntry: false });
  requireState(!folder || folder.isDirectory(), 'unsafe-path');
  const info = lstatSync(file, { throwIfNoEntry: false });
  if (!info) return { version: 1, project, topics: {} };
  requireState(info.isFile(), 'unsafe-path');
  const doc = JSON.parse(readFileSync(file, 'utf8'));
  requireState(
    fields(doc, ['version', 'project', 'topics']) &&
      doc.version === 1 &&
      object(doc.topics)
  );
  requireState(doc.project === project, 'scope');
  for (const [key, item] of Object.entries(doc.topics)) {
    requireState(
      topicOK(key) &&
        fields(item, ['note', 'checkedOn', 'sources']) &&
        validNote(item.note) &&
        text(item.checkedOn) &&
        object(item.sources) &&
        Object.keys(item.sources).length > 0 &&
        Object.entries(item.sources).every(
          ([path, value]) => validPath(path) && hashOK(value)
        )
    );
  }
  return doc;
}

function read(doc, topic, paths = []) {
  const item = Object.hasOwn(doc.topics, topic) ? doc.topics[topic] : null;
  const stored = item?.sources ?? {};
  const planned = paths.length ? paths : Object.keys(stored);
  requireState(planned.every(validPath));
  if (!item && !planned.length) return { state: 'absent' };
  const current = new Map();
  for (const path of new Set([...Object.keys(stored), ...planned])) {
    try {
      current.set(path, sourceHash(path));
    } catch (error) {
      if (paths.includes(path)) throw error;
      current.set(path, null);
    }
  }
  const changed = Object.keys(stored).filter(
    path => stored[path] !== current.get(path)
  );
  const sources = Object.fromEntries(
    planned.map(path => [path, current.get(path)])
  );
  const revision = digest(
    JSON.stringify([project, topic, item, [...current], sources])
  );
  const state = !item ? 'absent' : changed.length ? 'stale' : 'unchanged';
  return {
    state,
    revision,
    changed,
    ...item,
    ...(paths.length ? { proposed: sources } : {}),
  };
}

function save(topic, expected, paths, note) {
  requireState(
    validNote(note) &&
      paths.length &&
      paths.every(validPath) &&
      hashOK(expected)
  );
  load();
  mkdirSync(dir, { recursive: true, mode: 0o700 });
  const lock = `${file}.lock`;
  const fd = openSync(lock, 'wx', 0o600);
  let moved = false;
  try {
    const doc = load();
    const review = read(doc, topic, paths);
    requireState(review.revision === expected, 'conflict');
    const sources = review.proposed;
    doc.topics[topic] = { note, checkedOn: new Date().toISOString(), sources };
    const bytes = `${JSON.stringify(doc, null, 2)}\n`;
    writeFileSync(fd, bytes);
    renameSync(lock, file);
    moved = true;
    requireState(readFileSync(file, 'utf8') === bytes, 'unconfirmed');
    const result = read(load(), topic);
    requireState(
      result.state === 'unchanged' &&
        JSON.stringify(result.note) === JSON.stringify(note),
      'unconfirmed'
    );
    return { state: 'saved', revision: result.revision };
  } finally {
    closeSync(fd);
    if (!moved) unlinkSync(lock);
  }
}

function main([action, topic, revision, ...paths]) {
  if (action === '--help') return help;
  requireState(topicOK(topic));
  if (action === 'read')
    return read(
      load(),
      topic,
      revision === undefined ? [] : [revision, ...paths]
    );
  requireState(action === 'save' && revision && paths.length);
  return save(topic, revision, paths, JSON.parse(readFileSync(0, 'utf8')));
}
try {
  console.log(JSON.stringify(main(process.argv.slice(2))));
} catch (e) {
  const invalid = e instanceof SyntaxError || e.message === 'invalid';
  const known = ['scope', 'unsafe-path', 'conflict', 'unconfirmed'];
  const error = invalid
    ? 'invalid'
    : known.includes(e.message)
      ? e.message
      : e.code === 'EEXIST'
        ? 'busy'
        : 'unavailable';
  console.log(JSON.stringify({ error }));
  process.exitCode = invalid ? 2 : 1;
}
