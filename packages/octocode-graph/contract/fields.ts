import { z } from 'zod';
import {
  assignFieldIds,
  cursorPosition,
  discoveryNotes,
  fromNext,
  includeProvenance,
  offsetField,
  rowLimit,
} from '@octocodeai/octocode-core/authoring';

/** graphQuery rows per page when `limit` is omitted. */
const GRAPH_QUERY_DEFAULT_LIMIT = 50;

/** Why a syntax site stayed unlinked: the `reason` every unresolved row reports. */
export const graphUnresolvedReason = z.enum([
  'external-package',
  'not-declared-in-repo',
  'type-qualified-unmatched',
  'member-unknown-receiver-in-repo',
  'ambiguous',
  'arity-mismatch',
  'other',
  'local-binding',
  'recovered-declaration',
  'constructor-target-unavailable',
  'constructor-binding-not-assessed',
  'unsupported-constructor-form',
  'recovered-occurrence',
  'scope-not-assessed',
  'binding-unrepresented',
  'unsupported-argument-form',
  'unsupported-argument-group',
]);

/** The `issues` detectors, in run order: the `detector` every finding reports. */
export const graphDetector = z.enum([
  'cycle',
  'dir-cycle',
  'unreachable-file',
  'test-only',
  'unused-export',
  'export-only-local',
  'undeclared-dependency',
  'boundary-violation',
  'unresolved-import',
  'critical-file',
  'single-point-of-failure',
]);

// Fields every graph tool form shares: scope, snapshot pin, page and node reference.
export const path = z
  .string()
  .min(1)
  .default('.')
  .describe('Use the same path for build and query.');
export const snapshot = z.string().regex(/^[A-Za-z0-9][A-Za-z0-9._-]*$/);
export const identity = assignFieldIds(
  {
    path,
    graph: snapshot
      .optional()
      .describe("Copy graphBuild's `graph`. Omit: newest at the same path."),
    includeProvenance: includeProvenance(true),
  },
  'GraphScope'
);
export const page = assignFieldIds(
  {
    limit: rowLimit({
      fallback: GRAPH_QUERY_DEFAULT_LIMIT,
      rows: 'responseChars can end a page first.',
    }),
    offset: fromNext(offsetField.optional()),
    page: fromNext(cursorPosition().optional()),
  },
  'GraphPage'
);
export const list = fromNext(z.string().min(1).optional());
const nodeReference = z.string().min(1);
const TARGET_NOTE =
  'Node ID from find (preferred), a name or a scope-relative file.';
export const target = nodeReference.describe(TARGET_NOTE);
export const kind = z
  .enum(['file', 'symbol', 'package'])
  .optional()
  .describe(
    'Narrow node matches (a target of another kind still resolves); deps, dependents, callers, callees and walk (traversals) and hubs also filter rows.'
  )
  .register(discoveryNotes, {
    description: 'Filter node matches and traversal/hub rows.',
  });
/** One node as `target` names it, or several: the list's own text says what it adds. */
export const sources = z
  .union([
    nodeReference,
    z.array(nodeReference).min(1).max(100).describe('Rows from any.'),
  ])
  .optional()
  .describe(TARGET_NOTE);

export const graphConfidence = z.enum(['high', 'medium', 'low']);
export const graphEdge = z.enum([
  'contains',
  'imports',
  'uses',
  'calls',
  'inherits',
  'passes',
]);
