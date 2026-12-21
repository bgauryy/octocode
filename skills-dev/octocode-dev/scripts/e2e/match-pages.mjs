// Both source readers must page a selection without an explicit responseChars.
import { readContent } from './fixtures.mjs';
import { data } from './harness.mjs';

export async function checkMatchPages(run, tool, query, source) {
  const input = { queries: [query] };
  const label = 'automatic matchString pages';
  const pages = await run.pages(tool, input, { label });
  // ORed literals can hit the same line. Count the source line once, keeping
  // its absolute gutter, and exclude the optional declaration index.
  const expected = source
    .split('\n')
    .flatMap((line, index) =>
      query.matchString.some(term => line.includes(term))
        ? [`${index + 1}:${line}`]
        : []
    );
  const actual = pages.flatMap(page =>
    readContent(data(page).content ?? '').body.filter(line => line !== '--')
  );
  run.check(
    'matchString pages return each selected line once in source order',
    pages.length > 1 &&
      expected.length > 0 &&
      JSON.stringify(actual) === JSON.stringify(expected),
    { pages: pages.length, expected: expected.length, got: actual.length }
  );
}
