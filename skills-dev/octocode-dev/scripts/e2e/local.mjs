// Local tier: localSearch, localFetch, structureSearch, astSearch and lspSearch on the fixtures, offline.
import fs from 'node:fs';
import path from 'node:path';
import { spawnSync } from 'node:child_process';
import { data, errorOf, rows, warningsOf } from './harness.mjs';
import {
  EXPECT,
  FILES,
  bytesOf,
  filesUnder,
  lineNumbers,
  linesOf,
  occurrences,
  unnumbered,
} from './fixtures.mjs';

const HITS = 'local/data/hits.txt';
const at = reply =>
  (data(reply).files ?? []).flatMap(file =>
    (file.matches ?? []).map(match => `${file.path}:${match.line}`)
  );
const text = value => JSON.stringify(value);
const contentOf = pages => pages.map(page => data(page).content ?? '').join('');
/** Paths of a structureSearch listing, whether rows are strings or `{dir, files}` groups. */
const listed = reply =>
  (data(reply).files ?? []).flatMap(entry =>
    typeof entry === 'string'
      ? [entry.split(' ')[0]]
      : (entry.files ?? []).map(
          name => `${entry.dir}/${String(name).split(' ')[0]}`
        )
  );
const nearMiss = (run, reply, field, label) =>
  run.check(
    `${label}: near miss names ${field}`,
    errorOf(reply) && text(reply).includes(field),
    reply
  );
/** File names of a `view: "files"` reply, flat or grouped by folder (`{dir, files: [{name}]}`). */
const listedNames = row =>
  (row.files ?? []).flatMap(entry =>
    entry.files
      ? entry.files.map(file => file.name ?? file)
      : [path.basename(entry.path ?? String(entry))]
  );
const lspAt = reply =>
  (data(reply).files ?? []).flatMap(file =>
    (file.matches ?? []).map(
      match => `${path.basename(file.path)}:${match.line}`
    )
  );

