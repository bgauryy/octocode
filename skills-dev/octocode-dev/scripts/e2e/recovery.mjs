// Exercise an agent's recovery loop on real, mutable sources. Never append
// a stale page to the new snapshot. Only the advertised restart can recover it.
import fs from 'node:fs';
import path from 'node:path';
import { isDeepStrictEqual } from 'node:util';
import { FILES, listingEntries, unnumbered } from './fixtures.mjs';
import { data, errorOf } from './harness.mjs';

const before = FILES['local/data/hits.txt'];
// Same byte length, different evidence.
const after = before.replaceAll('beacon', 'orange');
const scenarios = {
  localFetch: {
    query: file => ({ path: file }),
    verify: pages =>
      unnumbered(pages.map(p => data(p).content).join('')) === after.trimEnd(),
  },
  localSearch: {
    query: file => ({ rgCommand: 'rg beacon ' + file }),
    verify: pages =>
      pages.length === 1 &&
      pages[0].results[0].status === 'empty' &&
      data(pages[0]).filesScanned === 1 &&
      data(pages[0]).files?.length === 0,
  },
  structureSearch: {
    query: file => ({
      operation: 'files',
      path: path.posix.dirname(file),
      limit: 1,
    }),
    verify: (pages, folder) =>
      isDeepStrictEqual(
        pages.flatMap(p => listingEntries(data(p)).map(row => row.path)).sort(),
        ['a.txt', 'b.txt', 'c.txt'].map(name => folder + '/' + name)
      ),
  },
};

export const recoveryCases = Object.entries(scenarios).map(
  ([tool, { query, verify }]) => [
    tool,
    'reject a changed cursor request and restart after a source edit',
    async run => {
      const root = fs.mkdtempSync(path.join(run.cwd, 'recovery-'));
      const folder = path.basename(root);
      const file = folder + '/b.txt';
      try {
        fs.writeFileSync(path.join(root, 'b.txt'), before);
        fs.writeFileSync(path.join(root, 'c.txt'), 'other source\n');
        const first = await run.call(tool, {
          queries: [query(file)],
          responseChars: 750,
        });
        const cursor = first.next?.input;
        if (
          !run.check(
            'the initial source spans pages',
            !errorOf(first) && !!cursor?.cursor,
            first
          )
        )
          return;
        const changed = await run.call(tool, {
          ...cursor,
          queries: [query('local/data/hits.txt')],
        });
        run.check(
          'a conflicting request never advances the cursor',
          data(changed).errorCode === 'invalidInput' && !changed.next,
          changed
        );
        if (tool === 'structureSearch')
          fs.writeFileSync(path.join(root, 'a.txt'), 'inserted\n');
        else fs.writeFileSync(path.join(root, 'b.txt'), after);
        const stale = await run.call(tool, cursor);
        const row = data(stale);
        const restart = row.next?.restart;
        if (
          !run.check(
            'a changed source offers an executable restart without stale evidence',
            row.errorCode === 'staleSnapshot' &&
              row.errorClass === 'restart' &&
              !stale.next &&
              !row.files &&
              !row.content &&
              restart?.tool === tool &&
              !!restart.input,
            stale
          )
        )
          return;
        const pages = await run.pages(restart.tool, restart.input, {
          label: tool + ' restart',
        });
        run.check(
          'the restart sees only the complete edited source',
          pages.every(page => !errorOf(page)) && verify(pages, folder),
          pages.map(p => ({
            status: p.results?.[0]?.status,
            keys: Object.keys(data(p)),
          }))
        );
      } finally {
        fs.rmSync(root, { recursive: true, force: true });
      }
    },
  ]
);
