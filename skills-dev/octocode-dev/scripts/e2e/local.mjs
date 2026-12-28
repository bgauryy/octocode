// Local tier: localSearch, localFetch, structureSearch and lspSearch on the fixtures, offline.
import { checkFetchBatch } from './fetch-batch.mjs';
import { checkMatchPages } from './match-pages.mjs';
import fs from 'node:fs';
import path from 'node:path';
import { spawnSync } from 'node:child_process';
import {
  data,
  environment,
  errorOf,
  mcpSession,
  rows,
  suggestedQueries,
  warningsOf,
} from './harness.mjs';
import {
  EXPECT,
  FILES,
  GUTTER,
  bytesOf,
  declarationRow,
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
  sourceRow,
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

function checkRustHover(run, reply, stage) {
  const result = data(reply);
  run.check(
    `${stage} hover gives the Rust signature`,
    result?.hover?.contents?.value?.includes(EXPECT.rustHelper.hover),
    reply
  );
  // Even if both surfaces agree, missing diagnostics must fail the check.
  run.check(
    `${stage} hover has no diagnostic gaps or warnings`,
    result?.hover && !result.lsp && !warningsOf(reply).length,
    reply
  );
}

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
  const cold = run.inSession(mcp, { env });
  try {
    const reply = await cold.call('lspSearch', input, {
      label: 'cold Rust hover',
    });
    checkRustHover(run, reply, 'cold');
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
        data(countLines).matchedLineCount === wanted.length,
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
      const candidates = filesUnder('local/data').filter(file =>
        file.endsWith('.txt')
      );
      for (const [reply, hit] of [
        [files, true],
        [without, false],
      ]) {
        const expected = candidates.filter(
          file => FILES[file].includes('beacon') === hit
        );
        run.check(
          hit
            ? 'files lists exactly the matching paths'
            : 'filesWithout lists the complement',
          text(listed(reply).sort()) === text(expected),
          { expected, got: listed(reply) }
        );
      }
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
    'literal search handoff, regex decoy and scoped recovery',
    async run => {
      const pathName = 'local/data/literal.ts';
      const literal = 'a.b[0]+';
      const source = [
        `// ${literal}`,
        'const decoy = "axb00";',
        `const upper = "${literal.toUpperCase()}";`,
        `const exact = "${literal}";`,
        'const lower = "ωmega";',
        'const gap = "ωMEGA";',
        'const other = "Ωmega";',
        `const last = "${literal.toUpperCase()}";`,
      ];
      const location = path.join(run.cwd, pathName);
      fs.writeFileSync(location, source.join('\r\n') + '\r\n');
      try {
        const found = await run.pages('localSearch', {
          queries: [
            { rgCommand: `rg -s -F "${literal}" ${pathName}`, minify: true },
          ],
        });
        const hits = found.flatMap(hitRowsOf);
        const exact = source.flatMap((line, i) =>
          line.includes(literal) ? [i + 1] : []
        );
        run.check(
          'fixed-string search excludes the regex decoy and case variants',
          text(hits.map(row => row.line)) === text(exact) &&
            hits.every(row => row.path === pathName),
          hits
        );
        if (!hits.length) return;
        const query = {
          path: hits[0].path,
          matchString: [literal],
          regexEngine: 'literal',
          caseMode: 'sensitive',
        };
        const result = await run.call('localFetch', {
          queries: [
            { ...query, ranges: [{ startLine: 2, endLine: 2 }] },
            { ...query, ranges: [{ startLine: 2, endLine: 1 }] },
            { ...query, regexEngine: 'rust' },
            {
              ...query,
              matchString: [literal.toUpperCase(), 'ωmega'],
              caseMode: 'smart',
              ranges: [
                { startLine: 7 },
                { startLine: 2, endLine: 4 },
                { startLine: 3, endLine: 5 },
              ],
              contextLines: { before: 1, after: 0 },
              view: 'content',
            },
          ],
        });
        const byIndex = index =>
          result.results?.find(row => row.index === index)?.data;
        const expected = marks =>
          marks.map(([line, mark]) => `${line}${mark}${source[line - 1]}`);
        const body = row =>
          readContent(row?.content ?? '').body.filter(line => line !== '--');
        const lead = byIndex(0)?.related?.find(
          call => call.tool === 'localFetch'
        );
        run.check(
          'a range miss offers recovery and a reversed range fails only its own row',
          byIndex(0)?.content === '' &&
            lead &&
            byIndex(1)?.errorCode === 'invalidInput',
          result
        );
        run.check(
          'the Rust regex selects only the decoy',
          text(body(byIndex(2))) === text(expected([[2, ':']])),
          byIndex(2)
        );
        run.check(
          'per-pattern smart case, context and overlapping scopes preserve ordered citations',
          text(body(byIndex(3))) ===
            text(
              expected([
                [2, '-'],
                [3, ':'],
                [4, '-'],
                [5, ':'],
                [7, ':'],
                [8, ':'],
              ])
            ),
          byIndex(3)
        );
        if (!lead) return;
        const recovered = await run.pages(lead.tool, lead.input, {
          label: 'expand scope',
        });
        run.check(
          'the emitted read restores the exact search hits without broadening case or syntax',
          text(recovered.flatMap(page => body(data(page)))) ===
            text(expected(exact.map(n => [n, ':']))),
          recovered
        );
      } finally {
        fs.unlinkSync(location);
      }
    },
  ],
  [
    'localFetch',
    'disjoint search hits survive compact and exact reads at the default budget',
    async run => {
      const file = 'local/data/sparse.ts';
      const needle = 'item';
      const lines = Array.from(
        { length: 360 },
        (_, i) =>
          `    export const ${i % 3 ? needle : 'skip'}${i}   =    "🦀 // https://example.org/${i}";    // original row ${i}`
      );
      const expected = lines.flatMap((text, i) =>
        text.includes(needle) ? [i + 1] : []
      );
      const complete = rows =>
        rows.length === expected.length &&
        rows.every((r, i) => r?.line === expected[i]);
      fs.writeFileSync(path.join(run.cwd, file), lines.join('\r\n') + '\r\n');
      try {
        let hit;
        for (const minify of [false, true]) {
          const pages = await run.pages(
            'localSearch',
            { queries: [{ rgCommand: `rg -F ${needle} ${file}`, minify }] },
            { label: `search minify=${minify}` }
          );
          const hits = pages.flatMap(hitRowsOf);
          run.check(
            `search minify=${minify} preserves all hit locations and literals`,
            pages.length > 1 &&
              complete(hits) &&
              hits.every(
                r =>
                  r.path === file &&
                  r.text.trimStart() === lines[r.line - 1].trimStart()
              ),
            { pages: pages.length, hits: hits.length }
          );
          hit = hits[0];
        }
        if (!hit) return;
        const query = {
          path: hit.path,
          matchString: [needle],
          regexEngine: 'literal',
          caseMode: 'sensitive',
        };
        let exactChars;
        for (const view of ['content', 'auto', 'compact']) {
          const start = run.current.calls.length;
          const pages = await run.pages(
            'localFetch',
            { queries: [{ ...query, view }] },
            { label: `sparse ${view}` }
          );
          const chars = run.current.calls
            .slice(start)
            .reduce((sum, call) => sum + call.chars, 0);
          const rows = pages.flatMap(page =>
            readContent(data(page).content ?? '')
              .body.filter(line => line !== '--')
              .map(sourceRow)
          );
          const exact = view === 'content';
          if (exact) exactChars = chars;
          run.check(
            `${view} returns each search hit once with its original literal`,
            pages.length > 1 &&
              complete(rows) &&
              rows.every(
                r =>
                  r.mark === ':' &&
                  (exact
                    ? r.text === lines[r.line - 1]
                    : r.text.includes(`item${r.line - 1}`) &&
                      r.text.includes(
                        `"🦀 // https://example.org/${r.line - 1}"`
                      ))
              ) &&
              (exact || (data(pages[0]).minified && chars < exactChars)),
            { pages: pages.length, hits: rows.length, chars, exactChars }
          );
        }
        const precise = await run.pages(
          'localFetch',
          {
            queries: [
              {
                ...query,
                matchString: [`original row ${lines.length - 1}`],
                view: 'auto',
              },
            ],
          },
          { label: 'comment match' }
        );
        run.check(
          'a precise comment hit stays exact in one reply',
          precise.length === 1 &&
            !data(precise[0]).minified &&
            unnumbered(contentOf(precise)) === lines.at(-1),
          precise
        );
      } finally {
        fs.unlinkSync(path.join(run.cwd, file));
      }
    },
  ],
  [
    'localFetch',
    'views, ranges and the exact default',
    async run => {
      const lines = linesOf('local/src/calls.ts');
      const { range, match } = await checkFetchBatch(run, 'localFetch', {
        range: {
          path: 'local/src/calls.ts',
          ranges: [{ startLine: 4, endLine: 8 }],
        },
        match: { path: HITS, matchString: ['beaconless'] },
      });
      run.check(
        'a read without view is exact',
        unnumbered(data(range).content ?? '') ===
          lines.slice(3, 8).join('\n') && data(range).minified === undefined,
        data(range)
      );
      const windows = lineNumbers(HITS, /beaconless/).map(
        n => `${n}:${linesOf(HITS)[n - 1]}`
      );
      run.check(
        'sparse matches retain every gap',
        data(match).content === `${windows.join('\n--\n')}\n`,
        match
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
          !data(compact).content?.includes('how often') &&
          (data(compact).content ?? '')
            .split('\n')
            .some(line => GUTTER.test(line)),
        data(compact)
      );
      const adaptive = await run.call('localFetch', {
        queries: [{ path: 'local/src/config.ts', view: 'auto' }],
      });
      run.check(
        'auto drops the layout of a larger code selection and keeps its comments',
        data(adaptive).minified === true &&
          data(adaptive).content?.includes('how often') &&
          !/^\d+:[ \t]/m.test(data(adaptive).content),
        data(adaptive)
      );
      const short = await run.call('localFetch', {
        queries: [
          {
            path: 'local/src/config.ts',
            view: 'auto',
            ranges: [{ startLine: 2, endLine: 4 }],
          },
        ],
      });
      run.check(
        'auto keeps a short selection exact',
        !data(short).minified && data(short).content?.includes('how often'),
        data(short)
      );
      const env = { ...run.env, OCTOCODE_MINIFY_DEFAULT: 'true' };
      const mcp = await mcpSession(run.bin, { env, cwd: run.cwd });
      try {
        const configured = run.inSession(mcp, { env });
        const file = 'local/src/config.ts';
        const reply = await configured.call(
          'localFetch',
          {
            queries: [
              { path: file },
              { path: file, view: 'content' },
              { path: file, matchString: ['how often'] },
            ],
          },
          { label: 'configured minification' }
        );
        const [implicit, explicit, comment] = reply.results.map(
          row => row.data
        );
        run.check(
          'configured minification respects exact overrides and comment matches',
          implicit.minified &&
            implicit.content === data(compact).content &&
            !explicit.minified &&
            unnumbered(explicit.content) === FILES[file].trimEnd() &&
            !comment.minified &&
            comment.content.includes('how often'),
          reply
        );
      } finally {
        run.check('configured session closes', await mcp.close());
      }
      const symbols = await run.call('localFetch', {
        queries: [{ path: 'local/src/calls.ts', view: 'symbols' }],
      });
      run.check(
        'view symbols lists the declarations',
        ['runTask', 'outer', 'prose'].every(name =>
          new RegExp(`\\b(?:function|const) ${name}\\b`).test(
            data(symbols).content
          )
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
    'mixed batch across pages and CLI --all-pages',
    async run => {
      const tool = 'localFetch';
      const input = {
        queries: [
          { path: HITS, view: 'content' },
          { path: 'local/data/missing.txt' },
          { path: 'local/src/calls.ts', view: 'symbols' },
          { path: HITS, matchString: ['absent_marker'] },
        ],
        responseChars: 790,
      };
      const pages = await run.pages(tool, input);
      const manual = pages.flatMap(page => page.results);
      const joined = run.cli(tool, input, { allPages: true });
      run.check(
        'a failed row retains its exit status while independent rows finish',
        pages.length > 1 &&
          joined.status === 2 &&
          !joined.reply.next &&
          joined.reply.pages > 1,
        {
          status: joined.status,
          read: joined.reply.pages,
          expected: pages.length,
        }
      );
      for (const [label, results] of [
        ['client pages', manual],
        ['CLI --all-pages', joined.reply.results ?? []],
      ]) {
        const byIndex = i => results.filter(row => row.index === i);
        const body = i =>
          byIndex(i)
            .map(row => row.data.content ?? '')
            .join('');
        const rejected = byIndex(1),
          empty = byIndex(3);
        run.check(
          label +
            ' preserves the whole file, late symbols, error and empty row',
          unnumbered(body(0)) === FILES[HITS].trimEnd() &&
            ['const prose', 'function runTask', 'function outer'].every(
              name => body(2).split(name).length === 2
            ) &&
            rejected.length === 1 &&
            rejected[0].data.errorCode === 'notFound' &&
            empty.length === 1 &&
            empty[0].status === 'empty',
          results.map(r => [r.index, r.status, r.data.content?.length])
        );
      }
      const noHits = run.cli(
        tool,
        { queries: [input.queries[3]] },
        { allPages: true }
      );
      run.check(
        'joining a wholly empty response keeps the empty exit',
        noHits.status === 1 && noHits.reply.results?.[0]?.status === 'empty',
        noHits
      );
    },
  ],
  [
    'localFetch',
    'pages, long line, errors, freshness',
    async run => {
      await checkMatchPages(
        run,
        'localFetch',
        {
          path: 'local/src/long.ts',
          matchString: ['item0', 'item2', 'item4', 'item200'],
        },
        FILES['local/src/long.ts']
      );
      const input = { queries: [{ path: HITS }], responseChars: 600 };
      const pages = await run.pages('localFetch', input);
      run.check(
        'pages rebuild the file once',
        unnumbered(contentOf(pages)) === FILES[HITS].trimEnd(),
        { pages: pages.length }
      );
      const file = 'local/data/longline.txt';
      const window = await run.pages(
        'localFetch',
        {
          queries: [{ path: file, matchString: ['beacon'], view: 'auto' }],
        },
        { label: 'precise match on a huge line' }
      );
      const { pagination, content, related } = data(window[0]);
      const full = related?.find(call => call.tool === 'localFetch');
      run.check(
        'a byte window matches the original UTF-8 and offers the full line',
        window.length === 1 &&
          full &&
          pagination?.unit === 'bytes' &&
          pagination.length < pagination.total &&
          content.includes('beacon') &&
          Buffer.from(FILES[file])
            .subarray(pagination.offset, pagination.offset + pagination.length)
            .toString() === content,
        window
      );
      if (!full) return;
      const long = await run.pages(full.tool, full.input, {
        label: 'read the offered line',
      });
      run.check(
        'a 9,000-character line rebuilds exactly from its pages',
        long.length > 1 &&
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
        data(missing).errorCode === 'notFound' &&
          errorOf(missing)?.includes('local/data/missing.txt'),
        missing
      );
      const badContext = await run.call('localFetch', {
        queries: [
          {
            path: 'local/src/calls.ts',
            view: 'auto',
            matchString: ['core'],
            contextLines: 'abc',
          },
        ],
      });
      run.check(
        'correcting a malformed window preserves the requested context',
        errorOf(badContext)?.includes('contextLines') &&
          suggestedQueries(badContext).every(
            row => row.contextLines && row.view === 'auto'
          ),
        badContext
      );
      const span = await run.call('localFetch', {
        queries: [{ path: 'local/src/calls.ts', startLine: 1, endLine: 2 }],
      });
      run.check(
        'startLine and endLine beside path read exactly those lines, and say so',
        unnumbered(contentOf([span])).trimEnd() ===
          linesOf('local/src/calls.ts').slice(0, 2).join('\n') &&
          warningsOf(span).some(
            w => w.includes('startLine') && w.includes('ranges')
          ),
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
      const folder = 'local/tree';
      const maxDepth = 2;
      const tree = await run.call('structureSearch', {
        queries: [{ operation: 'tree', path: folder, maxDepth }],
      });
      const fixturePaths = filesUnder(folder);
      const folders = new Set();
      for (const file of fixturePaths) {
        for (
          let dir = path.posix.dirname(file);
          dir !== folder;
          dir = path.posix.dirname(dir)
        )
          folders.add(dir + '/');
      }
      const directories = [...folders].sort();
      const expected = [...fixturePaths, ...directories]
        .filter(
          file =>
            path.posix.relative(folder, file).split('/').length <= maxDepth
        )
        .sort();
      run.check(
        'tree at depth 2 has every entry through that depth only',
        text(listed(tree).sort()) === text(expected),
        { expected, got: listed(tree) }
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
      const selected = await run.pages('structureSearch', {
        queries: [
          {
            operation: 'files',
            path: 'local/tree',
            entryType: 'file',
            pathRegex: '^parent/(child/)?[ab][.]txt$',
            limit: 1,
          },
        ],
      });
      const picked = selected.flatMap(listed);
      const expectedFiles = listed(paths).filter(file =>
        file.startsWith('local/tree/parent/')
      );
      run.check(
        'pathRegex keeps the matching descendants across pages relative to the search root',
        picked.length > 1 &&
          selected.length > 1 &&
          text(picked.toSorted()) === text(expectedFiles.toSorted()),
        { picked, expectedFiles }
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
        'entryType directory lists exactly the fixture folders',
        text(listed(dirs).sort()) === text(directories),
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
        text(listed(empty)) ===
          text(
            filesUnder('local/data').filter(
              file => file.endsWith('.txt') && !FILES[file]
            )
          ),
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
      const missing = 'local/never-existing';
      const refusal = data(
        await run.call('structureSearch', {
          queries: [{ operation: 'files', path: missing }],
        })
      );
      const parent = refusal.related?.find(
        lead =>
          lead.tool === 'structureSearch' &&
          lead.input?.queries?.[0]?.path === 'local'
      );
      run.check(
        'an unknown path identifies the failed input and offers its parent',
        refusal.errorCode === 'notFound' &&
          refusal.errorClass === 'correctInput' &&
          refusal.error?.includes(missing) &&
          !!parent,
        refusal
      );
      if (parent) {
        const recovered = await run.call(parent.tool, parent.input);
        run.check(
          'the suggested parent can be browsed',
          !errorOf(recovered) && listingEntries(data(recovered)).length > 0,
          data(recovered)
        );
      }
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
      const folder = 'wide';
      const names = Array.from(
        { length: 240 },
        (_, i) => `${folder}/module-${i}-with-a-detailed-name.ts`
      );
      fs.mkdirSync(path.join(run.cwd, folder));
      for (const name of names) fs.writeFileSync(path.join(run.cwd, name), '');
      const wide = await run.pages(
        'structureSearch',
        { queries: [{ operation: 'files', path: folder, entryType: 'file' }] },
        { label: 'wide directory' }
      );
      const paths = wide.flatMap(listed);
      run.check(
        'default directory pages reach every path exactly once',
        wide.length > 1 && text(paths.sort()) === text(names.sort()),
        { pages: wide.length, seen: paths.length }
      );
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
      const snippet = await run.call('structureSearch', {
        queries: ['only', 'exclude'].map(testCode => ({
          operation: 'match',
          parser: 'rust',
          content: '#[cfg(test)]\nfn tests(){}\nfn prod(){}',
          rule: { kind: 'function_item' },
          testCode,
        })),
      });
      run.check(
        'inline Rust separates test and production functions',
        ['tests', 'prod'].every((name, index) => {
          const row = rows(snippet)[index];
          return (
            row?.matchCount === 1 && text(row.files).includes(`fn ${name}()`)
          );
        }),
        snippet
      );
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
      // A textual search also finds the import. Use the structural call site
      // as the LSP anchor, then read the declaration at the returned location.
      const alias = 'compute';
      const search = await run.pages('localSearch', {
        queries: [{ rgCommand: `rg -F ${alias} sem` }],
      });
      const hits = search.flatMap(hitRowsOf);
      if (
        !run.check(
          'the alias occurs at an import and a call',
          hitTextsExact(hits) &&
            hits.some(row => row.text.startsWith('import ')) &&
            hits.some(row => row.text.includes(`${alias}(`)) &&
            hits.every(row => row.path === 'sem/service.js'),
          hits
        )
      )
        return;
      const calls = await run.pages('structureSearch', {
        queries: [
          {
            operation: 'match',
            path: hits[0].path,
            rule: { pattern: `${alias}($A)` },
          },
        ],
      });
      const sites = calls.flatMap(hitRowsOf);
      const site = sites[0];
      if (
        !run.check(
          'the structural result identifies just the call among the text hits',
          sites.length === 1 &&
            hits.some(
              row =>
                row.path === site.path &&
                row.line === site.line &&
                row.text.includes(site.text)
            ) &&
            site.text.includes(`${alias}(`),
          sites
        )
      )
        return;
      const definition = await run.call(
        'lspSearch',
        q({
          operation: 'definition',
          path: site.path,
          line: site.line,
          symbolName: alias,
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
        data(diagnostic).matches?.some(
          m => m.code === EXPECT.serviceDiagnosticCode && m.severity === 'error'
        ),
        data(diagnostic)
      );
      run.check(
        'definition follows the barrel alias',
        lspAt(definition).includes(EXPECT.computeDefinition),
        lspAt(definition)
      );
      const target = hitRowsOf(definition).find(
        row =>
          `${path.basename(row.path)}:${row.line}` === EXPECT.computeDefinition
      );
      if (target) {
        const read = await run.pages('localFetch', {
          queries: [
            {
              path: target.path,
              ranges: [{ startLine: target.line, endLine: target.line }],
              view: 'content',
            },
          ],
        });
        run.check(
          'the resolved definition leads to the original source line',
          unnumbered(contentOf(read)) === linesOf(target.path)[target.line - 1],
          read
        );
      }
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
        data(sup).matches?.some(
          m =>
            m.symbolName === EXPECT.namedCircleSupertype &&
            m.path === 'sem/types.ts'
        ),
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
        data(sub).matches?.some(
          m =>
            m.symbolName === EXPECT.circleSubtype && m.path === 'sem/types.ts'
        ),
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
        data(hover).hover?.contents?.value?.includes(EXPECT.areaHover),
        data(hover)
      );
      const doc = await run.call(
        'lspSearch',
        q({ operation: 'documentSymbols', path: 'sem/types.ts' })
      );
      run.check(
        'documentSymbols lists every declaration',
        EXPECT.typesDeclarations.every(name =>
          data(doc).symbols?.some(row => declarationRow(row)?.name === name)
        ),
        data(doc)
      );
      const ws = await run.call(
        'lspSearch',
        q({ operation: 'workspaceSymbol', path: 'sem', symbolName: 'Circle' })
      );
      run.check(
        'workspaceSymbol finds Circle',
        data(ws).files?.some(
          file =>
            file.path === 'sem/types.ts' &&
            file.matches?.some(m => m.symbolName === 'Circle')
        ),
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
      const file = 'sem/many.ts';
      const declaration = 'export function manySites() {}';
      const lines = [
        declaration,
        ...Array.from(
          { length: 240 },
          (_, i) => `manySites(); // unique use ${i}`
        ),
      ];
      fs.writeFileSync(path.join(run.cwd, file), lines.join('\n') + '\n');
      try {
        const many = await run.pages(
          'lspSearch',
          {
            queries: [
              {
                operation: 'references',
                path: file,
                line: 1,
                symbolName: 'manySites',
              },
            ],
          },
          { label: 'many references' }
        );
        const uses = many
          .flatMap(hitRowsOf)
          .filter(row => row.tags.role !== 'declaration');
        run.check(
          'default reference pages return every call site exactly once',
          many.length > 1 &&
            uses.length === lines.length - 1 &&
            uses.every((row, i) => row.path === file && row.line === i + 2),
          {
            pages: many.length,
            uses: uses.length,
            first: uses[0],
            last: uses.at(-1),
          }
        );
      } finally {
        fs.unlinkSync(path.join(run.cwd, file));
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
      // Strict checkJs flags the untyped parameters in shadow and its
      // sibling's nested function even when syntax diagnostics arrive first.
      const context = data(shadow)?.lsp?.analysisContext;
      run.check(
        'the shadowed definition retains document and anchor errors',
        context?.diagnostics === 'errors' &&
          context.errorCount >= 2 &&
          context.anchorErrorCount > 0 &&
          data(shadow).partialReasons?.includes('documentAnalysisErrors'),
        shadow
      );
      const rename = await run.call('lspSearch', {
        queries: [
          { operation: 'rename', path: 'sem/core.js', symbolName: 'core' },
        ],
      });
      run.check(
        'an unsupported rename never suggests a different operation',
        errorOf(rename)?.includes('rename') && !suggestedQueries(rename).length,
        rename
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
      checkRustHover(run, hover, 'warm');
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
