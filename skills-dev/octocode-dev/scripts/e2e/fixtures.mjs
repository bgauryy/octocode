// The files the local tier reads, written fresh for each run, and the answers each check expects. Text answers
// (counts, line sets, exact lines) are computed from the file text here, never from a tool; structure answers
// (declaration lines, callers, type relations) are stated beside the file that holds them.
import fs from 'node:fs';
import path from 'node:path';

const hitsLines = Array.from({ length: 30 }, (_, i) => [
  `${String(i * 3).padStart(3, '0')} beacon beacon café 🦀`,
  `${String(i * 3 + 1).padStart(3, '0')} beaconless Ω`,
  `${String(i * 3 + 2).padStart(3, '0')} plain אבג`,
]).flat();

/** longUnicode spans lines 1–613 of long.ts; afterLong is line 614. */
const longTs = [
  'export function longUnicode() {',
  ...Array.from(
    { length: 610 },
    (_, i) =>
      `  const item${String(i).padStart(3, '0')} = "café 🦀 אבג ${String(i).padStart(3, '0')}";`
  ),
  '  return "tail Ω";',
  '}',
  'export function afterLong() { return "after"; }',
].join('\n');

/** Every file of the local tier, by path under the work folder. */
export const FILES = {
  'local/data/hits.txt': `${hitsLines.join('\n')}\n`,
  'local/data/empty.txt': '',
  'local/data/none.txt': 'ordinary text\nsecond line\n',
  'local/data/longline.txt': `${'α'.repeat(4500)} beacon ${'🦀'.repeat(4500)}\n`,
  'local/notes/restart.md':
    '# Service guide\nChange the theme without restarting the service.\nRestart the service after changing the listening port.\nNo port change is needed when selecting a theme.\n',
  'local/src/calls.ts': [
    '// runTask("comment") is a decoy.',
    'export const prose = \'runTask("string")\';',
    'export function runTask(value: string) { return value; }',
    'export function outer() {',
    '  runTask("inside");',
    '  const client = {runTask};',
    '  client.runTask("receiver");',
    '}',
    'runTask("outside");',
    '',
  ].join('\n'),
  'local/src/long.ts': `${longTs}\n`,
  'local/src/receiver.rs': [
    'struct Client;',
    'impl Client { fn send(&self, _: &str) {} }',
    'fn dispatch(client: &Client) { client.send("payload"); }',
    '',
  ].join('\n'),
  'local/src/config.ts': [
    '// A configuration module with comments and spare whitespace, for the compact view.',
    'export const settings = {',
    '    retries:    3,      // how often to retry',
    '    timeoutMs:  1000,   /* a second */',
    '};',
    '',
  ].join('\n'),
  // The one hit of clasify's worked example (`rg -n retry src`), which runs here as written.
  'src/client.ts':
    'export const send = async () => ((await fetch("/")).ok ? "sent" : "retry");\n',
  'local/tree/parent/child/a.txt': 'a\n',
  'local/tree/parent/b.txt': 'b\n'.repeat(9),
  'local/tree/peer/c.txt': `${'c'.repeat(90)}\n`,
  'sem/package.json':
    '{"name":"advanced-semantic-fixture","private":true,"type":"module"}\n',
  'sem/tsconfig.json':
    '{"compilerOptions":{"allowJs":true,"checkJs":true,"strict":true,"module":"NodeNext","moduleResolution":"NodeNext","target":"ES2022"},"include":["*.js","*.ts"]}\n',
  'sem/core.js':
    'export function core(value) { return value + 1; }\nexport function unrelated() { return 0; }\n',
  'sem/barrel.js': 'export { core as publicCore } from "./core.js";\n',
  'sem/service.js':
    'import { publicCore as compute } from "./barrel.js";\nexport function service(value) { return compute(value); }\n',
  'sem/entry.js':
    'import { service } from "./service.js";\nimport { core } from "./core.js";\nexport function entry(value) { return service(value) + core(value); }\n',
  'sem/shadow.js':
    'export function shadow(core) { return core(7); }\nexport function unrelatedCaller() { function core(x) { return x * 2; } return core(3); }\n// core(100) is a comment, not a call.\nexport const text = "core(200)";\n',
  'sem/cycle-a.js':
    'import { cycleB } from "./cycle-b.js";\nexport function cycleA(n) { return n > 0 ? cycleB(n - 1) : 0; }\n',
  'sem/cycle-b.js':
    'import { cycleA } from "./cycle-a.js";\nexport function cycleB(n) { return n > 0 ? cycleA(n - 1) : 0; }\n',
  'sem/isolated.js': 'export function disconnected(value) { return value; }\n',
  'sem/types.ts':
    'export interface Shape { area(): number; }\nexport class Circle implements Shape { area() { return 1; } }\nexport class NamedCircle extends Circle { name = "circle"; }\nexport const shape: Shape = new Circle();\nexport function unicode() { const note = "😀é"; return shape.area(); }\n',
  'rs/Cargo.toml':
    '[package]\nname = "smoke"\nversion = "0.1.0"\nedition = "2021"\n',
  'rs/src/main.rs':
    'fn helper(x: u32) -> u32 {\n    x + 1\n}\n\nfn main() {\n    let y = helper(2);\n    println!("{}", helper(y));\n}\n',
};

