// Node acquisition shared by CLI and MCP. Only explicit quick review consults retained native snapshots.
import type { QueryData } from './query-index.ts';
import { createHash } from 'node:crypto';
import { getDerived, putDerived } from './graph-cache.ts';
import { readFileSync, statSync } from 'node:fs';
import { fileStamp } from './lib/file-stamp.ts';
import { isAbsolute, join, resolve } from 'node:path';
import { assertAllowedHostPath, resolveWithinRoot } from './contain.ts';
import { compareProfiles } from './profile-paths.ts';
import {
  comparison,
  runDiff,
  pageDiff,
  type DiffPageRequest,
} from './diff-delivery.ts';
import {
  comparisonAvailability,
  comparisonScope,
  declarationsOf,
} from './diff-evidence.ts';
import { readGraph } from './graph-pages.ts';
import { isRecord, nativeWorkspaceRoot, prepareGraphRun } from './lib.ts';
import { sha256 } from './paging/hash.ts';
import { graphPath, readGraphFile } from './query.ts';

interface Saved {
  path: string;
  data: QueryData;
  digest: string;
  statKey: string;
}
const cache = new Map<string, Saved>();
const stamp = (path: string) => {
  const s = statSync(path, { bigint: true });
  return fileStamp(s);
};
function saved(path: string) {
  const statKey = stamp(path);
  const hit = cache.get(path);
  cache.delete(path);
  if (hit?.statKey === statKey) {
    cache.set(path, hit);
    return hit;
  }
  let bytes: Buffer | undefined = readFileSync(path);
  const digest = createHash('sha256').update(bytes).digest('hex');
  if (stamp(path) !== statKey)
    throw new Error('Graph changed during read. Retry the comparison.');
  let parsed: QueryData | undefined;
  const input: Saved = {
    path,
    digest,
    statKey,
    get data() {
      if (!parsed) {
        parsed = readGraphFile(path, bytes);
        bytes = undefined;
      }
      return parsed;
    },
  };
  cache.set(path, input);
  if (cache.size > 8) cache.delete(cache.keys().next().value!);
  return input;
}
export const loadCachedGraph = (path: string) => saved(resolve(path)).data;
function locate(target: string, label: string) {
  assertAllowedHostPath(target, label);
  const found = graphPath(target);
  const path = resolve(found.path);
  assertAllowedHostPath(path, label);
  return { ...found, path };
}
export function openCachedGraph(target: string, label: string) {
  const found = locate(target, label);
  return { ...found, data: loadCachedGraph(found.path) };
}

function pins(d: QueryData, root: string) {
  const byPath = new Map<string, string>();
  for (const chunk of d.chunks ?? []) {
    if (!chunk.built || !chunk.native) return undefined;
    const { path, graph } = chunk.native;
    if (!isAbsolute(path) || !/^\d{8}T\d{6}Z-[\w.-]+$/.test(graph))
      return undefined;
    const dir = resolveWithinRoot(root, path).abs;
    if (byPath.has(dir) && byPath.get(dir) !== graph) return undefined;
    byPath.set(dir, graph);
  }
  return byPath;
}
async function drift(a: QueryData, b: QueryData, overlap: boolean) {
  const unavailable = (reason: string) => ({ status: 'unavailable', reason });
  const root = a.section;
  if (!root || root !== b.section || !isAbsolute(root))
    return unavailable(
      'Different or unknown roots. Compare source revisions in version control.'
    );
  if (overlap)
    return unavailable(
      'Native selections differ. Only shared structure was compared.'
    );
  try {
    assertAllowedHostPath(root);
    const left = pins(a, root),
      right = pins(b, root);
    if (
      !left?.size ||
      !right ||
      left.size !== right.size ||
      [...left.keys()].some(path => !right.has(path))
    )
      return unavailable('Missing or unmatched native pins.');
    const queries = [...left].flatMap(([path, baseline]) =>
      right.get(path) === baseline
        ? []
        : [
            {
              operation: 'drift' as const,
              path,
              baseline,
              graph: right.get(path)!,
            },
          ]
    );
    if (!queries.length)
      return {
        status: 'notChecked',
        basis: 'Same native snapshot IDs. Disk freshness unchecked.',
      };
    await prepareGraphRun();
    const workspaceRoot = await nativeWorkspaceRoot();
    let files = 0,
      first: string | undefined,
      checked = 0;
    for (const query of queries) {
      try {
        const prefix = resolveWithinRoot(workspaceRoot, query.path);
        const answer = await readGraph(query, {
          workspaceRoot,
          snapshotRoot: prefix.abs,
        });
        const summary = answer.summary;
        if (
          !isRecord(summary) ||
          !isRecord(answer.baseline) ||
          !('id' in answer.baseline) ||
          answer.baseline.id !== query.baseline ||
          answer.graph?.id !== query.graph
        )
          continue;
        const rows = answer.rows.filter(
          r => isRecord(r) && r.category === 'file'
        );
        if (
          rows.length !==
          Number(summary.filesAdded) +
            Number(summary.filesRemoved) +
            Number(summary.filesChanged)
        )
          continue;
        const row = rows[0];
        if (isRecord(row) && typeof row.path === 'string')
          first ??= resolveWithinRoot(root, query.path)
            .rel.split('/')
            .filter(Boolean)
            .concat(row.path)
            .join('/');
        files += rows.length;
        checked++;
      } catch {
        /* Expired pins do not invalidate other observed changes. */
      }
    }
    if (!checked)
      return unavailable(
        'Native pins expired, outside workspace or unreadable.'
      );
    return {
      status: files ? 'changed' : 'partial',
      files,
      first,
      checked,
      pairs: queries.length,
      coverage: 'Digest coverage unknown. Disk freshness unchecked.',
      ...(queries.length === 1 && {
        inspect: { tool: 'graphQuery', input: { queries } },
      }),
    };
  } catch {
    return unavailable(
      'Native evidence unavailable. Compare source revisions.'
    );
  }
}

