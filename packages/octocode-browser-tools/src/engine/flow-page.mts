import { capturePath } from './capture-path.mjs';
import { chromeOutputLimits as limits } from './chrome-contract.mjs';
import { createHash } from 'node:crypto';
import { readFileSync } from 'node:fs';
import { execFile } from 'node:child_process';
import { resolve } from 'node:path';
import { promisify } from 'node:util';

const execute = promisify(execFile);
/** Saved files that hold credentials by contract (cookies, localStorage): the reply never inlines their values. */
const CREDENTIAL_SAVE = /(^|[\\/])(local-)?storage-state[^\\/]*\.json$/;
const parse = (text: string) =>
  JSON.parse(text, (_key, value, context) =>
    typeof value === 'number' &&
    !Number.isSafeInteger(value) &&
    context?.source &&
    /^-?\d+$/.test(context.source)
      ? JSON.rawJSON(context.source)
      : value
  );
const query = (
  file: string,
  pointer = '',
  cursor = 0,
  limit: number = limits.extractionRows,
  workspace = process.cwd()
) => ({
  tool: 'query',
  query: {
    file: capturePath(file, workspace),
    limit,
    cursor,
    ...(pointer ? { pointer } : {}),
  },
});
export type ReaderQueryCall = {
  tool: string;
  query: Record<string, unknown>;
};
type StepOrigin = {
  capturedAt?: unknown;
  selectedUrl?: string;
  frameId?: string;
  title?: string;
  url?: string;
  [key: string]: unknown;
};
type RawStepRecord = {
  index?: number;
  op?: string;
  status?: string;
  artifact?: string;
  startedAt?: unknown;
  finishedAt?: unknown;
  source?: StepOrigin;
  targetId?: unknown;
  sessionId?: unknown;
  condition?: { url?: string; [key: string]: unknown };
  data?: Record<string, unknown>;
  scope?: unknown;
  enabled?: unknown;
  note?: unknown;
  next?: unknown;
  [key: string]: unknown;
};
type RawEventEntry = {
  artifact?: string;
  [key: string]: unknown;
};
type RawFlowFile = {
  steps?: RawStepRecord[];
  coverage?: unknown;
  eventCoverage?: RawEventEntry[];
  webmcpTools?: unknown[];
  downloadedFiles?: { file?: unknown; [key: string]: unknown }[];
  requestedSteps?: number;
  completedSteps?: number;
  failedOptionalSteps?: { step?: number; error?: unknown }[];
  failure?: {
    step?: number;
    error?: unknown;
    diagnostics?: Record<string, unknown>;
  };
};
type HelperPageRow = {
  next?: { continue?: { args: string[] } } | ReaderQueryCall;
  [key: string]: unknown;
};
type HelperPageOutput = {
  index?: unknown;
  indexReused?: unknown;
  next?: {
    continue?: { args: string[]; [key: string]: unknown };
    query?: Record<string, unknown>;
  };
  rows: HelperPageRow[];
  [key: string]: unknown;
};

const argumentsFor = (input: Record<string, unknown>) =>
  Object.entries(input).flatMap(([key, value]) => [
    `--${key}`,
    typeof value === 'string' ||
    typeof value === 'number' ||
    typeof value === 'boolean'
      ? String(value)
      : JSON.stringify(value),
  ]);
/** Integer lexemes beyond the safe range travel as integer strings: the typed `where` contract's exact form. */
const exactPredicates = (text: string): unknown =>
  JSON.parse(text, (_key, value, context) =>
    typeof value === 'number' &&
    Number.isInteger(value) &&
    !Number.isSafeInteger(value) &&
    /^-?\d+$/.test(context?.source ?? '')
      ? context!.source
      : value
  );
/**
 * The MCP `query` call for a reader helper's continuation arguments. Helper `artifact` pages are
 * window mode, so the window is explicit: `query` reads rows unless offset or length says otherwise.
 */