/** Structure answers, stated beside the files that hold them (1-based lines). */
export const EXPECT = {
  /** Free `runTask(…)` calls in calls.ts (not the comment, string or receiver call). */
  freeRunTaskLines: [5, 9],
  /** The receiver call `client.runTask(…)`. */
  receiverRunTaskLine: 7,
  /** Calls inside `outer` that name runTask, free or by receiver. */
  runTaskInsideOuter: [5, 7],
  /** Declarations an outline of local/src lists, by name. */
  srcDeclarations: [
    'prose',
    'runTask',
    'outer',
    'longUnicode',
    'afterLong',
    'Client',
    'dispatch',
    'settings',
  ],
  longUnicode: { start: 1, end: 613 },
  receiverSendLine: 3,
  /** sem/: where compute (service.js:2) is defined, through the barrel alias. */
  computeDefinition: 'core.js:1',
  /** Every reference the TypeScript server reports for core (core.js:1), declaration included. */
  coreReferenceFiles: ['barrel.js', 'core.js', 'entry.js', 'service.js'],
  coreCallers: ['entry', 'service'],
  entryCallees: ['core', 'service'],
  shapeTypeDefinition: 'types.ts:1',
  shapeImplementation: 'types.ts:2',
  namedCircleSupertype: 'Circle',
  circleSubtype: 'NamedCircle',
  areaHover: 'Shape.area(): number',
  serviceDiagnosticCode: 7006,
  typesDeclarations: ['Shape', 'Circle', 'NamedCircle', 'shape', 'unicode'],
  rustHelper: {
    definition: 1,
    references: [1, 6, 7],
    hover: 'fn helper(x: u32) -> u32',
  },
  /** graph: imports and the one cycle of sem/. */
  semImports: [
    ['barrel.js', 'core.js'],
    ['service.js', 'barrel.js'],
    ['entry.js', 'service.js'],
    ['entry.js', 'core.js'],
    ['cycle-a.js', 'cycle-b.js'],
    ['cycle-b.js', 'cycle-a.js'],
  ],
  semCycle: ['cycle-a.js', 'cycle-b.js'],
};

/** Writes every fixture file under `work`; returns the paths written. */
export function writeFixtures(work) {
  for (const [file, text] of Object.entries(FILES)) {
    const target = path.join(work, file);
    fs.mkdirSync(path.dirname(target), { recursive: true });
    fs.writeFileSync(target, text);
  }
  return Object.keys(FILES);
}

/** The lines of a fixture file, without the final empty piece. */
export const linesOf = file => {
  const text = FILES[file];
  const lines = text.split('\n');
  if (lines.at(-1) === '') lines.pop();
  return lines;
};

/** 1-based numbers of the lines of `file` that `pattern` matches. */
export const lineNumbers = (file, pattern) =>
  linesOf(file).flatMap((line, i) => (pattern.test(line) ? [i + 1] : []));

