// Local tier, lane local-ranking: lspSearch member name paths (Class/method) and localSearch relevance ranking, on
// files this module writes itself (FILES) under the run's work folder, offline. The owner wires
// `localRankingCases` into ../e2e.mjs beside `localCases`.
import fs from 'node:fs';
import path from 'node:path';
import { data, errorOf, rows } from './harness.mjs';
import { matchRows } from './fixtures.mjs';

/** The files these cases read, by path under the work folder. */
export const FILES = {
  'nav/shapes.ts': [
    'export class Circle {',
    '  radius = 1;',
    '  area(): number {',
    '    return Math.PI * this.radius * this.radius;',
    '  }',
    '}',
    '',
    'export class Square {',
    '  side = 1;',
    '  area(): number {',
    '    return this.side * this.side;',
    '  }',
    '  scale(by: number): void;',
    '  scale(by: string): void;',
    '  scale(by: unknown): void {}',
    '}',
    '',
    'export namespace Outer {',
    '  export class Inner {',
    '    area(): number {',
    '      return 0;',
    '    }',
    '  }',
    '}',
    '',
  ].join('\n'),
  'rank/src/cache/evict.ts': [
    '// Evict expired cache entries on a timer.',
    'export function evictExpiredEntries(cache: Cache) {',
    '  for (const entry of cache.entries()) {',
    '    if (entry.expired()) cache.evict(entry.key);',
    '  }',
    '}',
    '',
  ].join('\n'),
  'rank/src/cache/store.ts': [
    'export class Cache {',
    '  private store = new Map<string, Entry>();',
    '  entries() { return this.store.values(); }',
    '}',
    '',
  ].join('\n'),
  'rank/src/net/client.ts':
    'export function fetchJson(url: string) {\n  return fetch(url).then((response) => response.json());\n}\n',
  'rank/src/net/retry.ts':
    '// Retry a request; entries of the backoff table are milliseconds.\nexport const BACKOFF_ENTRIES = [100, 200, 400];\n',
  'rank/docs/notes.md':
    'The cached responses live under tmp/ and are never expiredish.\n',
};

/** Structure answers, stated beside the files that hold them (1-based lines). */
const EXPECT = {
  /** The name line of each `area` and of each `scale` overload in nav/shapes.ts. */
  areaLines: { 'Circle/area': 3, 'Square/area': 10, 'Outer/Inner/area': 20 },
  scaleLines: [13, 14, 15],
  /** The body line a definition of Square/area shows whole. */
  squareAreaBody: 'return this.side * this.side;',
  /** The file a relevance ranking of the question puts first. */
  rankedFirst: 'rank/src/cache/evict.ts',
  question: ['where are expired cache entries evicted'],
};

/** Writes FILES under the run's work folder (once per run). */
function writeFiles(run) {
  for (const [file, text] of Object.entries(FILES)) {
    const target = path.join(run.cwd, file);
    fs.mkdirSync(path.dirname(target), { recursive: true });
    fs.writeFileSync(target, text);
  }
}

const text = value => JSON.stringify(value);
/** `file:line` of every hit row (`N:`) of a reply's first row; a row without a line reads `file:undefined`. */
const hits = reply =>
  (data(reply).files ?? []).flatMap(file =>
    (file.matches ?? []).flatMap(match =>
      matchRows(match)
        .filter(row => row.mark === ':')
        .map(row => `${file.path}:${row.line}`)
    )
  );
/** Whether a reply has hits and every one names its line. */
const located = reply =>
  hits(reply).length > 0 && hits(reply).every(hit => /:\d+$/.test(hit));
/** The ranked paths of a relevance row, in rank order. */
const ranked = reply => (data(reply).files ?? []).map(file => file.path);