function quick(a: Saved, b: Saved, request: DiffPageRequest) {
  const selected = comparisonScope(a.data, b.data);
  const { before, after, commonScopes } = selected;
  const available = comparisonAvailability(before, after);
  const full =
    a.digest === b.digest
      ? undefined
      : comparison(a.data, b.data, request).full;
  const sum = (...keys: string[]) =>
    keys.reduce((n, k) => n + (full?.summary[k] ?? 0), 0);
  const membership =
    available.declarations &&
    !(declarationsOf(before) && declarationsOf(after));
  const counts = {
    files: available.files
      ? sum('filesAdded', 'filesRemoved', 'filesRenamed')
      : null,
    edges: available.edges
      ? sum('edgesAdded', 'edgesRemoved', 'edgesChanged')
      : null,
    calls: available.calls
      ? sum('callsAdded', 'callsRemoved', 'callsChanged')
      : null,
    imports: available.imports
      ? sum('importsAdded', 'importsRemoved', 'importsChanged')
      : null,
    declarations:
      declarationsOf(before) && declarationsOf(after)
        ? sum('declarationsAdded', 'declarationsRemoved', 'declarationsChanged')
        : null,
    callGraphMembership: membership
      ? sum('callGraphSymbolsAdded', 'callGraphSymbolsRemoved')
      : null,
    symbolEvidence: membership ? sum('callGraphSymbolsChanged') : null,
  };
  const settings = (d: QueryData) => ({
    binding: d.coverage?.bindingScope ?? 'unknown',
    lsp: d.callStats?.lsp ?? 'unknown',
    probes: d.callStats?.scope ?? 'unknown',
  });
  const left = settings(a.data),
    right = settings(b.data);
  const mismatch = JSON.stringify(left) !== JSON.stringify(right);
  const shared = commonScopes ?? a.data.coverage?.scopes ?? 'all';
  const partial = !!(
    commonScopes ||
    mismatch ||
    a.data.coverage?.isPartial ||
    b.data.coverage?.isPartial ||
    a.data.uncoveredFiles?.length ||
    b.data.uncoveredFiles?.length ||
    a.data.snapshot?.isPartial ||
    b.data.snapshot?.isPartial ||
    !available.files ||
    !available.calls ||
    !available.imports ||
    !available.edges
  );
  const changed = Object.values(counts).some(Boolean) || !!full?.review.length;
  const witness =
    full?.review.find(r => r.severity === 'high') ??
    full?.review.find(r => r.kind === 'call') ??
    full?.review[0];
  const snapshot = (input: Saved) => ({
    id: input.digest,
    root: input.data.section ?? null,
  });
  return {
    snapshots: {
      kind: 'exportBytesSha256',
      before: snapshot(a),
      after: snapshot(b),
    },
    scope: {
      shared:
        JSON.stringify(shared).length > 160
          ? { count: shared.length, sha256: sha256(JSON.stringify(shared)) }
          : shared,
      partial,
      ...(commonScopes && { excluded: 'outside overlap and global metrics' }),
      tests: 'production relations',
      toolchain: 'unverified',
      ...left,
      ...(mismatch && { after: right, warning: 'Extraction settings differ.' }),
    },
    structure: {
      status: changed
        ? 'changed'
        : !Object.values(available).some(Boolean)
          ? 'unavailable'
          : partial
            ? 'partial'
            : 'unchanged',
      counts,
      findings: full?.review.length ?? 0,
      ...(witness && { witness: witness.text.slice(0, 240) }),
    },
  };
}

