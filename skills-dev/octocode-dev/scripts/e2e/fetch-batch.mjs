// Compare the two readers' batches with independent requests on both surfaces.
import { isDeepStrictEqual } from 'node:util';
import { data } from './harness.mjs';
import { readContent, rowLine } from './fixtures.mjs';

const lines = content =>
  readContent(content ?? '').body.filter(line => line !== '--');

export async function checkFetchBatch(run, tool, { range, match, scope = {} }) {
  // Repeat the sparse selector after an empty row. One provider read may
  // serve both indexes, even when their page boundaries differ.
  const { path } = match;
  const invalid = { path, ranges: [{ startLine: 2, endLine: 1 }] };
  const empty = { path, matchString: ['absent_marker'] };
  const queries = [range, match, invalid, empty, match];
  const contextOnly = data(
    await run.call(tool, {
      ...scope,
      queries: [{ path, contextLines: { before: 1, after: 1 } }],
    })
  );
  run.check(
    'a context window without a selector never becomes a whole file',
    contextOnly.errorCode === 'invalidInput' &&
      contextOnly.errorClass === 'correctInput' &&
      contextOnly.error?.includes('matchString') &&
      !contextOnly.content,
    contextOnly
  );
  const single = [];
  for (const query of queries)
    single.push(
      await run.call(
        tool,
        { queries: [{ ...scope, ...query }] },
        { label: 'independent fetch' }
      )
    );

  for (const [label, input] of Object.entries({
    'successful batch': { ...scope, queries: [range, match] },
    'default mixed batch': { ...scope, queries },
    'small mixed pages': { ...scope, queries, responseChars: 700 },
  })) {
    const pages = await run.pages(tool, input, { label });
    const rows = pages.flatMap(page =>
      page.results.map(row => ({
        ...row,
        data: { ...page.shared?.data, ...row.data },
      }))
    );
    run.check(
      `${label} only returns requested indexes`,
      (!input.responseChars || pages.length > 1) &&
        rows.every(row => input.queries[row.index]),
      rows.map(row => [row.index, row.status])
    );
    for (const [index, query] of input.queries.entries()) {
      const expected = data(single[index]);
      const parts = rows.filter(row => row.index === index);
      const first = parts[0];
      // A validation failure never read a revision. Inheriting one from
      // shared.data would give the rejected row a fabricated citation.
      const pinned = parts.every(
        row => row.data.commitSha === expected.commitSha
      );
      if (query === invalid || query === empty) {
        const rejected = query === invalid;
        run.check(
          label +
            (rejected
              ? ' isolates the invalid range'
              : ' keeps the empty selection'),
          parts.length === 1 &&
            pinned &&
            !first.data.content &&
            (rejected
              ? first.status === 'error' &&
                first.data.errorCode === 'invalidInput' &&
                first.data.errorCode === expected.errorCode
              : first.status === 'empty' &&
                first.status === single[index].results?.[0]?.status),
          parts
        );
        continue;
      }
      // '--' separates windows within a page. Across pages the source
      // gutters retain every gap and must be identical in order and text.
      const actual = parts.flatMap(row => lines(row.data.content));
      const keys = parts.flatMap(row =>
        Object.entries(row.data.matchKeys ?? {})
      );
      run.check(
        `${label} preserves independent selection ${index}`,
        Boolean(expected.content) &&
          (!scope.ref || Boolean(expected.commitSha)) &&
          pinned &&
          parts.every(row => !row.status) &&
          isDeepStrictEqual(keys, Object.entries(expected.matchKeys ?? {})) &&
          parts.every(row => {
            const shown = new Set(lines(row.data.content).map(rowLine));
            return Object.keys(row.data.matchKeys ?? {}).every(key =>
              shown.has(Number(key))
            );
          }) &&
          isDeepStrictEqual(actual, lines(expected.content)) &&
          (parts.length !== 1 || first.data.content === expected.content),
        {
          parts: parts.length,
          got: actual.length,
          expected: lines(expected.content).length,
          pinned,
          keys,
        }
      );
    }
  }
  return { range: single[0], match: single[1] };
}