export const readerRoute = (
  runArgs: string[],
  tool: string,
  workspace: string
): ReaderQueryCall => {
  const routedQuery: Record<string, unknown> = {};
  for (let i = 0; i < runArgs.length; i += 2) {
    const key = runArgs[i].slice(2),
      value = runArgs[i + 1];
    routedQuery[key] = ['cursor', 'limit', 'offset', 'length'].includes(key)
      ? Number(value)
      : key === 'where'
        ? exactPredicates(value)
        : key === 'select'
          ? (JSON.parse(value) as unknown)
          : value;
  }
  if (typeof routedQuery.file === 'string' && routedQuery.file)
    routedQuery.file = capturePath(routedQuery.file, workspace);
  if (
    tool === 'artifact' &&
    routedQuery.offset === undefined &&
    routedQuery.length === undefined
  )
    routedQuery.length = 8000;
  return { tool: 'query', query: routedQuery };
};

// Read pages through the existing evidence engine: one index and one pagination contract.
export async function flowPage(
  file: string,
  readNext: (file: string, format?: string, length?: number) => ReaderQueryCall,
  queryScript: string,
  workspace = process.cwd()
) {
  const pageQuery = (
    targetFile: string,
    pointer = '',
    cursor = 0,
    limit: number = limits.extractionRows
  ) => query(targetFile, pointer, cursor, limit, workspace);
  const flow = JSON.parse(readFileSync(file, 'utf8')) as RawFlowFile;
  if (!Array.isArray(flow.steps)) throw Error('Browser result needs steps');
  const steps: Record<string, unknown>[] = [];
  const sources: Record<string, unknown>[] = [];
  const sourceKeys: string[] = [];
  /** The last URL a step reached on each target: selection URLs go stale after a navigation. */
  const lastUrl = new Map<unknown, string>();
  // True when the page stops before the last step: the rest sits behind next.steps.
  let more = false;
  let nextStepCursor = 0;
  for (const [stepIndex, source] of flow.steps.entries()) {
    if (steps.length >= limits.steps) {
      more = true;
      nextStepCursor = stepIndex;
      break;
    }
    // Completed input operations need acknowledgement, not an echoed event/target record.
    if (
      source.status === 'complete' &&
      !source.condition &&
      !source.healed &&
      !source.dialog &&
      !source.popup &&
      !source.preview &&
      !(source.op === 'wait' && source.data) &&
      typeof source.op === 'string' &&
      ['act', 'wait', 'waitEvent', 'listen'].includes(source.op)
    )
      continue;
    const { artifact, startedAt, finishedAt, source: origin, ...row } = source;
    const withheld =
      typeof row.saved === 'string' && CREDENTIAL_SAVE.test(row.saved);
    if (withheld) {
      delete row.data;
      row.note = 'Values stay in the saved file; they are not echoed here.';
    }
    if (origin) {
      // One source per page: the URL a step reached, else the last one reached on its target, else
      // the selection URL. The saved result keeps every raw field.
      const { capturedAt, selectedUrl, frameId, title, ...location } = origin;
      const targetId = typeof row.targetId === 'string' ? row.targetId : '';
      const sessionId = typeof row.sessionId === 'string' ? row.sessionId : '';
      const scopeKey = `${targetId}\0${frameId ?? ''}\0${sessionId}`;
      const url = location.url ?? lastUrl.get(scopeKey) ?? selectedUrl;
      delete location.url;
      if (url) lastUrl.set(scopeKey, url);
      const identity = {
        ...location,
        ...(url ? { url } : {}),
        ...(frameId ? { frameId } : {}),
        targetId: row.targetId,
        ...(row.sessionId ? { sessionId: row.sessionId } : {}),
      };
      delete row.targetId;
      delete row.sessionId;
      const key = JSON.stringify(identity);
      let id = sourceKeys.indexOf(key);
      if (id < 0) {
        id = sources.length;
        sourceKeys.push(key);
        sources.push(
          Buffer.byteLength(key) <= limits.cdpBytes
            ? identity
            : { next: pageQuery(file, '/steps', flow.steps.indexOf(source), 1) }
        );
      }
      // Only some steps read the title; it names the page, it does not make it another one.
      if (title && !sources[id].next) sources[id].title ??= title;
      if (url && row.condition?.url === url) {
        const { url: _same, ...condition } = row.condition;
        row.condition = condition;
      }
      row.source = id;
      row.capturedAt = capturedAt;
    }
    if (
      artifact &&
      !withheld &&
      row.status === 'complete' &&
      typeof row.op === 'string' &&
      ['extract', 'cdp', 'protocol', 'webmcp'].includes(row.op)
    ) {
      if (row.op === 'extract') {
        const next = pageQuery(artifact);
        const rawBytes = readFileSync(artifact);
        let inlinePage: Record<string, unknown> | null = null;
        if (rawBytes.length <= limits.extractionBytes) {
          const parsedItems = parse(rawBytes.toString('utf8'));
          if (
            Array.isArray(parsedItems) &&
            parsedItems.length <= limits.extractionRows
          ) {
            const candidate = {
              file: resolve(workspace, next.query.file),
              sha256: createHash('sha256').update(rawBytes).digest('hex'),
              scanned: parsedItems.length,
              matched: parsedItems.length,
              cursor: 0,
              returned: parsedItems.length,
              rows: parsedItems.map((value, sourceIndex) => ({
                sourceIndex,
                sourcePointer: `/${sourceIndex}`,
                value,
              })),
            };
            if (
              Buffer.byteLength(JSON.stringify(candidate)) <=
              limits.extractionBytes
            )
              inlinePage = candidate;
          }
        }
        if (inlinePage) {
          row.data = inlinePage;
        } else {
          const result = await execute(
            process.execPath,
            [queryScript, ...argumentsFor(next.query)],
            { maxBuffer: 1024 * 1024, timeout: 10000, cwd: workspace }
          );
          const page = parse(result.stdout) as HelperPageOutput;
          delete page.index;
          delete page.indexReused;
          if (page.next?.continue)
            page.next = readerRoute(
              page.next.continue.args.slice(1),
              'query',
              workspace
            );
          if (page.next?.query) page.next.query.limit = limits.continuationRows;
          for (const item of page.rows)
            if (item.next && 'continue' in item.next && item.next.continue)
              item.next = readerRoute(
                item.next.continue.args.slice(1),
                'artifact',
                workspace
              );
          row.data =
            Buffer.byteLength(JSON.stringify(page)) <= limits.extractionBytes
              ? page
              : { next: pageQuery(artifact, '', 0, limits.continuationRows) };
        }
      } else {
        const stepByteCap =
          row.op === 'webmcp' ? limits.extractionBytes : limits.cdpBytes;
        const rawBytes = readFileSync(artifact);
        if (rawBytes.length <= stepByteCap) {
          row.data = parse(rawBytes.toString('utf8')) as Record<
            string,
            unknown
          >;
        } else if (rawBytes.length <= 8 * 1024 * 1024) {
          const parsed = parse(rawBytes.toString('utf8'));
          const entries =
            parsed && typeof parsed === 'object' && !Array.isArray(parsed)
              ? Object.entries(parsed as Record<string, unknown>)
              : [];
          const arrayEntries = entries.filter(([, v]) => Array.isArray(v));
          const otherEntries = entries.filter(([, v]) => !Array.isArray(v));
          const meta = Object.fromEntries(otherEntries);
          if (
            arrayEntries.length === 1 &&
            Buffer.byteLength(JSON.stringify(meta)) <= 400
          ) {
            const [key, list] = arrayEntries[0] as [string, unknown[]];
            const pointerPath = `/${key.replace(/~/g, '~0').replace(/\//g, '~1')}`;
            let count = Math.min(list.length, limits.extractionRows);
            const buildSlice = (n: number) => ({
              ...meta,
              total: list.length,
              pointer: pointerPath,
              ...(n > 0 ? { rows: list.slice(0, n) } : {}),
              ...(n < list.length
                ? {
                    next: pageQuery(
                      artifact,
                      pointerPath,
                      n,
                      limits.continuationRows
                    ),
                  }
                : {}),
            });
            while (
              count > 0 &&
              Buffer.byteLength(JSON.stringify(buildSlice(count))) > stepByteCap
            )
              count--;
            row.data = buildSlice(count);
          } else if (entries.length > 0) {
            const keys = Object.fromEntries(
              entries
                .slice(0, 16)
                .map(([k, v]) => [
                  k,
                  Array.isArray(v) ? v.length : v === null ? 'null' : typeof v,
                ])
            );
            row.data = {
              keys,
              next: readNext(artifact, 'json', 8000),
            };
          } else {
            row.data = { next: readNext(artifact, 'json', 8000) };
          }
        } else {
          row.data = { next: readNext(artifact, 'json', 8000) };
        }
        if (row.data && !Object.keys(row.data).length) delete row.data;
      }
    } else if (
      artifact &&
      (row.status !== 'complete' ||
        (typeof row.op === 'string' &&
          !['act', 'wait', 'goto'].includes(row.op)))
    )
      row.next = readNext(artifact);
    if (
      row.status === 'complete' &&
      row.op === 'cdp' &&
      !row.data &&
      !row.condition &&
      !row.scope &&
      !row.enabled &&
      !row.note
    )
      continue;
    if (Buffer.byteLength(JSON.stringify(row)) > limits.stepBytes) {
      for (const key of Object.keys(row))
        if (!['index', 'op', 'status'].includes(key)) delete row[key];
      row.next = pageQuery(file, '/steps', flow.steps.indexOf(source), 1);
    }
    // Never skip a step when its page would exceed the window.
    if (
      steps.length &&
      Buffer.byteLength(JSON.stringify([...steps, row])) > limits.stepBytes
    ) {
      more = true;
      nextStepCursor = stepIndex;
      break;
    }
    steps.push(row);
  }
  return {
    flow: {
      coverage: flow.coverage,
      ...(flow.eventCoverage?.length
        ? {
            events: flow.eventCoverage
              .slice(0, limits.steps)
              .map(({ artifact: _artifact, ...entry }: RawEventEntry) => entry),
          }
        : {}),
      ...(sources.length ? { sources } : {}),
      ...(flow.webmcpTools?.length ? { webmcpTools: flow.webmcpTools } : {}),
      ...(flow.downloadedFiles?.length
        ? {
            downloadedFiles: flow.downloadedFiles.map(row => ({
              ...row,
              ...(typeof row.file === 'string'
                ? { file: capturePath(row.file, workspace) }
                : {}),
            })),
          }
        : {}),
      requestedSteps: flow.requestedSteps,
      completedSteps: flow.completedSteps,
      ...(flow.failedOptionalSteps?.length
        ? {
            failedOptionalSteps:
              Buffer.byteLength(JSON.stringify(flow.failedOptionalSteps)) <=
              limits.cdpBytes
                ? flow.failedOptionalSteps
                : { next: readNext(file, 'json', 8000) },
          }
        : {}),
      ...(flow.failure
        ? {
            failure:
              Buffer.byteLength(JSON.stringify(flow.failure)) <= limits.cdpBytes
                ? flow.failure
                : { next: readNext(file, 'json', 8000) },
          }
        : {}),
      steps,
    },
    next: {
      ...(more
        ? {
            steps: pageQuery(
              file,
              '/steps',
              nextStepCursor,
              limits.continuationRows
            ),
          }
        : {}),
      ...((flow.eventCoverage?.length ?? 0) > limits.steps
        ? {
            events: pageQuery(
              file,
              '/eventCoverage',
              limits.steps,
              limits.steps
            ),
          }
        : {}),
    },
  };
}