/** How many times `pattern` (global) occurs in `file`. */
export const occurrences = (file, pattern) =>
  (FILES[file].match(pattern) ?? []).length;

/** The files under `dir` (a FILES prefix), relative to the work folder, sorted. */
export const filesUnder = dir =>
  Object.keys(FILES)
    .filter(file => file.startsWith(`${dir}/`))
    .sort();

/** Size of a fixture file in bytes. */
export const bytesOf = file => Buffer.byteLength(FILES[file]);

// Readers of the numbered row grammar, one per row kind: a change of a row's form is an edit here only.

/**
 * A numbered source row's gutter: its line number and the mark after it, `N:` (a selected or hit line) or `N-` (a
 * context line); builds before the marks wrote `N<TAB>`. The rest of the row is the line's text, unchanged.
 */
export const GUTTER = /^(\d+)([\t:-])/;

/** A numbered source row as `{line, mark, text}`, or undefined when the line is no source row. */
export function sourceRow(row) {
  const gutter = GUTTER.exec(row);
  return gutter
    ? {
        line: Number(gutter[1]),
        mark: gutter[2],
        text: row.slice(gutter[0].length),
      }
    : undefined;
}

/** The line number a numbered read row states, or NaN. */
export const rowLine = row => sourceRow(row)?.line ?? NaN;

/** A lead block's marker line (`[outline]`, `[outline: top level]`, `[hits]`) and the line between two windows. */
const MARKER = /^\[[^\]]+\]$/;
const SEPARATOR = '--';

/**
 * A read's content as its lead block and its body. Only the content's first line can open a lead: a marker line,
 * then rows that are no source rows whatever their digits, closed by the first `--`. `problem` names a lead that
 * never closes.
 */
export function readContent(content) {
  const lines = content.split('\n');
  if (lines.at(-1) === '') lines.pop();
  if (!MARKER.test(lines[0] ?? '')) return { body: lines };
  const close = lines.indexOf(SEPARATOR);
  const lead = {
    marker: lines[0],
    rows: lines.slice(1, close < 0 ? lines.length : close),
  };
  return close < 0
    ? { lead, body: [], problem: `${lines[0]} has no closing ${SEPARATOR}` }
    : { lead, body: lines.slice(close + 1) };
}

/**
 * The text numbered source rows state, as `file` holds it: the lead block left out, each number skipped inside a
 * window put back as the empty line it stands for, `--` kept between windows. Undefined when the lead never closes,
 * a body line is no source row, or a number does not increase (a line repeated or out of order), so a check that
 * compares it fails.
 */
export function unnumbered(content) {
  const { body, problem } = readContent(content);
  if (problem) return undefined;
  const out = [];
  let open;
  let last = 0;
  for (const line of body) {
    if (line === SEPARATOR) {
      out.push(SEPARATOR);
      open = undefined;
      continue;
    }
    const row = sourceRow(line);
    if (!row || row.line <= last) return undefined;
    if (open !== undefined)
      for (let skipped = open + 1; skipped < row.line; skipped += 1)
        out.push('');
    out.push(row.text);
    open = row.line;
    last = row.line;
  }
  return out.join('\n');
}

/**
 * A `[hits]` lead row as `{start, end, name, hits}`: on a paged read `S-E:name (hits a, b)` for a run of hits
 * inside one declaration, `F:(hits a, b)` (no end, no name) for a run outside any; on a one-page read `S-E:name`
 * (no hits: the body shows each). Undefined for any other row.
 */
export function hitsLeadRow(row) {
  const parts = /^(\d+)(?:-(\d+))?:(.*?)(?: ?\(hits (\d+(?:, \d+)*)\))?$/.exec(
    row
  );
  return parts &&
    (parts[4] !== undefined || (parts[2] !== undefined && parts[3]))
    ? {
        start: Number(parts[1]),
        end: parts[2] === undefined ? undefined : Number(parts[2]),
        name: parts[3] || undefined,
        hits:
          parts[4] === undefined ? undefined : parts[4].split(', ').map(Number),
      }
    : undefined;
}

