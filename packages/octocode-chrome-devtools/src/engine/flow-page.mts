import { capturePath } from './capture-path.mjs';
import { chromeOutputLimits as limits } from './chrome-contract.mjs';
import { createHash } from 'node:crypto';
import { readFileSync } from 'node:fs';
import { execFile } from 'node:child_process';
import { resolve } from 'node:path';
import { promisify } from 'node:util';

const execute = promisify(execFile);
const parse = (text: string) =>
  JSON.parse(text, (_key, value, context) =>
    typeof value === 'number' && context?.source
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
const argumentsFor = (input: any) =>
  Object.entries(input).flatMap(([key, value]) => [`--${key}`, String(value)]);
/** Integer lexemes beyond the safe range travel as integer strings: the typed `where` contract's exact form. */
const exactPredicates = (text: string) =>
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
  args: string[],
  tool: string,
  workspace: string
) => {
  const query: any = {};
  for (let i = 0; i < args.length; i += 2) {
    const key = args[i].slice(2),
      value = args[i + 1];
    query[key] = ['cursor', 'limit', 'offset', 'length'].includes(key)
      ? Number(value)
      : key === 'where'
        ? exactPredicates(value)
        : key === 'select'
          ? JSON.parse(value)
          : value;
  }
  if (query.file) query.file = capturePath(query.file, workspace);
  if (
    tool === 'artifact' &&
    query.offset === undefined &&
    query.length === undefined
  )
    query.length = 8000;
  return { tool: 'query', query };
};

// Read pages through the existing evidence engine: one index and one pagination contract.
export async function flowPage(
  file: string,
  readNext: (file: string, format?: string, length?: number) => any,
  queryScript: string,
  workspace = process.cwd()
) {
  const pageQuery = (
    file: string,
    pointer = '',
    cursor = 0,
    limit: number = limits.extractionRows
  ) => query(file, pointer, cursor, limit, workspace);
  const flow = JSON.parse(readFileSync(file, 'utf8'));
  if (!Array.isArray(flow.steps)) throw Error('Browser result needs steps');
  const steps: any[] = [];
  const sources: any[] = [];
  const sourceKeys: string[] = [];
  /** The last URL a step reached on each target: selection URLs go stale after a navigation. */
  const lastUrl = new Map<unknown, string>();
  // True when the page stops before the last step: the rest sits behind next.steps.
  let more = false;
  for (const source of flow.steps) {
    if (steps.length >= limits.steps) {
      more = true;
      break;
    }
    // Completed input operations need acknowledgement, not an echoed event/target record.
    if (
      source.status === 'complete' &&
      !source.condition &&
      ['act', 'wait', 'waitEvent', 'listen'].includes(source.op)
    )
      continue;
    const { artifact, startedAt, finishedAt, source: origin, ...row } = source;
    if (origin) {
      // One source per page: the URL a step reached, else the last one reached on its target, else
      // the selection URL. The saved result keeps every raw field.
      const { capturedAt, selectedUrl, frameId, title, ...location } = origin;
      const scopeKey = `${String(row.targetId ?? '')}\0${String(frameId ?? '')}\0${String(row.sessionId ?? '')}`;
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
      row.status === 'complete' &&
      ['extract', 'cdp', 'protocol'].includes(row.op)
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
          const page = parse(result.stdout);
          delete page.index;
          delete page.indexReused;
          if (page.next?.continue)
            page.next = readerRoute(
              page.next.continue.args.slice(1),
              'query',
              workspace
            );
          if (page.next) page.next.query.limit = limits.continuationRows;
          for (const item of page.rows)
            if (item.next?.continue)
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
        const text = readFileSync(artifact, 'utf8');
        row.data =
          Buffer.byteLength(text) <= limits.cdpBytes
            ? parse(text)
            : { next: readNext(artifact, 'json', 1000) };
        if (row.data && !Object.keys(row.data).length) delete row.data;
      }
    } else if (
      artifact &&
      (row.status !== 'complete' || !['act', 'wait', 'goto'].includes(row.op))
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
              .map(({ artifact, ...entry }: any) => entry),
          }
        : {}),
      ...(sources.length ? { sources } : {}),
      requestedSteps: flow.requestedSteps,
      completedSteps: flow.completedSteps,
      ...(flow.failedOptionalSteps?.length
        ? {
            failedOptionalSteps:
              Buffer.byteLength(JSON.stringify(flow.failedOptionalSteps)) <=
              limits.cdpBytes
                ? flow.failedOptionalSteps
                : { next: readNext(file, 'json', 1000) },
          }
        : {}),
      ...(flow.failure
        ? {
            failure:
              Buffer.byteLength(JSON.stringify(flow.failure)) <= limits.cdpBytes
                ? flow.failure
                : { next: readNext(file, 'json', 1000) },
          }
        : {}),
      steps,
    },
    next: {
      ...(more ? { steps: pageQuery(file, '/steps', 0, limits.steps) } : {}),
      ...(flow.eventCoverage?.length > limits.steps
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
