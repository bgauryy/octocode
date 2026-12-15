// Local tier: localSearch, localFetch, structureSearch and lspSearch on the fixtures, offline.
import fs from 'node:fs';
import path from 'node:path';
import { spawnSync } from 'node:child_process';
import {
  Run,
  data,
  environment,
  errorOf,
  mcpSession,
  rows,
  warningsOf,
} from './harness.mjs';
import {
  EXPECT,
  FILES,
  GUTTER,
  bytesOf,
  entryFacts,
  filesUnder,
  hitsLeadRow,
  lineNumbers,
  linesOf,
  listingEntries,
  matchRows,
  occurrences,
  readContent,
  rowLine,
  sitesOf,
  unnumbered,
} from './fixtures.mjs';

const HITS = 'local/data/hits.txt';
/** Every row of every match of a localSearch reply, in order, each with its file's path. */
const matchRowsOf = reply =>
  (data(reply).files ?? []).flatMap(file =>
    (file.matches ?? []).flatMap(match =>
      matchRows(match).map(row => ({ path: file.path, ...row }))
    )
  );
/** The hit rows (`N:`) of a localSearch reply. */
const hitRowsOf = reply => matchRowsOf(reply).filter(row => row.mark === ':');
/** `path:line` of each hit row of a localSearch reply, in order. */
const at = reply => hitRowsOf(reply).map(row => `${row.path}:${row.line}`);
/** Whether every hit row's text is its line of the fixture, exactly. */
const hitTextsExact = hits =>
  hits.length > 0 &&
  hits.every(row => row.text === linesOf(row.path)[row.line - 1]);
const text = value => JSON.stringify(value);
const contentOf = pages => pages.map(page => data(page).content ?? '').join('');
/** Paths of a structureSearch listing. */
const listed = reply => listingEntries(data(reply)).map(entry => entry.path);
const nearMiss = (run, reply, field, label) =>
  run.check(
    `${label}: near miss names ${field}`,
    errorOf(reply) && text(reply).includes(field),
    reply
  );
/** File names of a `view: "files"` reply, whatever its grouping. */
const listedNames = row =>
  listingEntries(row).map(entry => entry.path && path.basename(entry.path));
/** `file:line` (file by its name) of each hit row (`N:`) of an lspSearch or structureSearch match reply, in order. */
const lspAt = reply =>
  hitRowsOf(reply).map(row => `${path.basename(row.path)}:${row.line}`);
/** The call rows (`A-B:kind name (tags)`) of an lspSearch callers or callees reply, each with its file's path. */
const callRowsOf = reply =>
  matchRowsOf(reply).filter(row => row.mark === 'span');
/**
 * Whether each `L:C` site of `row` (in `file`, 1-based UTF-16 columns) is a call: the text there is `name(`, or any
 * called identifier when `name` is undefined (a call through an alias).
 */
