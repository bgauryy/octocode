// Source lines a session received more than once: the reply characters of numbered source rows whose line an
// earlier row of the same session already delivered, in four classes. A line is its file (repository and commit, or
// the workspace's path) and its number; only numbered rows count (`N:text`, `N-text`, a patch's `N<TAB>±text`), never
// a span or lead row (`A-B:…`, a `[marker]` block). Most repeats are on purpose (find lines, then read around them);
// a page of one walk that repeats a line is a paging defect.
import { codePoints, isRecord } from './lib.mjs';

/** The classes, first match wins: [key, label]. */
export const RESENT_CLASSES = [
  ['withinCall', 'Within one call'],
  ['sameTool', 'Same tool, later call'],
  ['acrossTools', 'Across tools'],
  ['walkPages', 'Pages of one walk'],
];

const FULL_SHA = /^[0-9a-f]{40}$/i;
/** A materialized checkout of a GitHub commit (`clones/<owner>/<repo>/<sha>[__host_…]/<path>`): the commit's file. */
const CLONE = /\/clones\/([^/]+)\/([^/]+)\/([0-9a-f]{40})[^/]*\/(.+)$/i;
const GUTTER = /^(\d+)([:\t-])/;
const SPAN = /^\d+-\d+:/;
const MARKER = /^\[[^\]]+\]$/;
/** Keys whose values carry no source line: calls, prose and declaration or outline spans. */
const NO_SOURCE = new Set(['next', 'related', 'hints', 'warnings', 'declarations', 'symbols', 'blocks', 'outline', 'error', 'details']);

/** The characters a row takes in a reply: its JSON text and its separator. */
export const rowChars = row => codePoints(JSON.stringify(row));

/** The numbered rows of a read's content: a leading `[marker]` block (to its `--`) and the `--` between windows left out. */
function contentRows(content) {
  const lines = content.split('\n');
  if (lines.at(-1) === '') lines.pop();
  let start = 0;
  if (MARKER.test(lines[0] ?? '')) {
    const close = lines.indexOf('--');
    start = close < 0 ? lines.length : close + 1;
  }
  return lines.slice(start).flatMap(text => {
    const gutter = GUTTER.exec(text);
    return gutter ? [{ line: Number(gutter[1]), text, base: gutter[2] === '\t' && text[gutter[0].length] === '-' }] : [];
  });
}

/** The numbered rows of a search match: a hit alone or its window; a one-line `A-B:` call or symbol row is a span. */
function matchRows(match) {
  if (typeof match !== 'string' || (!match.includes('\n') && SPAN.test(match))) return [];
  return contentRows(match);
}

/** The file a row names: `owner/repo@sha:path` for a GitHub file or a checkout of one, else the workspace path. */
function fileOf(context, base) {
  const { gh, owner, repo, sha, parent, root } = context;
  let file = context.path;
  if (typeof file !== 'string') return undefined;
  if (gh) return `${owner}/${repo}@${base ? (parent ?? `${sha}^`) : sha}:${file.replace(/^\//, '')}`;
  if (root && !file.startsWith('/')) file = `${root.replace(/\/$/, '')}/${file}`;
  const clone = CLONE.exec(file);
  if (clone) return `${clone[1]}/${clone[2]}@${clone[3]}${base ? '^' : ''}:${clone[4]}`;
  return `workspace:${file.replace(/^\.\//, '')}`;
}

/** Every numbered row of one result row's data, each with its line's identity. */
function rowsOfData(data, context, out) {
  if (Array.isArray(data)) {
    for (const item of data) rowsOfData(item, context, out);
    return;
  }
  if (!isRecord(data)) return;
  const here = { ...context };
  if (typeof data.commitSha === 'string') here.sha = data.commitSha;
  if (typeof data.headCommitSha === 'string') here.sha = data.headCommitSha;
  if (typeof data.baseCommitSha === 'string') here.parent = data.baseCommitSha;
  if (typeof data.owner === 'string') here.owner = data.owner;
  if (typeof data.repo === 'string') here.repo = data.repo;
  if (typeof data.root === 'string') here.root = data.root;
  if (typeof data.path === 'string') here.path = `${context.folder ?? ''}${data.path}`;
  if (typeof data.name === 'string' && context.folder !== undefined) here.path = `${context.folder}${data.name}`;
  delete here.folder;
  for (const [key, value] of Object.entries(data)) {
    if (NO_SOURCE.has(key)) continue;
    if ((key === 'content' || key === 'patch') && typeof value === 'string') {
      for (const row of contentRows(value)) out.push({ ...row, file: fileOf(here, row.base) });
    } else if (key === 'matches' && Array.isArray(value)) {
      for (const row of value.flatMap(matchRows)) out.push({ ...row, file: fileOf(here, false) });
    } else if (key.endsWith('/') && Array.isArray(value)) {
      // A folder group: each entry's path is the folder and its name.
      rowsOfData(value, { ...here, folder: key }, out);
    } else if (isRecord(value) || Array.isArray(value)) rowsOfData(value, here, out);
  }
}