// Only byte-identical exports may reuse a validation result before parsing. Retain
// the snapshot selectors, never the engine's answer or a freshness judgement.
interface EqualReview {
  review: ReturnType<typeof quick>;
  selectors: Pick<QueryData, 'section' | 'chunks'>;
}
const equalReviews = new WeakMap<Saved, EqualReview>();
function equalReview(input: Saved, request: DiffPageRequest) {
  const active = equalReviews.get(input);
  if (active) return active;
  const namespace = 'equal-review-v1';
  const key = { sha256: input.digest };
  const hit = getDerived(namespace, key) as {
    digest?: string;
    value?: EqualReview;
  } | null;
  if (
    hit?.value?.review?.snapshots?.before?.id === input.digest &&
    hit.value.selectors &&
    hit.digest === sha256(JSON.stringify(hit.value))
  ) {
    equalReviews.set(input, hit.value);
    return hit.value;
  }
  const review = quick(input, input, request);
  const { section, chunks } = input.data;
  const value = { review, selectors: { section, chunks } };
  putDerived(namespace, key, { value, digest: sha256(JSON.stringify(value)) });
  equalReviews.set(input, value);
  return value;
}

interface Options {
  profiles?: string;
  workload?: string;
  view?: string;
  pair?: string;
  tokens?: number;
  cursor?: string;
}
export async function reviewGraphs(
  before: string | undefined,
  after: string,
  opts: Options
) {
  const current = locate(after, 'after').path;
  const previous =
    before === undefined
      ? join(current, '..', 'previous.json')
      : locate(before, 'before').path;
  assertAllowedHostPath(previous, 'before');
  if (
    before === undefined &&
    !statSync(previous, { throwIfNoEntry: false })?.isFile()
  )
    throw new Error(
      `no ${previous}: refresh the result once or compare two graphs with explicit before and after paths`
    );
  const a = saved(previous),
    b = previous === current ? a : saved(current);
  const pair = sha256(JSON.stringify([previous, a.digest, current, b.digest]));
  if (opts.pair !== undefined && opts.pair !== pair)
    throw new Error(
      'stale diff pair: paths or content changed. Restart the comparison.'
    );
  const request = {
    before: previous,
    after: current,
    pair,
    tokens: opts.tokens,
    cursor: opts.cursor,
  };
  if (opts.view !== undefined && opts.view !== 'quick' && opts.view !== 'full')
    throw new Error('Unknown diff view');
  if (opts.profiles !== undefined || opts.workload !== undefined) {
    const { profiles, workload } = opts;
    if (
      (profiles !== 'cpu' && profiles !== 'heap') ||
      typeof workload !== 'string' ||
      !workload.trim() ||
      opts.view === 'quick'
    )
      throw new Error(
        'Use --profiles cpu|heap with --workload NAME as a separate diff view.'
      );
    const report = compareProfiles(a.data, b.data, profiles, workload);
    const result = pageDiff(report, a.data, b.data, {
      ...request,
      profiles,
      workload,
      identity: sha256(
        JSON.stringify(['profiles-v1', pair, profiles, workload])
      ),
    });
    const text = [
      `${workload} · ${profiles} · ${result.reason ?? 'comparable'}`,
      result.basis,
      JSON.stringify({ before: result.before, after: result.after }),
      ...result.paths.map(p => JSON.stringify(p)),
      ...(result.next
        ? [`Next: diff_graph(${JSON.stringify(result.next.arguments)})`]
        : []),
    ].join('\n');
    return { result, text };
  }
  if (opts.view === 'quick') {
    if (opts.cursor !== undefined || opts.tokens !== undefined)
      throw new Error(
        'Quick review is a summary. Use details for --cursor or --tokens.'
      );
    const equal = a.digest === b.digest ? equalReview(a, request) : undefined;
    const d = equal?.review ?? quick(a, b, request);
    const source = await drift(
      equal?.selectors ?? a.data,
      equal?.selectors ?? b.data,
      !!d.scope.excluded
    );
    const details = {
      tool: 'diff_graph',
      arguments: { ...request, format: 'json' },
    };
    const result = { ...d, details, source };
    return {
      result,
      text: [
        `Structure ${d.structure.status} in saved scope. ${d.structure.witness ?? ''}`,
        `Source ${source.status} ${JSON.stringify(source)}`,
        JSON.stringify(d.scope),
        JSON.stringify(d.structure.counts),
        `Details diff_graph(${JSON.stringify(details.arguments)})`,
      ].join('\n'),
    };
  }
  return { result: runDiff(a.data, b.data, request), text: undefined };
}
