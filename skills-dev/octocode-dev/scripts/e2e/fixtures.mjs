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

/** The text of `file` rebuilt from numbered read rows ("N\tline"), without the numbers. */
export function unnumbered(content) {
  const lines = content.split('\n');
  if (lines.at(-1) === '') lines.pop();
  return lines.map(line => line.replace(/^\d+\t/, '')).join('\n');
}