export const localCases = [
  [
    'localSearch',
    'text, counts and views',
    async run => {
      const wanted = lineNumbers(HITS, /\bbeacon\b/).map(
        line => `${HITS}:${line}`
      );
      const lines = await run.call('localSearch', {
        queries: [
          { path: HITS, matchString: ['beacon'], wholeWord: true, limit: 200 },
        ],
      });
      run.check(
        'matching lines equal the text',
        text(at(lines)) === text(wanted),
        { got: at(lines).length, want: wanted.length }
      );
      const count = await run.call('localSearch', {
        queries: [
          {
            path: HITS,
            matchString: ['beacon'],
            wholeWord: true,
            view: 'countMatches',
          },
        ],
      });
      run.check(
        'countMatches counts occurrences',
        data(count).matchCount === occurrences(HITS, /\bbeacon\b/g),
        data(count)
      );
      const countLines = await run.call('localSearch', {
        queries: [
          {
            path: HITS,
            matchString: ['beacon'],
            wholeWord: true,
            view: 'countLines',
          },
        ],
      });
      run.check(
        'countLines counts lines',
        text(data(countLines)).includes(`"matchedLineCount":${wanted.length}`),
        data(countLines)
      );
      const files = await run.call('localSearch', {
        queries: [
          {
            path: 'local/data',
            matchString: ['beacon'],
            include: ['*.txt'],
            view: 'files',
          },
        ],
      });
      const without = await run.call('localSearch', {
        queries: [
          {
            path: 'local/data',
            matchString: ['beacon'],
            include: ['*.txt'],
            view: 'filesWithout',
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
      const only = await run.call('localSearch', {
        queries: [
          {
            path: HITS,
            matchString: ['beacon(?:less)?'],
            regexEngine: 'rust',
            view: 'matchOnly',
            unique: 'count',
          },
        ],
      });
      const uniq = text(data(only));
      run.check(
        'matchOnly unique counts each spelling',
        uniq.includes('"value":"beacon","count":60') &&
          uniq.includes('"value":"beaconless","count":30'),
        data(only)
      );
      const content = await run.call('localSearch', {
        queries: [
          {
            path: HITS,
            matchString: ['beaconless'],
            contextLines: { before: 1, after: 0 },
            limit: 2,
            view: 'content',
          },
        ],
      });
      run.check(
        'content view with context',
        (data(content).files?.[0]?.matches ?? []).length > 0,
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
        queries: [
          { path: HITS, matchString: ['beacon'], wholeWord: true, limit: 7 },
        ],
        responseChars: 1200,
      };
      const pages = await run.pages('localSearch', input);
      run.check(
        'pages hold every hit once, in order',
        text(pages.flatMap(at)) === text(wanted),
        { pages: pages.length, got: pages.flatMap(at).length }
      );
      run.walkCli('localSearch', input);
      const empty = await run.call('localSearch', {
        queries: [{ path: HITS, matchString: ['not_present_741'] }],
      });
      run.check(
        'empty answer names what it scanned',
        data(empty).filesScanned === 1 &&
          (data(empty).files ?? []).length === 0,
        data(empty)
      );
      nearMiss(
        run,
        await run.call('localSearch', {
          queries: [{ path: HITS, matchStrings: ['beacon'] }],
        }),
        "'matchString'",
        'matchStrings'
      );
      const long = await run.call('localSearch', {
        queries: [{ path: 'local/data/longline.txt', matchString: ['beacon'] }],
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
        queries: [
          {
            path: 'fresh/hits.txt',
            matchString: ['beacon'],
            wholeWord: true,
            view: 'countMatches',
          },
        ],
      });
      fs.writeFileSync(
        path.join(run.cwd, 'fresh/hits.txt'),
        FILES[HITS].replace('000 beacon beacon', '000 signal signal')
      );
      const after = await run.call('localSearch', {
        queries: [
          {
            path: 'fresh/hits.txt',
            matchString: ['beacon'],
            wholeWord: true,
            view: 'countMatches',
          },
        ],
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
          /^\d+\t/m.test(data(compact).content ?? ''),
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
        .map(line => Number(line.split('\t')[0]));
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
      nearMiss(
        run,
        await run.call('localFetch', {
          queries: [{ path: 'local/src/calls.ts', startLine: 1, endLine: 2 }],
        }),
        'ranges',
        'startLine at row level'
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
      run.check(
        'sort by bytes equals the file sizes',
        text(listed(bySize)) === text(want),
        { got: listed(bySize), want }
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
    'astSearch',
    'match, rules and views',
    async run => {
      const lineSet = reply =>
        (data(reply).files ?? []).flatMap(file =>
          (file.matches ?? []).map(match => match.line)
        );
      const free = await run.call('astSearch', {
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
      const inside = await run.call('astSearch', {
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
      const files = await run.call('astSearch', {
        queries: [
          {
            operation: 'match',
            path: 'local/src',
            rule: { pattern: 'runTask($A)' },
            view: 'files',
          },
        ],
      });
      const counts = await run.call('astSearch', {
        queries: [
          {
            operation: 'match',
            path: 'local/src',
            rule: { pattern: 'runTask($A)' },
            view: 'countMatches',
          },
        ],
      });
      const content = await run.call('astSearch', {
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
        'view files names the file',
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
      const tree = await run.call('astSearch', {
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
        await run.call('astSearch', {
          queries: [{ operation: 'match', path: 'local/src/calls.ts' }],
        }),
        'rule',
        'match without rule'
      );
    },
  ],
  [
    'astSearch',
    'leads, symbols pages, freshness',
    async run => {
      const send = await run.call('astSearch', {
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
          (data(followed).files ?? []).some(file =>
            file.matches?.some(match => match.line === EXPECT.receiverSendLine)
          ),
          data(followed)
        );
      }
      const input = {
        queries: [{ operation: 'symbols', path: 'local/src', limit: 3 }],
        responseChars: 900,
      };
      const pages = await run.pages('astSearch', input);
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
      run.walkCli('astSearch', input);
      fs.mkdirSync(path.join(run.cwd, 'fresh'), { recursive: true });
      fs.writeFileSync(
        path.join(run.cwd, 'fresh/ast.ts'),
        FILES['local/src/calls.ts']
      );
      const before = await run.call('astSearch', {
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
      const after = await run.call('astSearch', {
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
      run.check(
        'view files lists the same files, no code',
        text([...new Set(listedNames(data(refFiles)))].sort()) ===
          text(EXPECT.coreReferenceFiles) &&
          !text(data(refFiles)).includes('"matches"'),
        data(refFiles)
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
      run.check(
        'callers are entry and service',
        EXPECT.coreCallers.every(name =>
          text(data(callers)).includes(`"${name}"`)
        ),
        data(callers)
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
      run.check(
        'callees are core and service',
        EXPECT.entryCallees.every(name =>
          text(data(callees)).includes(`"${name}"`)
        ),
        data(callees)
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
      const diagnostic = await run.call(
        'lspSearch',
        q({ operation: 'diagnostic', path: 'sem/service.js' })
      );
      run.check(
        'diagnostic reports the implicit any',
        text(data(diagnostic)).includes(String(EXPECT.serviceDiagnosticCode)),
        data(diagnostic)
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
      const key = reply =>
        (data(reply).files ?? []).flatMap(file =>
          (file.matches ?? []).map(
            match => `${file.path}:${match.line}:${match.column}`
          )
        );
      run.check(
        'pages rebuild every reference once',
        text(pages.flatMap(key).sort()) === text(key(whole).sort()),
        { pages: pages.length }
      );
      run.walkCli('lspSearch', input);
      const cursor = pages[0]?.next?.input;
      if (cursor) {
        const resumed = run.cli('lspSearch', cursor).reply;
        run.check(
          'an MCP cursor resumes on the CLI',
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
        'localSearch or astSearch',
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
      run.check(
        'an edit removes a caller on the next call',
        text(data(before)).includes('"entry"') &&
          !text(data(after)).includes('"entry"'),
        { before: data(before).files, after: data(after).files }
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
      const def = await run.call('lspSearch', {
        queries: [
          {
            operation: 'definition',
            path: 'rs/src/main.rs',
            line: 6,
            symbolName: 'helper',
          },
        ],
      });
      const refs = await run.call('lspSearch', {
        queries: [
          {
            operation: 'references',
            path: 'rs/src/main.rs',
            line: 1,
            symbolName: 'helper',
          },
        ],
      });
      const hover = await run.call('lspSearch', {
        queries: [
          {
            operation: 'hover',
            path: 'rs/src/main.rs',
            line: 1,
            symbolName: 'helper',
          },
        ],
      });
      run.check(
        'definition',
        lspAt(def).includes(`main.rs:${EXPECT.rustHelper.definition}`),
        lspAt(def)
      );
      run.check(
        'references',
        EXPECT.rustHelper.references.every(line =>
          lspAt(refs).includes(`main.rs:${line}`)
        ),
        lspAt(refs)
      );
      run.check(
        'hover',
        text(data(hover)).includes(EXPECT.rustHelper.hover),
        data(hover)
      );
    },
  ],
];

/** Every row of every reply in `cases`, for the coverage report. */
export const allRows = cases =>
  cases.flatMap(entry => entry.calls.flatMap(call => rows(call.reply)));
