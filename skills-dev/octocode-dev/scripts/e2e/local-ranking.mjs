// Local tier, lane local-ranking: lspSearch member name paths (Class/method), on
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
};

/** Structure answers, stated beside the files that hold them (1-based lines). */
const EXPECT = {
  /** The name line of each `area` and of each `scale` overload in nav/shapes.ts. */
  areaLines: { 'Circle/area': 3, 'Square/area': 10, 'Outer/Inner/area': 20 },
  scaleLines: [13, 14, 15],
  /** The body line a definition of Square/area shows whole. */
  squareAreaBody: 'return this.side * this.side;',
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
];
