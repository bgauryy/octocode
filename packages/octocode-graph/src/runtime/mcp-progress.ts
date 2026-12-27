// Bridge pipeline RunEvents to standard MCP `notifications/progress` updates.
// Keeps progress monotonic on a 0..100 scale even when scopeTooBroad splits chunks mid-run,
// throttles high-frequency sub-phase ticks, and halts cleanly on close/abort.
import type { RunEvent } from './types.ts';

export type ProgressToken = string | number;

export interface ProgressUpdate {
  progress: number;
  total?: number;
  message?: string;
}

export type ProgressReporter = (update: ProgressUpdate) => void;

export interface ProgressBridge {
  onEvent: (event: RunEvent) => void;
  close: () => void;
}

const isPlainRecord = (value: unknown): value is Record<string, unknown> =>
  typeof value === 'object' && value !== null && !Array.isArray(value);

/** Extract a valid MCP `_meta.progressToken` (non-empty string or finite number) from request params. */
export function extractProgressToken(
  params: Record<string, unknown>
): ProgressToken | undefined {
  const meta = params['_meta'];
  if (!isPlainRecord(meta)) return undefined;
  const token = meta.progressToken;
  if (typeof token === 'string' && token.length > 0) return token;
  if (typeof token === 'number' && Number.isFinite(token)) return token;
  return undefined;
}

const PHASE_PROGRESS_LSP: Record<string, { start: number; done: number }> = {
  list: { start: 5, done: 15 },
  plan: { start: 16, done: 20 },
  graph: { start: 22, done: 70 },
  stitch: { start: 72, done: 78 },
  lsp: { start: 80, done: 90 },
  verify: { start: 91, done: 95 },
  metrics: { start: 96, done: 99 },
};

const PHASE_PROGRESS_NO_LSP: Record<string, { start: number; done: number }> = {
  list: { start: 5, done: 15 },
  plan: { start: 16, done: 20 },
  graph: { start: 22, done: 82 },
  stitch: { start: 84, done: 90 },
  verify: { start: 91, done: 95 },
  metrics: { start: 96, done: 99 },
};

const num = (value: unknown) =>
  typeof value === 'number' && Number.isFinite(value) ? value : undefined;

const str = (value: unknown) =>
  typeof value === 'string' && value.length > 0 ? value : undefined;

export function createBuildProgressBridge(
  report: ProgressReporter,
  {
    throttleMs = 250,
    now = Date.now,
    lspOff = false,
  }: { throttleMs?: number; now?: () => number; lspOff?: boolean } = {}
): ProgressBridge {
  let closed = false;
  let noLsp = lspOff;
  let lastProgress = 0;
  let lastEmitAt = -Infinity;

  const emit = (progress: number, message: string, throttle = false) => {
    if (closed) return;
    const clamped = Math.max(lastProgress, Math.min(100, Math.round(progress)));
    const ts = now();
    if (throttle && clamped === lastProgress && ts - lastEmitAt < throttleMs)
      return;
    lastProgress = clamped;
    lastEmitAt = ts;
    report({ progress: clamped, total: 100, message });
  };

  const onEvent = (event: RunEvent) => {
    if (closed) return;
    switch (event.type) {
      case 'run': {
        if (isPlainRecord(event.options) && event.options.lsp === 'off')
          noLsp = true;
        const name = str(event.name);
        emit(2, name ? `starting build: ${name}` : 'starting build');
        break;
      }
      case 'phase': {
        const id = str(event.id);
        const state = str(event.state);
        if (!id || !state) break;
        const bands = noLsp ? PHASE_PROGRESS_NO_LSP : PHASE_PROGRESS_LSP;
        const band = bands[id];
        if (!band) break;
        const value = state === 'start' ? band.start : band.done;
        const files = num(event.files);
        const chunks = num(event.chunks);
        const total = num(event.total);
        const detail =
          str(event.note) ??
          (files !== undefined
            ? `${files} files`
            : chunks !== undefined
              ? `${chunks} chunk(s)`
              : total !== undefined && state === 'start'
                ? `${total} item(s)`
                : undefined);
        emit(value, detail ? `${id} ${state}: ${detail}` : `${id} ${state}`);
        break;
      }
      case 'progress': {
        if (event.phase === 'graph') {
          const done = num(event.done) ?? 0;
          const total = Math.max(1, num(event.total) ?? 1);
          const span = noLsp ? 60 : 48;
          const pct = 22 + (done / total) * span;
          emit(pct, `graph chunks: ${done}/${total}`);
        }
        break;
      }
      case 'chunk': {
        const id = str(event.id) ?? 'chunk';
        const state = str(event.state) ?? 'running';
        const buildLine = str(event.build);
        if (state === 'ingesting' && buildLine) {
          emit(Math.max(lastProgress, 22), `${id}: ${buildLine}`, true);
          break;
        }
        const cache = str(event.cache);
        const suffix =
          state === 'error' && str(event.error)
            ? `: ${str(event.error)}`
            : cache === 'hit'
              ? ' (cache hit)'
              : '';
        emit(Math.max(lastProgress, 22), `chunk ${id}: ${state}${suffix}`);
        break;
      }
      case 'lsp': {
        const stats = isPlainRecord(event.stats) ? event.stats : undefined;
        const probed = num(stats?.probed) ?? 0;
        const total = Math.max(1, num(stats?.total) ?? 1);
        const pct = 80 + Math.min(9, (probed / total) * 9);
        emit(pct, `lsp: ${probed}/${total} probes`, true);
        break;
      }
      case 'done': {
        emit(100, 'graph build complete');
        break;
      }
      case 'refreshed': {
        emit(100, 'graph refresh complete');
        break;
      }
      default:
        break;
    }
  };

  return {
    onEvent,
    close() {
      closed = true;
    },
  };
}