/** Every cursor a reply offers, wherever it stands. */
function cursorsOf(value, out = []) {
  if (Array.isArray(value)) for (const item of value) cursorsOf(item, out);
  else if (isRecord(value)) {
    for (const [key, item] of Object.entries(value)) {
      if (key === 'cursor' && typeof item === 'string') out.push(item);
      else cursorsOf(item, out);
    }
  }
  return out;
}

/** Shared facts fill only the fields a row lacks. */
const withShared = (shared, own) => (isRecord(shared) && isRecord(own) ? { ...shared, ...own } : own);

/**
 * The resent source lines of one session (`steps` as `readTranscript` reads them): characters per class, and the
 * numbered rows read. Each repeated row counts once, in the first class that holds it: an earlier row of the same
 * call; a cursor call whose walk (the call that started it and its cursor pages) already sent the line; an earlier
 * call of the same tool; another tool. A reply that is no JSON (a text or YAML result) holds no row read here.
 */
export function resentLines(steps) {
  const chars = Object.fromEntries(RESENT_CLASSES.map(([key]) => [key, 0]));
  const seen = new Map();
  const walkOfCursor = new Map();
  const walkQueries = new Map();
  let rows = 0;
  let call = 0;
  for (const step of steps) {
    const uses = new Map(step.blocks.filter(block => block.type === 'tool_use').map(block => [block.id, block]));
    for (const result of step.results) {
      call += 1;
      const use = uses.get(result.id);
      const tool = use?.name?.split('__').at(-1) ?? '(unknown)';
      const input = isRecord(use?.input) ? use.input : {};
      const cursor = typeof input.cursor === 'string' ? input.cursor : undefined;
      const walk = cursor !== undefined && walkOfCursor.has(cursor) ? walkOfCursor.get(cursor) : call;
      if (walk === call) walkQueries.set(walk, Array.isArray(input.queries) ? input.queries : [input]);
      let reply;
      try {
        reply = JSON.parse(result.text);
      } catch {
        continue;
      }
      if (!isRecord(reply)) continue;
      for (const offered of cursorsOf(reply)) if (offered !== cursor) walkOfCursor.set(offered, walk);
      const queries = walkQueries.get(walk) ?? [];
      const delivered = [];
      for (const row of Array.isArray(reply.results) ? reply.results : []) {
        if (!isRecord(row) || !isRecord(row.data)) continue;
        const query = isRecord(queries[Number.isSafeInteger(row.index) ? row.index : 0]) ? queries[Number.isSafeInteger(row.index) ? row.index : 0] : {};
        const data = withShared(reply.shared?.data, row.data);
        const gh = tool.startsWith('gh');
        const ref = typeof query.ref === 'string' && FULL_SHA.test(query.ref) ? query.ref : undefined;
        rowsOfData(data, { gh, owner: query.owner, repo: query.repo, sha: ref ?? query.ref, path: query.path }, delivered);
      }
      for (const row of delivered) {
        if (row.file === undefined) continue;
        rows += 1;
        const key = `${row.file}:${row.line}`;
        const prior = seen.get(key);
        if (prior) {
          const kind = prior.some(earlier => earlier.call === call)
            ? 'withinCall'
            : cursor !== undefined && prior.some(earlier => earlier.walk === walk)
              ? 'walkPages'
              : prior.some(earlier => earlier.tool === tool)
                ? 'sameTool'
                : 'acrossTools';
          chars[kind] += rowChars(row.text);
          prior.push({ call, tool, walk });
        } else seen.set(key, [{ call, tool, walk }]);
      }
    }
  }
  return { rows, chars };
}
