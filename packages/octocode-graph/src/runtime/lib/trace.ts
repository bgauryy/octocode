// Opt-in benchmark spans use one monotonic process clock. No paths, arguments,
// environment values or payloads belong here. Child calls may overlap.
export const tracing = process.env.OCTOCODE_GRAPH_TRACE === '1';

interface TraceFields {
  bytes?: number;
  branch?: 'installed' | 'override';
  digest?: string;
  operation?: string;
  hit?: boolean;
}

export function trace(phase: string, startMs: number, fields?: TraceFields) {
  if (!tracing) return;
  const durationMs = performance.now() - startMs;
  process.stderr.write(
    `octocode-graph-trace ${JSON.stringify({
      phase,
      startMs,
      durationMs,
      ...fields,
    })}\n`
  );
}