export const localRankingCases = [
  [
    'lspSearch',
    'member name paths (Class/method)',
    async run => {
      writeFiles(run);
      const q = query => ({
        queries: [{ path: 'nav/shapes.ts', ...query }],
      });
      for (const [symbolName, line] of Object.entries(EXPECT.areaLines)) {
        const reply = await run.call('lspSearch', q({ symbolName }), {
          label: symbolName,
        });
        if (
          data(reply).lsp?.serverAvailable === false ||
          /no language server/i.test(text(reply))
        )
          return run.unverified(
            'name paths',
            'typescript-language-server not found'
          );
        run.check(
          `${symbolName} resolves to line ${line}`,
          hits(reply).includes(`nav/shapes.ts:${line}`),
          hits(reply)
        );
      }
      const body = await run.call(
        'lspSearch',
        q({ symbolName: 'Square/area' })
      );
      run.check(
        'a definition by name path shows the whole member',
        text(data(body)).includes(EXPECT.squareAreaBody),
        data(body)
      );
      const callers = await run.call(
        'lspSearch',
        q({ operation: 'callers', symbolName: 'Square/area' })
      );
      run.check(
        'every anchored operation takes a name path',
        !errorOf(callers),
        data(callers)
      );
      const ambiguous = await run.call(
        'lspSearch',
        q({ symbolName: 'Square/scale' })
      );
      const leads = (data(ambiguous).related ?? []).map(
        lead => lead.input?.queries?.[0]?.line
      );
      run.check(
        'an ambiguous path is refused naming every candidate line',
        errorOf(ambiguous) &&
          EXPECT.scaleLines.every(line =>
            errorOf(ambiguous).includes(`line ${line} (`)
          ),
        data(ambiguous)
      );
      run.check(
        'each candidate is a related call sending its line',
        text(leads) === text(EXPECT.scaleLines),
        data(ambiguous).related
      );
      // Each lead anchors on its candidate; what a definition of an overload
      // signature answers is the server's (tsgo names the implementation).
      for (const lead of data(ambiguous).related ?? []) {
        const chosen = await run.call(lead.tool, lead.input, {
          label: `the candidate at line ${lead.input?.queries?.[0]?.line}`,
        });
        run.check(
          `the candidate at line ${lead.input?.queries?.[0]?.line} runs`,
          !errorOf(chosen) && located(chosen),
          data(chosen)
        );
      }
      const missing = await run.call(
        'lspSearch',
        q({ symbolName: 'Triangle/area' })
      );
      run.check(
        'a path the outline lacks names where its member is declared',
        Object.keys(EXPECT.areaLines).every(name =>
          (errorOf(missing) ?? '').includes(name)
        ),
        data(missing)
      );
    },
  ],
  [
    'localSearch',
    'relevance: ranked files, one order, pages',
    async run => {
      writeFiles(run);
      const query = extra => ({
        queries: [
          {
            path: 'rank',
            matchString: EXPECT.question,
            view: 'relevance',
            ...extra,
          },
        ],
      });
      const first = await run.call('localSearch', query());
      const order = ranked(first);
      run.check(
        'the file about the question ranks first',
        order[0] === EXPECT.rankedFirst,
        order
      );
      run.check(
        'a word only a longer word spells (cached) ranks nothing',
        !order.some(file => file.endsWith('notes.md')) &&
          !order.some(file => file.endsWith('client.ts')),
        order
      );
      const files = data(first).files ?? [];
      run.check(
        'each file states its score, its words and its best lines',
        files.length > 0 &&
          files.every(
            file =>
              file.score > 0 &&
              Object.keys(file.terms ?? {}).length > 0 &&
              (file.matches ?? []).length > 0
          ),
        files
      );
      run.check(
        'scores never rise down the ranking',
        files.every(
          (file, at) => at === 0 || file.score <= files[at - 1].score
        ),
        files.map(file => file.score)
      );
      const again = await run.call('localSearch', query(), {
        label: 'the same ranking again',
      });
      run.check(
        'the same request ranks the same way',
        text(rows(again)) === text(rows(first)),
        { first: order, again: ranked(again) }
      );
      const input = query({ limit: 1 });
      const pages = await run.pages('localSearch', input, {
        label: 'relevance pages',
      });
      run.check(
        'pages of one file rebuild the ranking once, in order',
        text(pages.flatMap(ranked)) === text(order),
        { pages: pages.map(ranked), whole: order }
      );
      run.walkCli('localSearch', input, { label: 'relevance pages' });
      const refused = await run.call(
        'localSearch',
        query({ regexEngine: 'rust' }),
        { label: 'a regex beside relevance' }
      );
      run.check(
        'a regex beside relevance is refused',
        Boolean(errorOf(refused)),
        refused
      );
    },
  ],
];
