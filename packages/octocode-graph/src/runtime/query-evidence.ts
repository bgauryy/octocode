// Reverse lookup over the measurements enrich already mapped. Keep the original
// observations separate, including repeated spans and profiles with different units.
import type { Observation } from '../relations.ts';
import { QueryError, resolveLocation, type QueryIndex } from './query-index.ts';
import {
  fileRow,
  plural,
  type QueryArgs,
  type OpResult,
  type Row,
} from './query-ops.ts';
import { formatCost } from './profile.ts';

function witness(I: QueryIndex, edge: Observation, workload?: string): Row {
  const { target, relation, source, artifact, lines } = edge;
  const details = (edge.details ?? {}) as Record<string, unknown>;
  const common = fileRow(I, target, {
    relation,
    source,
    artifact,
    ...(workload && { workload }),
    loc: { path: target, line: lines[0] ?? null },
  });
  if (relation === 'COVERS')
    return {
      ...common,
      ...(lines.length && { coveredLines: lines.length }),
      role: `${source} · ${details.level === 'file' ? 'V8 file coverage' : plural(lines.length, 'covered line')} · ${artifact}`,
      query: `trace ${JSON.stringify(source)} COVERS`,
    };
  if (relation === 'EXECUTES_FILE')
    return {
      ...common,
      durationNs: details.durationNs,
      role: `span ${workload ?? source} · ${artifact}`,
      query: `trace ${source} EXECUTES_FILE`,
    };
  const { self, total, unit } = details;
  if (
    (unit !== 'us' && unit !== 'bytes') ||
    typeof self !== 'number' ||
    typeof total !== 'number'
  )
    throw new QueryError(`Invalid file sample in ${artifact}`);
  return {
    ...common,
    unit,
    self,
    total,
    role: `${workload ? `workload:${workload} · ` : ''}${unit === 'us' ? 'CPU' : 'Heap'} sample · ${formatCost(self, unit)} self · ${formatCost(total, unit)} total · ${artifact}`,
    query: `hot files all ${unit === 'us' ? '--cpu' : '--heap'}`,
  };
}

/** File-level evidence only. A static route, shipped bundle or absent sample cannot prove execution. */
export function evidence(I: QueryIndex, q: QueryArgs): OpResult {
  if (q.args.length !== 1 || q.load || q.tests || q.imports || q.weak)
    throw new QueryError('evidence expects one file without walk filters');
  const { id, line } = resolveLocation(I, q.args[0]);
  if (line != null || I.file.get(id)?.kind === 'package')
    throw new QueryError('evidence needs a source file without a line number');
  const { byFile, workloads } = I.measurements();
  const rows = (byFile.get(id) ?? []).map(edge =>
    witness(I, edge, workloads.get(edge.artifact))
  );
  const providers = I.runtimeProviders();
  const status = rows.length
    ? 'observed'
    : providers.length
      ? 'noMatch'
      : 'unavailable';
  const revision = I.D.enrichment?.revision;
  const summary =
    status === 'observed'
      ? `${plural(rows.length, 'file measurement')} for ${id}. Each row applies only to its recorded run.`
      : status === 'noMatch'
        ? `No matching measurements for ${id}. Execution remains unknown. Check instrumentation, sampled workloads and source mapping.`
        : `No runtime measurements attached for ${id}. Use enrich with V8 or LLVM coverage, OTLP or a CPU or heap profile.`;
  return {
    rows,
    edges: [],
    nodes: [id],
    stats: { status, providers: providers.length },
    summary: revision ? `${summary} Revision ${revision}.` : summary,
  };
}
