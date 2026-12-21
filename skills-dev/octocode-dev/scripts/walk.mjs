#!/usr/bin/env node
// Walks a tool reply's top-level `next` through the CLI to its end and checks the continuation contract
// (docs/TOOL_DATA_CONTRACT.md#executable-continuations): the walk terminates, no cursor or page repeats, and every
// query index rebuilds from its row parts exactly once. Row parts are joined by the output schema's collection
// paths (`octocode-mcp schema <tool> --view output`), as a client joins them.
import { spawnSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import fs from 'node:fs';
import path from 'node:path';
import { isDeepStrictEqual } from 'node:util';
import { isMainModule } from './lib/entrypoint.mjs';
import { ROOT } from './lib/workspaces.mjs';

export const CLI = path.join(ROOT, 'packages', 'octocode-mcp', 'dist', 'index.js');

const HELP = `Usage: node skills-dev/octocode-dev/scripts/walk.mjs <tool> '<json>' [--bin <octocode-mcp binary>] [--max-pages N] [--out <file>]
       node skills-dev/octocode-dev/scripts/walk.mjs --self-test

Runs \`node packages/octocode-mcp/dist/index.js <tool> <json> --json\` (or \`<bin> <tool> <json> --json\`, e.g. a
\`dev pin\` path), then sends each reply's top-level next.input to next.tool until a reply has none. Row parts
(rowPart) are joined per query index with the tool's output collectionPaths, as a client joins them.

Prints {ok, tool, pages, replyChars, rows, partial, rowErrors, violations}:
  rows[]       per query index: slices (rebuilt rows; a row page after the first is a later slice), parts,
               and collections (items per output collection path, summed over slices); openedAt {part, of} when the
               walk began at a cursor inside the row, so the parts before it were not read
  partial[]    rows that state isPartial, partialReasons or terminalLimit (disclosed limits, not violations)
  rowErrors[]  rows the provider or the caller failed (notFound, refused, rate limit); no violation when it is the
               query's first answer
  violations[] {code, page, index?, message}; codes:
    notTerminated     --max-pages reached with a next still pending (the pending call is in the message)
    repeatedCursor    a continuation input was already sent
    repeatedPage      a reply's results equal an earlier page's
    noProgress        a reply with a next carries no result row
    badPage           stdout is not one JSON reply
    pageError         a continuation page failed as a whole (errorCode in the message)
    outputContractViolation
                      a row our own output contract refused and withheld: its evidence, and all behind it, is lost
    rowLost           a row that had answered failed on a later page: the rest of its evidence never came
    badContinuation   invalid display cursor, or a rowPart.text/continues pointer that names nothing
    partOrder         a row part is missing, repeated or out of order
    unfinishedRow     the walk ended inside a row's parts
    contextDisagrees  a repeated field of a row's parts changed between parts
    repeatedEvidence  an item appears twice in one rebuilt collection
    paginationGap, paginationOverlap, totalChanged, paginationShort
                      a row's text-window pages (data.pagination offset/length) skip, repeat, restate a
                      different total, or stop short of it without a partial disclosure. A disclosed match
                      window can skip bytes outside it when a related read offers the same full line.
    missingIndex, unexpectedIndex   a query index with no row, or a row for no query
  --max-pages N  stop after N pages (default: none; repeats end the walk)
  --out <file>   also write the rebuilt reply {tool, input, results} (one entry per slice) to <file>
  --self-test    verify the rowPart merger against test-utils/conformance/row-part-join.json

Errors print {ok:false,error:{code,message}}: invalidInput (the first call is refused as correctInput, or bad
arguments), noCli (the CLI is not built: run \`dev build:dev\`).
Exit codes: 0 every check passed; 1 a violation or a failed run; 2 invalid input.`;

class WalkError extends Error {
  constructor(code, message, exitCode) {
    super(message);
    this.code = code;
    this.exitCode = exitCode;
  }
}

/** A violation found while joining one row part. */
class Violation extends Error {
  constructor(code, message) {
    super(message);
    this.code = code;
  }
}

/** Runs the CLI (or `bin`) with `args`; returns {status, stdout, stderr}. */
export function cliRunner({ bin } = {}) {
  if (!bin && !fs.existsSync(CLI)) throw new WalkError('noCli', `${CLI} is not built; run \`dev build:dev\``, 1);
  const [command, prefix] = bin ? [bin, []] : [process.execPath, [CLI]];
  return args => {
    const ran = spawnSync(command, [...prefix, ...args], { encoding: 'utf8', maxBuffer: 2 ** 31, stdio: ['ignore', 'pipe', 'pipe'] });
    if (ran.error) throw new WalkError('runFailed', `${command} failed to start: ${ran.error.message}`, 1);
    return { status: ran.status, stdout: ran.stdout, stderr: ran.stderr };
  };
}

const isRecord = value => Boolean(value) && typeof value === 'object' && !Array.isArray(value);

/** Automatic display walks never take a branch, change tools or submit a new query. */
export function isDisplayNext(tool, next) {
  return next?.tool === tool && isRecord(next.input) &&
    Object.keys(next.input).length === 1 &&
    typeof next.input.cursor === 'string' && next.input.cursor.length > 0;
}

const escapePointer = key => String(key).replaceAll('~', '~0').replaceAll('/', '~1');
const pointerSteps = pointer => pointer.split('/').slice(1).map(key => key.replaceAll('~1', '/').replaceAll('~0', '~'));

// Whether a pattern step takes key `part`: `*` any, the folder step (`*~1` in a pointer) a folder group's key (one
// ending in `/`), else its own.
const stepTakes = (key, part) => key === '*' || key === part || (key === '*/' && String(part).endsWith('/'));

/** `pointer → is it a collection` from collectionPaths (`*` matches one step, `*~1` a folder group's key) and collectionRefs. */
export function collectionRoute({ collectionPaths = [], collectionRefs = [] }) {
  const paths = collectionPaths.map(pointerSteps);
  const refs = collectionRefs.map(({ path: from, target }) => ({ path: pointerSteps(from), target: pointerSteps(target) }));
  const matches = (pattern, parts) => pattern.length <= parts.length && pattern.every((key, i) => stepTakes(key, parts[i]));
  return pointer => {
    let parts = pointerSteps(pointer);
    for (let hops = 0; hops <= refs.length; hops += 1) {
      if (paths.some(pattern => pattern.length === parts.length && matches(pattern, parts))) return true;
      const ref = refs.find(candidate => matches(candidate.path, parts));
      if (!ref || ref.target.length >= ref.path.length) return false;
      parts = [...ref.target, ...parts.slice(ref.path.length)];
    }
    return false;
  };
}

/** Shared facts fill only the fields a row lacks (TOOL_DATA_CONTRACT: shared facts). */
function withShared(shared, own) {
  if (own === undefined) return structuredClone(shared);
  if (!isRecord(shared) || !isRecord(own)) return own;
  const out = { ...own };
  for (const [key, value] of Object.entries(shared)) out[key] = withShared(value, Object.hasOwn(own, key) ? own[key] : undefined);
  return out;
}

function ownField(value, key) {
  const object = Object(value ?? {});
  return Object.hasOwn(object, key) ? object[key] : undefined;
}

/** The values at `pointer` in the joined row and in the incoming part (each array on the way starts with its continued element). */
function atPointer(joined, part, pointer) {
  if (typeof pointer !== 'string' || !pointer.startsWith('/')) throw new Violation('badContinuation', `rowPart pointer ${JSON.stringify(pointer)} is not a JSON pointer`);
  for (const key of pointerSteps(pointer)) {
    joined = ownField(joined, key);
    part = Array.isArray(part) ? part[0] : ownField(part, key);
  }
  return [joined, part];
}

/** A later marker of a row the walk opened inside, in the coordinates of the elements joined: markers count each
 * array of the whole row, and the walk holds it from its opening part on. A part continues the last element joined at
 * each array of its route, so an array first met there tells how many came before; `before` keeps that per array
 * pointer (the CLI's --all-pages joiner reads them alike: cli/src/cli/all_pages/join.rs). */
function openedMarker(row, marker, before) {
  const joined = (pointer, last) => {
    if (typeof pointer !== 'string' || !pointer.startsWith('/')) throw new Violation('badContinuation', `rowPart pointer ${JSON.stringify(pointer)} is not a JSON pointer`);
    const element = (array, items, at) => {
      if (!before.has(array) && items.length && at >= items.length - 1) before.set(array, at - items.length + 1);
      const index = at - before.get(array);
      if (!(index >= 0 && index < items.length)) throw new Violation('badContinuation', `rowPart continues a missing element of ${array}: ${at}`);
      return index;
    };
    let [full, out, value] = ['', '', row];
    for (const step of pointerSteps(pointer)) {
      const own = Array.isArray(value) ? element(full, value, Number(step)) : step;
      full += `/${escapePointer(step)}`;
      out += `/${escapePointer(String(own))}`;
      value = ownField(value, own);
    }
    return [out, last !== undefined && Array.isArray(value) ? element(full, value, last) : last];
  };
  const out = { ...marker };
  if (marker.text !== undefined) [out.text] = joined(marker.text);
  if (marker.continues !== undefined) {
    const [array, index] = joined(marker.continues.array, marker.continues.index);
    out.continues = { array, index };
  }
  return out;
}

/** Merges one row part into the joined row: collections append (a continued element merges), text appends at
 * rowPart.text, and anything else repeats unchanged or comes empty (`[]`, `""`: evidence the first part delivered). */
function mergePart(previous, part, marker, at) {
  if (marker.text === at) {
    if (typeof previous !== 'string' || typeof part !== 'string') throw new Violation('badContinuation', `rowPart.text ${at} names no string to continue`);
    return previous + part;
  }
  if (Array.isArray(part)) {
    if (!Array.isArray(previous)) return structuredClone(part);
    if (!marker.collection(at)) {
      if (!part.length || isDeepStrictEqual(previous, part)) return previous;
      throw new Violation('contextDisagrees', `${at} is not a collection and differs between parts`);
    }
    const route = marker.text ?? (marker.continues ? `${marker.continues.array}/${marker.continues.index}` : undefined);
    let rest = part;
    if (route?.startsWith(`${at}/`)) {
      const index = Number(pointerSteps(route.slice(at.length))[0]);
      if (!Number.isSafeInteger(index) || index < 0 || index >= previous.length || !part.length) {
        throw new Violation('badContinuation', `rowPart continues a missing element of ${at}`);
      }
      previous[index] = mergePart(previous[index], part[0], marker, `${at}/${index}`);
      rest = part.slice(1);
    }
    for (const item of structuredClone(rest)) previous.push(item);
    return previous;
  }
  if (isRecord(part)) {
    const out = isRecord(previous) ? previous : {};
    for (const [key, value] of Object.entries(part)) {
      if (key === 'rowPart' && at === '') continue;
      out[key] = mergePart(Object.hasOwn(out, key) ? out[key] : undefined, value, marker, `${at}/${escapePointer(key)}`);
    }
    return out;
  }
  // Required evidence the first part delivered rides a later part in its empty form, so the part validates.
  if (part === '' && typeof previous === 'string') return previous;
  if (previous !== undefined && previous !== part) {
    throw new Violation('contextDisagrees', `${at} is ${JSON.stringify(previous)} in an earlier part and ${JSON.stringify(part)} in this one`);
  }
  return part;
}

/** Visits every array under `value` with its pointer. */
function eachArray(value, at, visit) {
  if (Array.isArray(value)) {
    visit(value, at);
    value.forEach((item, i) => eachArray(item, `${at}/${i}`, visit));
  } else if (isRecord(value)) {
    for (const [key, item] of Object.entries(value)) eachArray(item, `${at}/${escapePointer(key)}`, visit);
  }
}

const patternOf = pointer => pointer.replace(/\/\d+(?=\/|$)/g, '/*');
const partialOf = data => isRecord(data) && (data.isPartial === true || data.partialReasons !== undefined || data.terminalLimit !== undefined);

/** Queries a reply ran beyond those sent: localSearch runs a command of several paths once per path, and says so. */
function addedQueries(warnings) {
  const said = (Array.isArray(warnings) ? warnings : []).join('\n').matchAll(/a command of (\d+) paths as one query per path/g);
  return [...said].reduce((sum, [, paths]) => sum + Number(paths) - 1, 0);
}

/**
 * Walks `input` to its end. `run(args)` runs one CLI call; `schema` is the tool's output view
 * ({collectionPaths, collectionRefs}) or a function that loads it on first need.
 */
export function walk({ tool, input, run, schema, maxPages }) {
  const violations = [];
  const flag = (code, page, message, extra = {}) => violations.push({ code, page, ...extra, message });
  let route;
  const collection = pointer => {
    route ??= collectionRoute(typeof schema === 'function' ? schema() : schema);
    return route(pointer);
  };
  const slices = new Map();
  const open = new Map();
  let queries = Array.isArray(input?.queries) ? input.queries.length : undefined;
  const seenInputs = new Set();
  const seenPages = new Map();
  let call = { tool, input };
  let pages = 0;
  let replyChars = 0;

  function add(row, page) {
    const index = Number.isSafeInteger(row.index) ? row.index : queries === 1 || queries === undefined ? 0 : undefined;
    if (index === undefined) return flag('missingIndex', page, 'a row carries no index in a batch of several queries');
    let marker = row.rowPart;
    const saved = open.get(index);
    const prior = saved && saved.part < saved.of ? saved : undefined;
    const list = slices.get(index) ?? [];
    slices.set(index, list);
    const start = () => {
      const slice = structuredClone(row);
      delete slice.rowPart;
      list.push({ row: slice, parts: 1, pages: [page] });
      return list.at(-1);
    };
    if (!marker) {
      if (prior) flag('partOrder', page, `a whole row arrived while part ${prior.part} of ${prior.of} was open`, { index });
      open.delete(index);
      start();
      return undefined;
    }
    const { part, of } = marker;
    const counted = Number.isSafeInteger(part) && Number.isSafeInteger(of) && part >= 1 && part <= of;
    // A walk may start at any cursor a reply handed out, so its first page may open inside a row.
    const opensInside = !prior && page === 1 && input?.cursor !== undefined && part > 1;
    const follows = prior ? part === prior.part + 1 && of === prior.of : part === 1 || opensInside;
    if (!counted || !follows) {
      const want = prior ? `part ${prior.part + 1} of ${prior.of}` : 'part 1';
      flag('partOrder', page, `got part ${part} of ${of}, want ${want}`, { index });
    }
    if (!prior || !counted || !follows) {
      const slice = start();
      if (counted && opensInside) slice.openedAt = { part, of };
      open.set(index, { slice, part, of, before: new Map() });
      return undefined;
    }
    try {
      if (prior.slice.openedAt) marker = openedMarker(prior.slice.row, marker, prior.before);
      if (marker.text !== undefined && !atPointer(prior.slice.row, row, marker.text).every(value => typeof value === 'string')) {
        throw new Violation('badContinuation', `rowPart.text ${marker.text} names no string to continue`);
      }
      if (marker.continues !== undefined) {
        const { array, index: at } = marker.continues;
        const [before, after] = atPointer(prior.slice.row, row, array);
        if (!Array.isArray(before) || !Array.isArray(after) || !after.length || !collection(array) || !Number.isSafeInteger(at) || at < 0 || at >= before.length) {
          throw new Violation('badContinuation', `rowPart.continues names a missing collection element ${array}/${at}`);
        }
      }
      prior.slice.row = mergePart(prior.slice.row, row, { ...marker, collection }, '');
    } catch (error) {
      if (!(error instanceof Violation)) throw error;
      flag(error.code, page, error.message, { index });
    }
    prior.slice.parts += 1;
    if (prior.slice.pages.at(-1) !== page) prior.slice.pages.push(page);
    open.set(index, { ...prior, part, of });
    return undefined;
  }

  while (call) {
    if (maxPages !== undefined && pages >= maxPages) {
      flag('notTerminated', pages, `stopped at --max-pages ${maxPages}; pending: ${call.tool} ${JSON.stringify(call.input)}`);
      break;
    }
    const key = JSON.stringify(call);
    if (seenInputs.has(key)) {
      flag('repeatedCursor', pages, `${call.tool} ${JSON.stringify(call.input)} was already sent`);
      break;
    }
    seenInputs.add(key);
    const ran = run([call.tool, JSON.stringify(call.input), '--json']);
    pages += 1;
    replyChars += ran.stdout.length;
    let reply;
    try {
      reply = JSON.parse(ran.stdout);
    } catch {
      flag('badPage', pages, `exit ${ran.status}: stdout is not one JSON reply: ${(ran.stdout || ran.stderr).trim().split('\n')[0] ?? ''}`);
      break;
    }
    if (pages === 1 && queries !== undefined) queries += addedQueries(reply?.warnings);
    if (!Array.isArray(reply?.results)) {
      if (pages === 1 && reply?.errorClass === 'correctInput') throw new WalkError('invalidInput', `${tool} refused the request: ${reply.error}`, 2);
      flag('pageError', pages, `${reply?.errorCode ?? 'error'}: ${reply?.error ?? JSON.stringify(reply)}`);
      break;
    }
    const digest = createHash('sha256').update(JSON.stringify(reply.results)).digest('hex');
    if (seenPages.has(digest)) {
      flag('repeatedPage', pages, `results equal page ${seenPages.get(digest)}`);
      break;
    }
    seenPages.set(digest, pages);
    if (!reply.results.length && reply.next) {
      flag('noProgress', pages, 'a reply with a next carries no result row');
      break;
    }
    for (const row of reply.results) {
      add(isRecord(reply.shared?.data) && isRecord(row.data) ? { ...row, data: withShared(reply.shared.data, row.data) } : row, pages);
    }
    if (reply.next == null) call = null;
    else if (!isDisplayNext(tool, reply.next)) {
      flag('badContinuation', pages, `expected a cursor for ${tool}`);
      call = null;
    } else call = { tool, input: reply.next.input };
  }

  for (const [index, { part, of }] of open) if (part < of) flag('unfinishedRow', pages, `the walk ended after part ${part} of ${of}`, { index });

  const rows = [];
  const partial = [];
  const rowErrors = [];
  for (const [index, list] of [...slices].toSorted(([a], [b]) => a - b)) {
    if (queries !== undefined && index >= queries) flag('unexpectedIndex', list[0].pages[0], `row index ${index} for ${queries} queries`, { index });
    const collections = {};
    list.forEach(({ row, pages: on }, slice) => {
      eachArray(row, '', (items, at) => {
        if (!collection(at)) return;
        const pattern = patternOf(at);
        collections[pattern] = (collections[pattern] ?? 0) + items.length;
        const seen = new Map();
        items.forEach((item, i) => {
          const text = JSON.stringify(item);
          if (seen.has(text)) flag('repeatedEvidence', on.at(-1), `${at}/${i} repeats ${at}/${seen.get(text)}: ${text}`, { index });
          else seen.set(text, i);
        });
      });
      const data = row.data;
      if (partialOf(data)) partial.push({ index, slice, isPartial: data.isPartial, partialReasons: data.partialReasons, terminalLimit: data.terminalLimit });
      if (isRecord(data) && data.errorCode === 'outputContractViolation') flag('outputContractViolation', on[0], `${data.error}`, { index });
      else if (isRecord(data) && (data.error !== undefined || data.errorCode !== undefined)) {
        rowErrors.push({ index, slice, errorCode: data.errorCode, error: data.error });
        // A query's first answer may be an error. One that had answered and then fails took the rest of its evidence with it.
        if (slice > 0) flag('rowLost', on[0], `the row answered on page ${list[0].pages[0]}, then failed: ${data.errorCode ?? 'error'}: ${data.error}`, { index });
      }
    });
    checkWindows(list, index, flag, tool, { ...input, ...input?.queries?.[index] });
    const openedAt = list[0].openedAt;
    rows.push({ index, slices: list.length, parts: list.reduce((sum, item) => sum + item.parts, 0), ...(openedAt && { openedAt }), collections });
  }
  if (queries !== undefined) {
    for (let index = 0; index < queries; index += 1) if (!slices.has(index)) flag('missingIndex', pages, `query ${index} has no row`, { index });
  }
  return {
    ok: violations.length === 0,
    tool,
    pages,
    replyChars,
    rows,
    partial,
    rowErrors,
    violations,
    results: [...slices].toSorted(([a], [b]) => a - b).flatMap(([, list]) => list.map(item => item.row)),
  };
}

// A long-line match can return just the requested windows. Only the
// disclosed, same-source full-line read makes adjacent byte gaps optional.
function matchWindow(tool, query, data) {
  if (!['localFetch', 'ghGetFileContent'].includes(tool) || !query.path || !query.matchString?.length ||
      data?.pagination?.unit !== 'bytes' || !data.warnings?.length) return false;
  return data.related?.some(call => {
    const read = call.input?.queries?.[0];
    const range = read?.ranges?.[0];
    return call.tool === tool && read?.view === 'content' && read.path === query.path &&
      ['owner', 'repo', 'ref'].every(key => query[key] === undefined || read[key] === query[key]) &&
      read.ranges?.length === 1 && range?.startLine > 0 && range.startLine === range.endLine &&
      (data.continuesLine === undefined || range.startLine === data.continuesLine);
  });
}

/** Ordinary text windows must tile the requested span in order. */
function checkWindows(list, index, flag, tool, query) {
  const windows = list.map(({ row, pages }) => ({
    pagination: row.data?.pagination, page: pages.at(-1), partial: partialOf(row.data),
    line: row.data?.continuesLine, matchEnd: matchWindow(tool, query, row.data),
  }));
  const totals = new Set(windows.map(({ pagination }) => pagination?.total).filter(Number.isSafeInteger));
  if (totals.size > 1) flag('totalChanged', windows.at(-1).page, `pagination.total took ${[...totals].join(', ')}`, { index });
  const text = windows.filter(({ pagination }) => typeof pagination?.unit === 'string' && Number.isSafeInteger(pagination.offset) && Number.isSafeInteger(pagination.length));
  // A window may span several pages. Its full-line read is emitted on
  // the last one. Only the two outer boundaries can omit bytes.
  for (let i = 0; i < text.length; i += 1) {
    if (!text[i].matchEnd) continue;
    let start = i;
    while (start > 0 && text[i].line !== undefined && text[start - 1].line === text[i].line &&
           text[start - 1].pagination.unit === 'bytes' && !text[start - 1].matchEnd) start -= 1;
    text[start].matchStart = true;
  }
  for (let i = 1; i < text.length; i += 1) {
    const before = text[i - 1].pagination;
    const now = text[i].pagination;
    const end = before.offset + before.length;
    if (now.offset > end && !text[i - 1].matchEnd && !text[i].matchStart) flag('paginationGap', text[i].page, `${now.unit} ${end}–${now.offset} are on no page`, { index });
    if (now.offset < end) flag('paginationOverlap', text[i].page, `${now.unit} ${now.offset}–${end} arrive twice`, { index });
  }
  const last = text.at(-1);
  if (last && totals.size === 1 && !last.partial && !last.matchEnd) {
    const [total] = totals;
    const end = last.pagination.offset + last.pagination.length;
    if (end < total) flag('paginationShort', last.page, `the last page ends at ${end} of ${total} ${last.pagination.unit} without a partial disclosure`, { index });
  }
}

function parse(argv) {
  const positional = [];
  const options = {};
  for (let i = 0; i < argv.length; i += 1) {
    const arg = argv[i];
    if (['--bin', '--max-pages', '--out'].includes(arg)) {
      if (argv[i + 1] === undefined) throw new WalkError('invalidInput', `${arg} needs a value`, 2);
      options[arg.slice(2)] = argv[++i];
    } else if (arg.startsWith('--')) throw new WalkError('invalidInput', `unknown option ${arg} (see --help)`, 2);
    else positional.push(arg);
  }
  if (positional.length !== 2) throw new WalkError('invalidInput', 'pass <tool> and one JSON request', 2);
  const [tool, text] = positional;
  let input;
  try {
    input = JSON.parse(text);
  } catch (error) {
    throw new WalkError('invalidInput', `the request is not JSON: ${error.message}`, 2);
  }
  const maxPages = options['max-pages'] === undefined ? undefined : Number(options['max-pages']);
  if (maxPages !== undefined && !(Number.isSafeInteger(maxPages) && maxPages > 0)) throw new WalkError('invalidInput', '--max-pages takes a positive integer', 2);
  return { tool, input, maxPages, bin: options.bin && path.resolve(options.bin), out: options.out && path.resolve(options.out) };
}

/** Verifies `walk.mjs`'s `rowPart` merger against `test-utils/conformance/row-part-join.json`. */
export function runSelfTest() {
  const fixtureRel = path.join('test-utils', 'conformance', 'row-part-join.json');
  const fixture = JSON.parse(fs.readFileSync(path.join(ROOT, fixtureRel), 'utf8'));
  const contract = JSON.parse(fs.readFileSync(path.join(ROOT, 'packages', 'octocode-config', 'contract', 'tool-contract.json'), 'utf8'));
  const schemas = new Map(contract.tools.map(entry => [entry.name, { collectionPaths: entry.collectionPaths ?? [], collectionRefs: entry.collectionRefs ?? [] }]));
  const failures = [];
  for (const item of fixture.cases) {
    const schema = schemas.get(item.tool);
    if (!schema) {
      failures.push({ id: item.id, message: `unknown tool ${item.tool} in tool-contract.json` });
      continue;
    }
    const replies = new Map();
    let callInput = item.input;
    for (const page of item.pages) {
      replies.set(JSON.stringify(callInput), page);
      callInput = page.next?.input;
    }
    const run = ([, rawInput]) => {
      const reply = replies.get(rawInput);
      return reply === undefined
        ? { status: 2, stdout: JSON.stringify({ error: `unexpected input ${rawInput}`, errorCode: 'invalidInput' }), stderr: '' }
        : { status: 0, stdout: JSON.stringify(reply), stderr: '' };
    };
    const result = walk({ tool: item.tool, input: item.input, run, schema });
    if (item.expectedResults) {
      if (!result.ok || result.violations.length > 0) {
        failures.push({ id: item.id, message: `expected clean join, got violations: ${JSON.stringify(result.violations)}` });
      } else if (!isDeepStrictEqual(result.results, item.expectedResults)) {
        failures.push({ id: item.id, message: `joined results mismatch: got ${JSON.stringify(result.results)}, want ${JSON.stringify(item.expectedResults)}` });
      }
    } else if (item.expectedViolation) {
      const { code, pointer } = item.expectedViolation;
      const matched = !result.ok && result.violations.some(v => v.code === code && (!pointer || v.message.includes(pointer)));
      if (!matched) {
        failures.push({ id: item.id, message: `expected violation ${code} at ${pointer}, got ${JSON.stringify(result.violations)}` });
      }
    }
  }
  return { ok: failures.length === 0, fixture: fixtureRel, cases: fixture.cases.length, failures };
}

function main(argv) {
  if (argv.includes('--help') || argv.includes('-h')) {
    console.log(HELP);
    return 0;
  }
  if (argv.includes('--self-test')) {
    if (argv.length !== 1) {
      console.log(JSON.stringify({ ok: false, error: { code: 'invalidInput', message: '--self-test takes no other arguments' } }));
      return 2;
    }
    const report = runSelfTest();
    console.log(JSON.stringify(report, null, 2));
    return report.ok ? 0 : 1;
  }
  try {
    const { tool, input, maxPages, bin, out } = parse(argv);
    const run = cliRunner({ bin });
    const schema = () => {
      const ran = run(['schema', tool, '--view', 'output', '--json']);
      let view;
      try {
        view = JSON.parse(ran.stdout);
      } catch {
        throw new WalkError('invalidInput', `schema ${tool} --view output failed (exit ${ran.status}): ${ran.stderr.trim()}`, 2);
      }
      if (!Array.isArray(view.collectionPaths)) throw new WalkError('invalidInput', `schema ${tool} --view output has no collectionPaths`, 2);
      return view;
    };
    const { results, ...summary } = walk({ tool, input, run, schema, maxPages });
    if (out) fs.writeFileSync(out, `${JSON.stringify({ tool, input, results }, null, 1)}\n`);
    console.log(JSON.stringify(summary, null, 2));
    return summary.ok ? 0 : 1;
  } catch (error) {
    if (!(error instanceof WalkError)) throw error;
    console.log(JSON.stringify({ ok: false, error: { code: error.code, message: error.message } }));
    return error.exitCode;
  }
}

// exitCode, not exit(): a piped stdout flushes before the process ends.
if (isMainModule(import.meta.url)) process.exitCode = main(process.argv.slice(2));
