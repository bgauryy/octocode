import { expect, it } from 'vitest';
import { directToolOutputSchema } from '@octocodeai/octocode-core/schema';
import { envelope as bulk } from './support.ts';

const envelope = (data: Record<string, unknown>) =>
  bulk({ graph: { id: 'snapshot' }, ...data });
const graph = directToolOutputSchema('graphQuery');
const language = { language: 'typescript', files: 1 };
const config = { path: 'package.json', scope: '.' };
const unlinked = { path: 'src/a.ts', line: 3, message: 'missing module' };

it('preserves current and earlier language rows and distinguishes empty from absent', () => {
  for (const fields of [
    {},
    { languages: [] },
    { languages: [language, { ...language, files: 0, linking: 'relative' }] },
  ]) {
    const reply = envelope({ operation: 'stats', ...fields });
    expect(graph.parse(reply)).toStrictEqual(reply);
  }
});

it('preserves impact details, import diagnostics and issue baselines', () => {
  for (const data of [
    {
      operation: 'impact',
      summary: {
        changed: ['a.ts#name'],
        components: ['app'],
        configChanges: [
          config,
          { ...config, seeded: false, keys: ['scripts'] },
        ],
      },
    },
    { operation: 'dependents', summary: { unlinkedPathImports: [unlinked] } },
    {
      operation: 'issues',
      baseline: {
        resolvedFindings: [
          { id: 'old' },
          {
            id: 'known',
            detector: 'dead-code',
            subject: 'a.ts',
            title: 'unused',
          },
        ],
      },
    },
  ]) {
    const reply = envelope(data);
    expect(graph.parse(reply)).toStrictEqual(reply);
  }
});

it.each([
  { languages: null },
  { languages: [null] },
  { languages: [{ files: 1 }] },
  { languages: [{ ...language, linking: null }] },
  { languages: [{ ...language, extra: true }] },
  ...['1', -1, 1.5, Number.MAX_SAFE_INTEGER + 1].map(files => ({
    languages: [{ ...language, files }],
  })),
  { summary: { changed: [false] } },
  { summary: { components: [{}] } },
  { summary: { configChanges: [{ ...config, seeded: 1 }] } },
  { summary: { configChanges: [{ ...config, keys: [1] }] } },
  { summary: { unlinkedPathImports: [{ ...unlinked, line: -1 }] } },
  { baseline: { resolvedFindings: [{ title: 'missing id' }] } },
])('rejects malformed graph data %j', fields => {
  expect(
    graph.safeParse(envelope({ operation: 'stats', ...fields })).success
  ).toBe(false);
});