/**
 * The tag words a row's trailing ` (…)` group may hold, each with the grammar of its value: hit rows (`in`,
 * `declares`, `to`, `col`, `endcol`, `count`, `lines`, `role`, `at`, `through`, `source`), declaration and call rows
 * (`end`, `doc`, `start`, `members`, `exported`, `as`, `parent`, `path`, `via`, `test`), count entries (`terms`),
 * and `more {json}`, always last. A value off its grammar makes the group no tag group, so the row keeps it as text
 * and a check on that row fails.
 */
const NUMBERS = /^\d+(?:\|\d+)*$/;
const WORD = /^\S+$/;
const TAG_VALUES = {
  in: NUMBERS,
  declares: NUMBERS,
  to: NUMBERS,
  col: NUMBERS,
  endcol: NUMBERS,
  count: NUMBERS,
  lines: NUMBERS,
  terms: NUMBERS,
  end: NUMBERS,
  doc: NUMBERS,
  start: NUMBERS,
  members: NUMBERS,
  role: WORD,
  source: WORD,
  test: WORD,
  path: WORD,
  as: WORD,
  at: /^\d+(?::\d+)?(?:\|\d+(?::\d+)?)*$/,
  through: /^\S+(?: at (?:\S+:)?\d+)?$/,
  via: /^\S+(?: at (?:\S+:)?\d+)?$/,
  parent: /^\S+(?: at \d+)?$/,
  exported: true,
};

/** A tag group's inside (`col 5, count 60`) as `{word: value}` (a flag word: `true`), or undefined off the grammar. */
function tagList(inside) {
  const tags = {};
  let rest = inside;
  while (rest) {
    if (rest.startsWith('more ')) {
      try {
        tags.more = JSON.parse(rest.slice(5));
      } catch {
        return undefined;
      }
      return tags.more && typeof tags.more === 'object' ? tags : undefined;
    }
    const comma = rest.indexOf(', ');
    const part = comma < 0 ? rest : rest.slice(0, comma);
    rest = comma < 0 ? '' : rest.slice(comma + 2);
    const space = part.indexOf(' ');
    const word = space < 0 ? part : part.slice(0, space);
    const grammar = TAG_VALUES[word];
    if (grammar === true && space < 0) tags[word] = true;
    else if (
      grammar instanceof RegExp &&
      space > 0 &&
      grammar.test(part.slice(space + 1))
    )
      tags[word] = part.slice(space + 1);
    else return undefined;
  }
  return Object.keys(tags).length ? tags : undefined;
}

/**
 * A row's text and its trailing tag group: `{text, tags}`, `tags` `{}` when the row has none. The group is the last
 * ` (…)` (or a whole `(…)` text) whose inside reads as tags.
 */
export function splitTags(row) {
  const value = String(row);
  if (value.endsWith(')'))
    for (let at = value.length; at > 0;) {
      at = value.lastIndexOf('(', at - 1);
      if (at < 0) break;
      if (at > 0 && value[at - 1] !== ' ') continue;
      const tags = tagList(value.slice(at + 1, -1));
      if (tags) return { text: value.slice(0, Math.max(0, at - 1)), tags };
    }
  return { text: value, tags: {} };
}

/** The sites a hit or call row's tags state, `L:C` each (`at L:C|L:C`, else its own line and `col`). */
export const sitesOf = row =>
  row.tags.at
    ? row.tags.at.split('|')
    : [`${row.line}${row.tags.col ? `:${row.tags.col}` : ''}`];

/**
 * A declaration, call or symbol row: `N:<indent><kind> <name>[ (tags)]` or `A-B:…` for a span, as `{line, end,
 * depth, kind, name, tags}` (`kind` `-` when it has none); undefined for any other string. The object form of older
 * builds (`{symbolName, kind, line, endLine}`) reads alike.
 */