const sitesName = (file, row, name) =>
  sitesOf(row).length > 0 &&
  sitesOf(row).every(site => {
    const [line, column] = site.split(':').map(Number);
    const at = (linesOf(file)[line - 1] ?? '').slice(column - 1);
    return (
      Number.isInteger(column) &&
      (name === undefined
        ? /^[A-Za-z_$][\w$]*\(/.test(at)
        : at.startsWith(`${name}(`))
    );
  });

// Memory storage keeps the two processes out of the shared server pool.
// Each must answer hover on its first open, before a diagnostic request.
async function coldRustHover(run, input) {
  const env = environment({
    work: run.cwd,
    home: fs.mkdtempSync(path.join(run.env.TMPDIR, 'rust-')),
    tmp: run.env.TMPDIR,
    extra: {
      OCTOCODE_TOOLS_PRESET: 'full',
      OCTOCODE_STORAGE_MODE: 'memory',
      OCTOCODE_LSP_PREWARM: 'off',
    },
  });
  const mcp = await mcpSession(run.bin, { env, cwd: run.cwd });
  const cold = new Run({
    bin: run.bin,
    cwd: run.cwd,
    env,
    mcp,
    tools: run.tools,
  });
  cold.current = run.current;
  cold.sent = run.sent;
  try {
    const reply = await cold.call('lspSearch', input, {
      label: 'cold Rust hover',
    });
    const result = data(reply);
    run.check(
      'cold hover gives the Rust signature',
      result?.hover?.contents?.value?.includes(EXPECT.rustHelper.hover),
      reply
    );
    // A successful server response omits its healthy receipt. An unavailable
    // diagnostic report remains visible and must fail even on both surfaces.
    run.check(
      'cold hover has no diagnostic gaps or warnings',
      result?.hover && !result.lsp && !warningsOf(reply).length,
      reply
    );
  } finally {
    run.check('cold Rust MCP session closes', await mcp.close());
  }
}

export const localCases = [
  [
    'localSearch',
    'text, counts and views',
    async run => {
      const wanted = lineNumbers(HITS, /\bbeacon\b/).map(
        line => `${HITS}:${line}`
      );
      const lines = await run.call('localSearch', {
        queries: [{ rgCommand: `rg -w beacon ${HITS}` }],
      });
      run.check(
        'matching lines equal the text',
        text(at(lines)) === text(wanted) &&
          matchRowsOf(lines).every(row => row.mark === ':') &&
          hitTextsExact(hitRowsOf(lines)),
        { got: at(lines).length, want: wanted.length }
      );
      const count = await run.call('localSearch', {
        queries: [{ rgCommand: `rg -w --count-matches beacon ${HITS}` }],
      });
      run.check(
        'countMatches counts occurrences',
        data(count).matchCount === occurrences(HITS, /\bbeacon\b/g),
        data(count)
      );
      const countLines = await run.call('localSearch', {
        queries: [{ rgCommand: `rg -w -c beacon ${HITS}` }],
      });
      run.check(
        'countLines counts lines',
        text(data(countLines)).includes(`"matchedLineCount":${wanted.length}`),
        data(countLines)
      );
      const files = await run.call('localSearch', {
        queries: [{ rgCommand: "rg -l -g '*.txt' beacon local/data" }],
      });
      const without = await run.call('localSearch', {
        queries: [
          {
            rgCommand: "rg --files-without-match -g '*.txt' beacon local/data",
          },
        ],
      });
      run.check(
        'files: the files with a hit',
        text(data(files)).includes('hits.txt') &&
          text(data(files)).includes('longline.txt') &&
          !text(data(files)).includes('none.txt'),
        data(files)
      );
      run.check(
        'filesWithout: the files with none',
        text(data(without)).includes('none.txt') &&
          text(data(without)).includes('empty.txt') &&
          !text(data(without)).includes('hits.txt'),
        data(without)
      );
      const only = await run.pages('localSearch', {
        queries: [{ rgCommand: `rg -o 'beacon(?:less)?' ${HITS}` }],
      });
      // Every match at its line and column, in order: computed from the fixture's text.
      const every = [];
      linesOf(HITS).forEach((line, index) => {
        for (const found of line.matchAll(/beacon(?:less)?/g)) {
          every.push({
            value: found[0],
            line: index + 1,
            col: found.index + 1,
          });
        }
      });
      const spelled = only.flatMap(matchRowsOf).map(row => ({
        value: row.text,
        line: row.line,
        col: Number(row.tags.col),
      }));
      run.check(
        'matchOnly lists every match where it is',
        text(spelled) === text(every),
        { got: spelled.length, want: every.length }
      );
      const content = await run.call('localSearch', {
        queries: [{ rgCommand: `rg -B 1 beaconless ${HITS}` }],
      });
      // A hit with context is its window alone: the line before as a context row, the hit as its own `:` row.
      const windows = (data(content).files?.[0]?.matches ?? [])
        .slice(0, 2)
        .map(matchRows);
      const firstTwo = lineNumbers(HITS, /beaconless/).slice(0, 2);
      run.check(
        'content view with context',
        text(windows.map(rows => rows.map(row => `${row.mark}${row.line}`))) ===
          text(firstTwo.map(line => [`-${line - 1}`, `:${line}`])) &&
          windows.every(rows =>
            rows.every(row => row.text === linesOf(HITS)[row.line - 1])
          ),
        data(content)
      );
    },
  ],
  [
    'localSearch',
    'pages, empty answer, near miss, long line, freshness',
    async run => {
      const wanted = lineNumbers(HITS, /\bbeacon\b/).map(
        line => `${HITS}:${line}`
      );
      const input = {
        queries: [{ rgCommand: `rg -w beacon ${HITS}` }],
        responseChars: 1200,
      };
      const pages = await run.pages('localSearch', input);
      run.check(
        'pages hold every hit once, in order',
        text(pages.flatMap(at)) === text(wanted) &&
          hitTextsExact(pages.flatMap(hitRowsOf)),
        { pages: pages.length, got: pages.flatMap(at).length }
      );
      run.walkCli('localSearch', input);
      const empty = await run.call('localSearch', {
        queries: [{ rgCommand: `rg not_present_741 ${HITS}` }],
      });
      run.check(
        'empty answer names what it scanned',
        data(empty).filesScanned === 1 &&
          (data(empty).files ?? []).length === 0,
        data(empty)
      );
      // A structured row is refused with the command that states it, and
      // a flag the reader lacks is named, never ignored.
      nearMiss(
        run,
        await run.call('localSearch', {
          queries: [{ path: HITS, matchString: ['beacon'] }],
        }),
        'rgCommand',
        'a structured row'
      );
      nearMiss(
        run,
        await run.call('localSearch', {
          queries: [{ rgCommand: `rg --passthru beacon ${HITS}` }],
        }),
        '--passthru',
        'an unread flag'
      );
      const long = await run.call('localSearch', {
        queries: [{ rgCommand: 'rg beacon local/data/longline.txt' }],
      });
      const lead = (data(long).related ?? []).find(
        call => call.tool === 'localFetch'
      );
      run.check(
        'a long line shows a window and leads to the whole line',
        data(long).matchCount === 1 && lead,
        data(long)
      );
      if (lead) {
        const read = await run.pages(lead.tool, lead.input, {
          label: 'the lead',
        });
        run.check(
          'the lead returns the line exactly',
          unnumbered(contentOf(read)) ===
            FILES['local/data/longline.txt'].trimEnd(),
          contentOf(read).length
        );
      }
      fs.mkdirSync(path.join(run.cwd, 'fresh'), { recursive: true });
      fs.writeFileSync(path.join(run.cwd, 'fresh/hits.txt'), FILES[HITS]);
      const before = await run.call('localSearch', {
        queries: [{ rgCommand: 'rg -w --count-matches beacon fresh/hits.txt' }],
      });
      fs.writeFileSync(
        path.join(run.cwd, 'fresh/hits.txt'),
        FILES[HITS].replace('000 beacon beacon', '000 signal signal')
      );
      const after = await run.call('localSearch', {
        queries: [{ rgCommand: 'rg -w --count-matches beacon fresh/hits.txt' }],
      });
      run.check(
        'an edit shows on the next call',
        data(after).matchCount === data(before).matchCount - 2,
        { before: data(before).matchCount, after: data(after).matchCount }
      );
    },
  ],
  [
    'localFetch',
    'views, ranges and the exact default',
    async run => {
      const lines = linesOf('local/src/calls.ts');
      const range = await run.call('localFetch', {
        queries: [
          {
            path: 'local/src/calls.ts',
            ranges: [{ startLine: 4, endLine: 8 }],
          },
        ],
      });
      run.check(
        'a read without view is exact',
        unnumbered(data(range).content ?? '') ===
          lines.slice(3, 8).join('\n') && data(range).minified === undefined,
        data(range)
      );
      // Each field one level from its place: the range beside `ranges`, the view beside the rows, the page size in one.
      const misplaced = await run.call('localFetch', {
        queries: [
          {
            path: 'local/src/calls.ts',
            startLine: 4,
            endLine: 8,
            responseChars: 6000,
          },
        ],
        view: 'content',
      });
      run.check(
        'fields one level off read as sent in their place, and are named',
        data(misplaced).content === data(range).content &&
          [
            'startLine as ranges[0].startLine',
            'view as queries[0].view',
            'queries[0].responseChars as responseChars',
          ].every(reading =>
            warningsOf(misplaced).some(line => line.includes(reading))
          ),
        { data: data(misplaced), warnings: warningsOf(misplaced) }
      );
      const content = await run.call('localFetch', {
        queries: [
          {
            path: 'local/src/calls.ts',
            ranges: [{ startLine: 4, endLine: 8 }],
            view: 'content',
          },
        ],
      });
      run.check(
        'view content equals the default',
        data(content).content === data(range).content,
        data(content)
      );
      const compact = await run.call('localFetch', {
        queries: [{ path: 'local/src/config.ts', view: 'compact' }],
      });
      run.check(
        'view compact strips comments, keeps line numbers and says minified',
        data(compact).minified === true &&
          !text(data(compact)).includes('how often') &&
          (data(compact).content ?? '')
            .split('\n')
            .some(line => GUTTER.test(line)),
        data(compact)
      );
      const symbols = await run.call('localFetch', {
        queries: [{ path: 'local/src/calls.ts', view: 'symbols' }],
      });
      run.check(
        'view symbols lists the declarations',
        ['runTask', 'outer', 'prose'].every(name =>
          text(data(symbols)).includes(name)
        ),
        data(symbols)
      );
      const overlap = await run.call('localFetch', {
        queries: [
          {
            path: 'local/src/calls.ts',
            ranges: [
              { startLine: 1, endLine: 3 },
              { startLine: 3, endLine: 5 },
            ],
          },
        ],
      });
      const numbers = (data(overlap).content ?? '')
        .split('\n')
        .filter(Boolean)
        .map(rowLine);
      run.check(
        'overlapping ranges merge once, in order',
        text(numbers) === text([1, 2, 3, 4, 5]),
        numbers
      );
      const block = await run.pages(
        'localFetch',
        {
          queries: [
            {
              path: 'local/src/long.ts',
              matchString: ['function longUnicode'],
              block: true,
            },
          ],
          responseChars: 1500,
        },
        { label: 'block' }
      );
      const { start, end } = EXPECT.longUnicode;
      run.check(
        'block returns the whole declaration, no more',
        unnumbered(contentOf(block)) ===
          linesOf('local/src/long.ts')
            .slice(start - 1, end)
            .join('\n'),
        { pages: block.length }
      );
      // Past one page, page 1 leads with [hits]: the hit line inside its declaration's span.
      const lead = readContent(contentOf(block)).lead;
      const hitsLead = {
        start,
        end,
        name: 'longUnicode',
        hits: lineNumbers('local/src/long.ts', /function longUnicode/),
      };
      run.check(
        'the [hits] lead names the hit inside its declaration span',
        lead?.marker === '[hits]' &&
          text(lead.rows.map(hitsLeadRow)) === text([hitsLead]),
        { lead, want: hitsLead }
      );
    },
  ],
  [
    'localFetch',
    'pages, long line, errors, freshness',
    async run => {
      const input = { queries: [{ path: HITS }], responseChars: 600 };
      const pages = await run.pages('localFetch', input);
      run.check(
        'pages rebuild the file once',
        unnumbered(contentOf(pages)) === FILES[HITS].trimEnd(),
        { pages: pages.length }
      );
      run.walkCli('localFetch', input);
      const long = await run.pages(
        'localFetch',
        { queries: [{ path: 'local/data/longline.txt' }], responseChars: 4000 },
        { label: 'long line' }
      );
      run.check(
        'a 9,000-character line rebuilds exactly from its pages',
        unnumbered(contentOf(long)) ===
          FILES['local/data/longline.txt'].trimEnd(),
        { pages: long.length }
      );
      const empty = await run.call('localFetch', {
        queries: [{ path: 'local/data/empty.txt' }],
      });
      run.check('an empty file is no error', !errorOf(empty), empty);
      const missing = await run.call('localFetch', {
        queries: [{ path: 'local/data/missing.txt' }],
      });
      run.check(
        'a missing file names its path',
        errorOf(missing) && text(missing).includes('missing.txt'),
        missing
      );
      const span = await run.call('localFetch', {
        queries: [{ path: 'local/src/calls.ts', startLine: 1, endLine: 2 }],
      });
      run.check(
        'startLine and endLine beside path read exactly those lines, and say so',
        unnumbered(contentOf([span])).trimEnd() ===
          linesOf('local/src/calls.ts').slice(0, 2).join('\n') &&
          text(span).includes('startLine as ranges[0].startLine'),
        span
      );
      nearMiss(
        run,
        await run.call('localFetch', {
          queries: [{ path: 'local/src/calls.ts', startLines: 1 }],
        }),
        'startLine',
        'a misspelled field'
      );
      fs.mkdirSync(path.join(run.cwd, 'fresh'), { recursive: true });
      fs.writeFileSync(
        path.join(run.cwd, 'fresh/calls.ts'),
        FILES['local/src/calls.ts']
      );
      await run.call('localFetch', {
        queries: [
          { path: 'fresh/calls.ts', ranges: [{ startLine: 5, endLine: 5 }] },
        ],
      });
      fs.writeFileSync(
        path.join(run.cwd, 'fresh/calls.ts'),
        FILES['local/src/calls.ts'].replace(
          'runTask("inside")',
          'runTask("edited")'
        )
      );
      const after = await run.call('localFetch', {
        queries: [
          { path: 'fresh/calls.ts', ranges: [{ startLine: 5, endLine: 5 }] },
        ],
      });
      run.check(
        'an edit shows on the next read',
        (data(after).content ?? '').includes('edited'),
        data(after)
      );
    },
  ],
  [
    'structureSearch',
    'tree, files, sorts and filters',
    async run => {
      const tree = await run.call('structureSearch', {
        queries: [{ operation: 'tree', path: 'local/tree', maxDepth: 2 }],
      });
      run.check(
        'tree at depth 2 holds the depth-2 entries only',
        ['parent', 'peer', 'b.txt', 'c.txt', 'child'].every(name =>
          text(data(tree)).includes(name)
        ) && !text(data(tree)).includes('a.txt'),
        data(tree)
      );
      const bySize = await run.call('structureSearch', {
        queries: [
          {
            operation: 'files',
            path: 'local/tree',
            view: 'details',
            entryType: 'file',
            sort: { by: 'bytes', order: 'desc' },
          },
        ],
      });
      const want = filesUnder('local/tree').sort(
        (a, b) => bytesOf(b) - bytesOf(a)
      );
      // Each details entry states its bytes and lines (the fixture's) and its modified time, its own or the row's
      // `modifiedAt` when every entry shares it.
      const sized = listingEntries(data(bySize)).map(entry => ({
        path: entry.path,
        ...entryFacts(entry.facts),
      }));
      run.check(
        'sort by bytes equals the file sizes',
        text(listed(bySize)) === text(want) &&
          sized.every(
            entry =>
              entry.number === bytesOf(entry.path) &&
              entry.lineCount === linesOf(entry.path).length &&
              entry.other === undefined &&
              /^\d{4}-\d\d-\d\dT/.test(
                entry.modifiedAt ?? data(bySize).modifiedAt ?? ''
              )
          ),
        { got: sized, want, modifiedAt: data(bySize).modifiedAt }
      );
      const paths = await run.call('structureSearch', {
        queries: [
          {
            operation: 'files',
            path: 'local/tree',
            view: 'paths',
            entryType: 'file',
          },
        ],
      });
      run.check(
        'view paths lists every file',
        text([...listed(paths)].sort()) === text(filesUnder('local/tree')),
        listed(paths)
      );
      // A listed path is the next call's path as it stands.
      const next = listed(paths)[0];
      const read = await run.call('localFetch', {
        queries: [{ path: next }],
      });
      run.check(
        "a listed path is the next call's path, unchanged",
        typeof next === 'string' &&
          !errorOf(read) &&
          unnumbered(data(read).content ?? '') === FILES[next]?.trimEnd(),
        { path: next, read: data(read) }
      );
      const dirs = await run.call('structureSearch', {
        queries: [
          { operation: 'files', path: 'local/tree', entryType: 'directory' },
        ],
      });
      run.check(
        'entryType directory lists the three folders',
        ['parent', 'child', 'peer'].every(name =>
          text(data(dirs)).includes(name)
        ) && !text(data(dirs)).includes('.txt'),
        data(dirs)
      );
      const empty = await run.call('structureSearch', {
        queries: [
          {
            operation: 'files',
            path: 'local/data',
            extensions: ['txt'],
            empty: true,
          },
        ],
      });
      run.check(
        'empty: true lists the empty file only',
        text(data(empty)).includes('empty.txt') &&
          !text(data(empty)).includes('hits.txt'),
        data(empty)
      );
      const dotted = await run.call('structureSearch', {
        queries: [
          {
            operation: 'files',
            path: 'local/data',
            extensions: '.txt',
            empty: true,
          },
        ],
      });
      run.check(
        'one extension written with its dot lists what the suffix lists',
        listed(dotted).length > 0 &&
          text(listed(dotted)) === text(listed(empty)),
        data(dotted)
      );
      const unscoped = await run.call('structureSearch', {
        queries: [
          {
            operation: 'tree',
            path: 'local/tree',
            testCode: 'exclude',
          },
        ],
      });
      nearMiss(run, unscoped, 'testCode', 'a filter the operation lacks');
      nearMiss(run, unscoped, 'files', 'a filter the operation lacks');
      const absent = await run.call('structureSearch', {
        queries: [
          { operation: 'files', path: 'local/tree', nameRegex: 'zz_absent' },
        ],
      });
      run.check(
        'no match offers a lead',
        (data(absent).files ?? []).length === 0 &&
          (data(absent).related ?? []).length > 0,
        data(absent)
      );
      nearMiss(
        run,
        await run.call('structureSearch', {
          queries: [
            { operation: 'files', path: 'local/tree', sort: { by: 'size' } },
          ],
        }),
        'bytes',
        'sort by size'
      );
    },
  ],
  [
    'structureSearch',
    'pages and freshness',
    async run => {
      const input = {
        queries: [
          { operation: 'files', path: 'local', entryType: 'file', limit: 2 },
        ],
        responseChars: 1200,
      };
      const pages = await run.pages('structureSearch', input);
      const seen = pages.flatMap(listed);
      run.check(
        'pages list every file once',
        text([...seen].sort()) === text(filesUnder('local')) &&
          seen.length === new Set(seen).size,
        { seen: seen.length, want: filesUnder('local').length }
      );
      run.walkCli('structureSearch', input);
      const dir = path.join(run.cwd, 'treecopy');
      fs.cpSync(path.join(run.cwd, 'local/tree'), dir, { recursive: true });
      await run.call('structureSearch', {
        queries: [
          {
            operation: 'files',
            path: 'treecopy',
            view: 'details',
            entryType: 'file',
            sort: { by: 'bytes', order: 'desc' },
          },
        ],
      });
      fs.writeFileSync(path.join(dir, 'peer/big.txt'), `${'x'.repeat(500)}\n`);
      const after = await run.call('structureSearch', {
        queries: [
          {
            operation: 'files',
            path: 'treecopy',
            view: 'details',
            entryType: 'file',
            sort: { by: 'bytes', order: 'desc' },
          },
        ],
      });
      run.check(
        'a new file shows on the next call',
        listed(after)[0]?.endsWith('big.txt'),
        listed(after)
      );
    },
  ],
  [
    'structureSearch',
    'match, rules and views',
    async run => {
      const lineSet = reply => hitRowsOf(reply).map(row => row.line);
      const free = await run.call('structureSearch', {
        queries: [
          {
            operation: 'match',
            path: 'local/src/calls.ts',
            rule: { pattern: 'runTask($A)' },
          },
        ],
      });
      run.check(
        'a pattern finds the free calls only',
        text(lineSet(free)) === text(EXPECT.freeRunTaskLines),
        lineSet(free)
      );
      const qualified = (data(free).diagnostics ?? []).find(
        note => note.code === 'structural.pattern.qualified'
      );
      run.check(
        'the receiver call is named, not hidden',
        (qualified &&
          qualified.message.includes(`line ${EXPECT.receiverRunTaskLine}`)) ||
          text(free).includes(`calls.ts:${EXPECT.receiverRunTaskLine}`),
        data(free).diagnostics
      );
      const inside = await run.call('structureSearch', {
        queries: [
          {
            operation: 'match',
            path: 'local/src/calls.ts',
            rule: {
              kind: 'call_expression',
              inside: {
                kind: 'function_declaration',
                has: { kind: 'identifier', regex: '^outer$' },
                stopBy: 'end',
              },
              has: { regex: 'runTask', stopBy: 'end' },
            },
          },
        ],
      });
      run.check(
        'an inside rule keeps the calls in outer',
        text(lineSet(inside)) === text(EXPECT.runTaskInsideOuter),
        lineSet(inside)
      );
      const files = await run.call('structureSearch', {
        queries: [
          {
            operation: 'match',
            path: 'local/src',
            rule: { pattern: 'runTask($A)' },
            view: 'paths',
          },
        ],
      });
      const counts = await run.call('structureSearch', {
        queries: [
          {
            operation: 'match',
            path: 'local/src',
            rule: { pattern: 'runTask($A)' },
            view: 'countMatches',
          },
        ],
      });
      const content = await run.call('structureSearch', {
        queries: [
          {
            operation: 'match',
            path: 'local/src',
            rule: { pattern: 'runTask($A)' },
            view: 'content',
          },
        ],
      });
      run.check(
        'view paths names the file',
        text(data(files)).includes('calls.ts') &&
          !text(data(files)).includes('"matches"'),
        data(files)
      );
      run.check(
        'view countMatches counts',
        data(counts).matchCount === EXPECT.freeRunTaskLines.length,
        data(counts)
      );
      run.check(
        'view content shows the matched text',
        text(data(content)).includes('runTask(\\"inside\\")'),
        data(content)
      );
      const tree = await run.call('structureSearch', {
        queries: [
          { operation: 'syntaxTree', path: 'local/src/calls.ts', line: 5 },
        ],
      });
      run.check(
        'syntaxTree shows the call node',
        text(data(tree)).includes('call_expression'),
        data(tree)
      );
      nearMiss(
        run,
        await run.call('structureSearch', {
          queries: [{ operation: 'match', path: 'local/src/calls.ts' }],
        }),
        'rule',
        'match without rule'
      );
    },
  ],
  [
    'structureSearch',
    'leads, symbols pages, freshness',
    async run => {
      const send = await run.call('structureSearch', {
        queries: [
          {
            operation: 'match',
            path: 'local/src/receiver.rs',
            rule: { pattern: 'send($$$A)' },
          },
        ],
      });
      const first = data(send).related?.[0];
      run.check(
        'the lead the hint names comes first',
        first && text(first.input).includes('"any"'),
        data(send).related
      );
      if (first) {
        const followed = await run.call(first.tool, first.input);
        run.check(
          'the lead finds the receiver call',
          hitRowsOf(followed).some(
            row =>
              row.line === EXPECT.receiverSendLine &&
              row.text.length > 0 &&
              linesOf(row.path)[row.line - 1].includes(row.text)
          ),
          data(followed)
        );
      }
      const input = {
        queries: [{ operation: 'symbols', path: 'local/src', limit: 3 }],
        responseChars: 900,
      };
      const pages = await run.pages('structureSearch', input);
      const names = pages.flatMap(page =>
        (data(page).files ?? []).flatMap(file =>
          (file.symbols ?? []).map(symbol => `${file.path}|${symbol}`)
        )
      );
      run.check(
        'symbol pages hold each declaration once',
        names.length === new Set(names).size &&
          EXPECT.srcDeclarations.every(name =>
            text(names).includes(` ${name}`)
          ),
        { names: names.length }
      );
      run.walkCli('structureSearch', input);
      fs.mkdirSync(path.join(run.cwd, 'fresh'), { recursive: true });
      fs.writeFileSync(
        path.join(run.cwd, 'fresh/ast.ts'),
        FILES['local/src/calls.ts']
      );
      const before = await run.call('structureSearch', {
        queries: [
          {
            operation: 'match',
            path: 'fresh/ast.ts',
            rule: { pattern: 'runTask($A)' },
          },
        ],
      });
      fs.appendFileSync(
        path.join(run.cwd, 'fresh/ast.ts'),
        'runTask("added");\n'
      );
      const after = await run.call('structureSearch', {
        queries: [
          {
            operation: 'match',
            path: 'fresh/ast.ts',
            rule: { pattern: 'runTask($A)' },
          },
        ],
      });
      run.check(
        'an added call shows on the next call',
        data(after).matchCount === data(before).matchCount + 1,
        { before: data(before).matchCount, after: data(after).matchCount }
      );
    },
  ],
  [
    'lspSearch',
    'TypeScript: every operation',
    async run => {
      const q = query => ({ queries: [query] });
      // service.js carries a real implicit-any error. Another answer on a
      // document it first opens waits a bounded 1 s for the server's report
      // and stands without it: on a cold TypeScript server that races the
      // load, so the first answer would state the error on one surface and
      // not the other. The diagnostic read waits for the report, so the
      // document is settled before any answer is compared.
      const diagnostic = await run.call(
        'lspSearch',
        q({ operation: 'diagnostic', path: 'sem/service.js' })
      );
      const definition = await run.call(
        'lspSearch',
        q({
          operation: 'definition',
          path: 'sem/service.js',
          line: 2,
          symbolName: 'compute',
          view: 'content',
        })
      );
      if (
        data(definition).lsp?.serverAvailable === false ||
        /no language server/i.test(text(definition))
      ) {
        run.unverified(
          'TypeScript operations',
          'typescript-language-server not found'
        );
        return;
      }
      run.check(
        'diagnostic reports the implicit any',
        text(data(diagnostic)).includes(String(EXPECT.serviceDiagnosticCode)),
        data(diagnostic)
      );
      run.check(
        'definition follows the barrel alias',
        lspAt(definition).includes(EXPECT.computeDefinition),
        lspAt(definition)
      );
      const refs = await run.call(
        'lspSearch',
        q({
          operation: 'references',
          path: 'sem/core.js',
          line: 1,
          symbolName: 'core',
        })
      );
      const files = [
        ...new Set(lspAt(refs).map(hit => hit.split(':')[0])),
      ].sort();
      run.check(
        'references reach every importer, no shadow',
        text(files) === text(EXPECT.coreReferenceFiles),
        files
      );
      const refFiles = await run.call(
        'lspSearch',
        q({
          operation: 'references',
          path: 'sem/core.js',
          line: 1,
          symbolName: 'core',
          view: 'files',
        })
      );
      // Each file entry states the lines its references sit on and, when more than one per line, their count:
      // the references read's own hit rows and sites.
      const perFile = listingEntries(data(refFiles)).map(entry => {
        const facts = entryFacts(entry.facts);
        return {
          name: entry.path && path.basename(entry.path),
          lines: facts.lines,
          count: facts.number ?? facts.lines?.length,
        };
      });
      const fromRefs = files.map(name => {
        const hits = hitRowsOf(refs).filter(
          row => path.basename(row.path) === name
        );
        return {
          name,
          lines: [...new Set(hits.map(row => row.line))],
          count: hits.reduce((sum, row) => sum + sitesOf(row).length, 0),
        };
      });
      run.check(
        'view files lists the same files, no code',
        text([...new Set(listedNames(data(refFiles)))].sort()) ===
          text(EXPECT.coreReferenceFiles) &&
          text(perFile) === text(fromRefs) &&
          !text(data(refFiles)).includes('"matches"'),
        { got: perFile, want: fromRefs }
      );
      const callers = await run.call(
        'lspSearch',
        q({
          operation: 'callers',
          path: 'sem/core.js',
          line: 1,
          symbolName: 'core',
        })
      );
      // Each caller row names its function, and each of its sites is a call in that file (service.js calls core
      // through its import alias).
      const callerRows = callRowsOf(callers);
      run.check(
        'callers are entry and service',
        text(callerRows.map(row => row.name).sort()) ===
          text(EXPECT.coreCallers) &&
          callerRows.every(row => sitesName(row.path, row, undefined)),
        callerRows
      );
      const callees = await run.call(
        'lspSearch',
        q({
          operation: 'callees',
          path: 'sem/entry.js',
          line: 3,
          symbolName: 'entry',
        })
      );
      // Each callee row names the function, the file declaring it, and its call sites in entry.js.
      const calleeRows = callRowsOf(callees);
      run.check(
        'callees are core and service',
        text(calleeRows.map(row => row.name).sort()) ===
          text(EXPECT.entryCallees) &&
          calleeRows.every(
            row =>
              row.tags.path === `sem/${row.name}.js` &&
              sitesName('sem/entry.js', row, row.name)
          ),
        calleeRows
      );
      const typeDef = await run.call(
        'lspSearch',
        q({
          operation: 'typeDefinition',
          path: 'sem/types.ts',
          line: 4,
          symbolName: 'shape',
        })
      );
      run.check(
        'typeDefinition is Shape',
        lspAt(typeDef).includes(EXPECT.shapeTypeDefinition),
        lspAt(typeDef)
      );
      const impl = await run.call(
        'lspSearch',
        q({
          operation: 'implementation',
          path: 'sem/types.ts',
          line: 1,
          symbolName: 'Shape',
        })
      );
      run.check(
        'implementation is Circle',
        lspAt(impl).includes(EXPECT.shapeImplementation),
        lspAt(impl)
      );
      const sup = await run.call(
        'lspSearch',
        q({
          operation: 'supertypes',
          path: 'sem/types.ts',
          line: 3,
          symbolName: 'NamedCircle',
        })
      );
      run.check(
        'supertypes of NamedCircle hold Circle',
        text(data(sup)).includes(EXPECT.namedCircleSupertype),
        data(sup)
      );
      const sub = await run.call(
        'lspSearch',
        q({
          operation: 'subtypes',
          path: 'sem/types.ts',
          line: 2,
          symbolName: 'Circle',
        })
      );
      run.check(
        'subtypes of Circle hold NamedCircle',
        text(data(sub)).includes(EXPECT.circleSubtype),
        data(sub)
      );
      const hover = await run.call(
        'lspSearch',
        q({
          operation: 'hover',
          path: 'sem/types.ts',
          line: 5,
          symbolName: 'area',
        })
      );
      run.check(
        'hover gives the signature',
        text(data(hover)).includes(EXPECT.areaHover),
        data(hover)
      );
      const doc = await run.call(
        'lspSearch',
        q({ operation: 'documentSymbols', path: 'sem/types.ts' })
      );
      run.check(
        'documentSymbols lists every declaration',
        EXPECT.typesDeclarations.every(name => text(data(doc)).includes(name)),
        data(doc)
      );
      const ws = await run.call(
        'lspSearch',
        q({ operation: 'workspaceSymbol', path: 'sem', symbolName: 'Circle' })
      );
      run.check(
        'workspaceSymbol finds Circle',
        text(data(ws)).includes('types.ts'),
        data(ws)
      );
      run.check(
        'an analysis error is disclosed on other answers',
        warningsOf(refs).some(line => line.includes('error diagnostic')),
        warningsOf(refs)
      );
    },
  ],
  [
    'lspSearch',
    'pages, shadowing, repairs, freshness',
    async run => {
      const input = {
        queries: [
          {
            operation: 'references',
            path: 'sem/core.js',
            line: 1,
            symbolName: 'core',
            limit: 1,
          },
        ],
        responseChars: 400,
      };
      const whole = await run.call('lspSearch', {
        queries: [
          {
            operation: 'references',
            path: 'sem/core.js',
            line: 1,
            symbolName: 'core',
          },
        ],
      });
      if (data(whole).lsp?.serverAvailable === false)
        return run.unverified(
          'TypeScript paging',
          'typescript-language-server not found'
        );
      const pages = await run.pages('lspSearch', input);
      // A reference is its file and site (`L:C`, or its line where the row states no column) and its role.
      const key = reply =>
        hitRowsOf(reply).flatMap(row =>
          sitesOf(row).map(site => `${row.path}:${site}:${row.tags.role}`)
        );
      run.check(
        'pages rebuild every reference once',
        key(whole).length > 0 &&
          key(whole).every(site => /:\d+(?::\d+)?:\w+$/.test(site)) &&
          text(pages.flatMap(key).sort()) === text(key(whole).sort()),
        { pages: pages.length, whole: key(whole), walked: pages.flatMap(key) }
      );
      run.walkCli('lspSearch', input);
      const cursor = pages[0]?.next?.input;
      if (cursor) {
        const resumed = run.cli('lspSearch', cursor).reply;
        run.check(
          'an MCP cursor resumes on the CLI',
          key(pages[1]).length > 0 &&
            text(key(resumed)) === text(key(pages[1])),
          { cli: key(resumed), mcp: key(pages[1]) }
        );
      }
      const shadow = await run.call('lspSearch', {
        queries: [
          {
            operation: 'definition',
            path: 'sem/shadow.js',
            line: 1,
            symbolName: 'core',
            occurrence: 1,
          },
        ],
      });
      run.check(
        'a parameter shadows the import',
        lspAt(shadow).every(hit => hit === 'shadow.js:1') &&
          lspAt(shadow).length > 0,
        lspAt(shadow)
      );
      nearMiss(
        run,
        await run.call('lspSearch', {
          queries: [
            {
              operation: 'references',
              path: 'sem/core.js',
              line: 0,
              symbolName: 'core',
            },
          ],
        }),
        'localSearch or structureSearch',
        'line 0'
      );
      nearMiss(
        run,
        await run.call('lspSearch', {
          queries: [
            {
              operation: 'references',
              path: 'sem/core.js',
              line: 1,
              symbolName: 'core',
              query: 'core',
            },
          ],
        }),
        'symbolName',
        'a foreign field'
      );
      const dropped = await run.call('lspSearch', {
        queries: [
          {
            operation: 'callers',
            path: 'sem/core.js',
            line: 1,
            symbolName: 'core',
            contextLines: 2,
          },
        ],
      });
      run.check(
        'a field with no effect is dropped and named',
        warningsOf(dropped).some(line => line.includes('contextLines dropped')),
        warningsOf(dropped)
      );
      const dir = path.join(run.cwd, 'sem2');
      fs.cpSync(path.join(run.cwd, 'sem'), dir, { recursive: true });
      const before = await run.call('lspSearch', {
        queries: [
          {
            operation: 'callers',
            path: 'sem2/core.js',
            line: 1,
            symbolName: 'core',
          },
        ],
      });
      fs.writeFileSync(
        path.join(dir, 'entry.js'),
        FILES['sem/entry.js']
          .replace(
            'import { core } from "./core.js";',
            'import { unrelated } from "./core.js";'
          )
          .replace('+ core(value)', '+ unrelated()')
      );
      const after = await run.call('lspSearch', {
        queries: [
          {
            operation: 'callers',
            path: 'sem2/core.js',
            line: 1,
            symbolName: 'core',
          },
        ],
      });
      const callerNames = reply =>
        callRowsOf(reply)
          .map(row => row.name)
          .sort();
      run.check(
        'an edit removes a caller on the next call',
        text(callerNames(before)) === text(['entry', 'service']) &&
          text(callerNames(after)) === text(['service']),
        { before: callerNames(before), after: callerNames(after) }
      );
    },
  ],
  [
    'lspSearch',
    'Rust',
    async run => {
      if (
        spawnSync('rust-analyzer', ['--version'], { env: run.env }).status !== 0
      )
        return run.unverified('Rust operations', 'rust-analyzer not found');
      const helper = {
        path: 'rs/src/main.rs',
        symbolName: 'helper',
        line: EXPECT.rustHelper.definition,
      };
      const hoverInput = { queries: [{ ...helper, operation: 'hover' }] };
      await coldRustHover(run, hoverInput);
      // Keep the persistent-session comparison separate from the cold probe.
      // Open the document before either surface can save a definition.
      const report = await run.call('lspSearch', {
        queries: [{ operation: 'diagnostic', path: helper.path }],
      });
      run.check(
        'clean Rust diagnostics',
        report.results?.[0]?.status === 'empty' &&
          data(report)?.category === 'noDiagnostics' &&
          !warningsOf(report).length,
        report
      );
      const hover = await run.call('lspSearch', hoverInput);
      run.check(
        'hover',
        data(hover)?.hover?.contents?.value?.includes(EXPECT.rustHelper.hover),
        data(hover)
      );
      const def = await run.call('lspSearch', {
        queries: [{ ...helper, operation: 'definition', line: 6 }],
      });
      const refs = await run.call('lspSearch', {
        queries: [{ ...helper, operation: 'references' }],
      });
      run.check(
        'definition',
        text(at(def)) === text([`${helper.path}:${helper.line}`]),
        at(def)
      );
      run.check(
        'references',
        text(at(refs).sort()) ===
          text(
            EXPECT.rustHelper.references
              .map(line => `${helper.path}:${line}`)
              .sort()
          ),
        at(refs)
      );
    },
  ],
];

/** Every row of every reply in `cases`, for the coverage report. */
export const allRows = cases =>
  cases.flatMap(entry => entry.calls.flatMap(call => rows(call.reply)));
