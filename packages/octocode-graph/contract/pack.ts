// graphBuild and graphQuery as a tool pack of octocode-core's contract: this
// file registers them, so load it before core's `/schema` or `/mcp` entry.
import {
  NEXT_PAGE,
  registerToolPack,
  type ToolPack,
} from '@octocodeai/octocode-core/authoring';
import { graphBuild } from './graph-build.ts';
import { graphQuery } from './graph-query.ts';
import { GRAPH_CASES } from './parity-cases.ts';

export const graphPack = {
  tools: [
    {
      definition: graphBuild,
      policy: {
        family: 'local',
        section: 'local',
        beta: true,
        mutatesWorkspace: true,
      },
      channels: {
        // expandScan resumes a build whose extraction paused at its call's budget.
        row: { expandScan: 'branch' },
        collections: [],
      },
      meanings: {
        expandScan:
          "Resumes a build that paused at its call's budget, from its checkpoints; repeating the call does the same.",
      },
      unlisted: ['parserGlobs', 'keep'],
      purpose: 'fresh snapshots',
      globs: true,
      unplannedHoists: true,
    },
    {
      definition: graphQuery,
      policy: {
        family: 'local',
        section: 'local',
        beta: true,
        rowPageWindow: true,
      },
      channels: {
        row: {
          nextPage: 'linear',
          // cycle0, cycle1, …: the unread members of each listed cycle.
          cycle: 'numbered',
          // impact: each summary list, paged as its own list.
          affectedEntrypoints: 'branch',
          testsToRun: 'branch',
          unmapped: 'branch',
        },
        collections: ['lists', 'nodes'],
      },
      meanings: {
        nextPage: NEXT_PAGE,
        cycle:
          'The unread members of the nth listed cycle (cycle0 is the first); one per cycle with members left.',
        affectedEntrypoints: 'Every affected entrypoint file, paged.',
        testsToRun:
          'Every test file reached, with its reached test functions, paged.',
        unmapped: 'Every changed path outside the graph, paged.',
      },
      unlisted: [
        'includeProvenance',
        'reasons',
        'entries',
        'minScore',
        'minTier',
      ],
      // The viewer batches node IDs by this cap (src/runtime/lib.ts).
      sizedLists: ['target'],
      purpose: 'dependency paths',
      unplannedHoists: true,
    },
  ],
  routes: [
    {
      needs: ['graphBuild', 'graphQuery'],
      text: 'dependents, cycles, impact, issues → graphBuild → graphQuery',
      after: 'securityCheck',
    },
  ],
  // A result reads the snapshot its `graph.id` names: its root, creation time,
  // freshness, call coverage and argument coverage are facts of that snapshot.
  statedOnce: [
    {
      by: '/data/graph/id',
      fields: [
        '/data/graph/root',
        '/data/graph/createdAt',
        '/data/freshness',
        '/data/coverage',
        '/data/argumentCoverage',
      ],
    },
  ],
  parityCases: GRAPH_CASES,
} as const satisfies ToolPack;

registerToolPack(graphPack);