export function declarationRow(row) {
  if (row && typeof row === 'object')
    return {
      line: row.line,
      end: row.endLine ?? row.line,
      depth: 0,
      kind: row.kind,
      name: row.symbolName,
      tags: { ...(row.path ? { path: row.path } : {}) },
    };
  const gutter = /^(\d+)(?:-(\d+))?:( *)(\S+)(?: (.*))?$/.exec(String(row));
  if (!gutter) return undefined;
  const { text, tags } = splitTags(gutter[5] ?? '');
  return {
    line: Number(gutter[1]),
    end: Number(gutter[2] ?? gutter[1]),
    depth: gutter[3].length / 2,
    kind: gutter[4],
    name: text || undefined,
    tags,
  };
}

/**
 * A match of a hit list (localSearch, structureSearch match, lspSearch) as its rows `{line, mark, text, tags}`. A hit alone is
 * `N:text[ (tags)]`; a hit with context is its numbered window alone (`N-text` context rows, the hit's own `N:` row
 * carrying its tags). A one-line `A-B:kind name (tags)` string is a call or symbol row (`mark: 'span'`, with
 * `end`, `kind` and `name`). An object (a diagnostic, or an older build's row) is one `:` row of its `line` and
 * `value`. A line that is no row has no `line`, so a check on it fails.
 */
export function matchRows(match) {
  if (match && typeof match === 'object')
    return [
      {
        line: match.line,
        mark: ':',
        text: match.value ?? match.text ?? match.message,
        tags: {},
      },
    ];
  const value = String(match);
  if (!value.includes('\n') && /^\d+-\d+:/.test(value)) {
    const call = declarationRow(value);
    return [{ ...call, mark: 'span', text: call?.name }];
  }
  return value.split('\n').map(line => {
    const row = sourceRow(line);
    if (!row) return { line: undefined, mark: undefined, text: line, tags: {} };
    return row.mark === ':'
      ? { ...row, ...splitTags(row.text) }
      : { ...row, tags: {} };
  });
}

/**
 * A listing entry's facts as `{number, lineCount, terms, lines, modifiedAt}`: the leading bare number is a count
 * entry's count (`name (<count>[, terms A|B][, lines A|B])`) or a details entry's bytes (`name (<bytes>, <N>
 * line[s][, <modifiedAt>])`); a fact off these forms lands in `other`. Values the entry does not state stay
 * undefined.
 */
export function entryFacts(facts = []) {
  const out = {};
  for (const [index, fact] of facts.entries()) {
    const lines = /^(\d+) lines?$/.exec(fact);
    const tagged = /^(terms|lines) (\d+(?:\|\d+)*)$/.exec(fact);
    if (lines) out.lineCount = Number(lines[1]);
    else if (tagged) out[tagged[1]] = tagged[2].split('|').map(Number);
    else if (index === 0 && /^\d+$/.test(fact)) out.number = Number(fact);
    else if (/^\d{4}-\d\d-\d\dT/.test(fact)) out.modifiedAt = fact;
    else out.other = [...(out.other ?? []), fact];
  }
  return out;
}

/**
 * A listing (structureSearch, ghStructure, a search's count or files view) as `{path, facts}` entries. A string entry
 * is a path the next call takes unchanged, its facts in a trailing ` (…)`; a `{"<folder>/": [names]}` group names
 * each entry as folder + name, a name or a `{name, …}` row; the `{dir, files}` group of older builds' search views as
 * `dir/name`.
 */
export function listingEntries(listing) {
  const entry = (name, folder = '') => {
    const parts = /^(.+?)(?: \(([^()]*)\))?$/.exec(String(name?.name ?? name));
    return { path: `${folder}${parts?.[1]}`, facts: parts?.[2]?.split(', ') };
  };
  return (listing?.files ?? []).flatMap(item => {
    if (typeof item === 'string') return [entry(item)];
    if (item && Array.isArray(item.files) && typeof item.dir === 'string')
      return item.files.map(name => entry(name, `${item.dir}/`));
    const groups = Object.entries(item ?? {});
    return groups.length === 1 &&
      groups[0][0].endsWith('/') &&
      Array.isArray(groups[0][1])
      ? groups[0][1].map(name => entry(name, groups[0][0]))
      : [{ path: undefined, facts: undefined }];
  });
}
