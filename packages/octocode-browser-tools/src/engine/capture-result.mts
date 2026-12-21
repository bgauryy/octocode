import { capturePath } from './capture-path.mjs';
import {
  createReadStream,
  existsSync,
  readFileSync,
  realpathSync,
  statSync,
  writeFileSync,
} from 'node:fs';
import { dirname, isAbsolute, join, relative } from 'node:path';
import { fileURLToPath } from 'node:url';
import { helpers } from './cli-catalog.mjs';
import { flowPage, readerRoute } from './flow-page.mjs';
import { SCRIPT_RESULT_NAME } from './script-result.mjs';

// A snapshot page at most this large rides in the reply; larger pages stay behind `next`.
export const INLINE_SNAPSHOT_BYTES = 6000;

// Plain output at most this large rides in the reply whole; discovery producers page whole rows to this budget.
export const INLINE_STDOUT_BYTES = 3000;

// JSON reader pages fit this existing public envelope limit, including their continuations.
export const INLINE_JSON_BYTES = 16000;

// A saved script value is read in pages of this many bytes: escaping can double JSON text inside a
// reply, so a page plus its envelope stays within INLINE_JSON_BYTES and rides inline.
export const RESULT_PAGE_BYTES = (INLINE_JSON_BYTES - 4000) / 2;

export type ExitStatus = {
  exitCode: number;
  signal?: NodeJS.Signals | null;
  timedOut?: boolean;
  cancelled?: boolean;
  outcomeUncertain?: boolean;
};
export type CapturedOutput = { file: string; bytes: number };
export type ContinuationCall = {
  tool: string;
  query: Record<string, unknown>;
};
// Evidence shaping belongs to the engine package, shared by its CLI/MCP adapter.
export const readNext = (
  file: string,
  format = 'text',
  length = 1000,
  workspace = process.cwd()
): ContinuationCall => ({
  tool: 'query',
  query: { file: capturePath(file, workspace), format, length },
});
const readerTools = new Map(
  Object.entries(helpers).map(([name, [file]]) => [
    file.split('/').at(-1),
    name,
  ])
);
const isPlainRecord = (value: unknown): value is Record<string, unknown> =>
  Boolean(value) &&
  typeof value === 'object' &&
  !Array.isArray(value) &&
  !JSON.isRawJSON(value);
function route(next: unknown, workspace: string): unknown {
  if (!isPlainRecord(next)) return next;
  const call = isPlainRecord(next.continue) ? next.continue : undefined;
  if (!call || call.command !== process.execPath) return next;
  const args = Array.isArray(call.args)
    ? call.args.filter((item): item is string => typeof item === 'string')
    : undefined;
  const file = args?.[0],
    tool = file ? readerTools.get(file.split(/[\\/]/).at(-1)) : undefined;
  if (!tool || !args) return next;
  return ['query', 'artifact'].includes(tool)
    ? readerRoute(args.slice(1), tool, workspace)
    : { tool, query: { args: args.slice(1) } };
}
function readerPage(
  data: unknown,
  command: string,
  workspace: string
): unknown {
  if (!isPlainRecord(data)) return data;
  const page: Record<string, unknown> = { ...data };
  if (data.next) page.next = route(data.next, workspace);
  if (Array.isArray(data.rows))
    page.rows = data.rows.map((row: unknown) =>
      isPlainRecord(row) && row.oversized && row.next
        ? { ...row, next: route(row.next, workspace) }
        : row
    );
  if (command === 'query') {
    delete page.index;
    delete page.indexReused;
  }
  return page;
}
// Success replies carry at most this many whole warning lines within INLINE_STDOUT_BYTES;
// the rest sit behind next.findings.
export const REPLY_WARNINGS = 5;
// Success replies list at most this many artifact files; the rest sit behind next.artifacts.
export const REPLY_FILES = 8;
// A check reply carries its recipe's [METRIC] lines: at most this many lines and bytes;
// findings have their own ordered warning/continuation channel.
export const REPLY_SUMMARY_LINES = 12;
export const REPLY_SUMMARY_BYTES = 1500;
/**
 * The few [NOTE] lines that carry a next step the agent must see: they ride in the reply `warnings`
 * (a connection-bound override, a domain without getters, the protocol index hint, a tab the call
 * opened and kept open).
 */
const REPLY_NOTE =
  /^\[NOTE\] (?:\S+ applies only to this connection|\S+ has no parameterless getters|use member:'\*'|WebMCP tools on page|new tab \S+ kept open)/;
type Artifact = { label: string; path: string };
/**
 * The path of an [ARTIFACT] line. A recipe may append prose (`<path> (note)`): when the whole text is
 * no file but a prefix before a ` (` is, that prefix is the path and the note stays out of `files`.
 */
export function artifactPath(text: string) {
  if (existsSync(text)) return text;
  for (let at = text.indexOf(' ('); at > 0; at = text.indexOf(' (', at + 1)) {
    const prefix = text.slice(0, at);
    if (existsSync(prefix)) return prefix;
  }
  return text;
}
/** A path relative to the workspace (the agent's cwd); absolute only when it lies outside it. */
export function workspacePath(file: string, workspace: string) {
  let path: string;
  try {
    path = capturePath(file, workspace);
  } catch {
    path = relative(workspace, file) || '.';
  }
  return path.startsWith('..') || isAbsolute(path) ? file : path;
}
/** Copies a reply value with every string that starts inside the workspace made workspace-relative. */
function relativeValues(value: unknown, roots: string[]): unknown {
  if (typeof value === 'string') {
    for (const root of roots) {
      if (value === root) return '.';
      if (value.startsWith(`${root}/`)) return value.slice(root.length + 1);
    }
    return value;
  }
  if (!value || typeof value !== 'object' || JSON.isRawJSON(value))
    return value;
  if (Array.isArray(value))
    return value.map(item => relativeValues(item, roots));
  return Object.fromEntries(
    Object.entries(value).map(([key, item]) => [
      key,
      relativeValues(item, roots),
    ])
  );
}
// The sandbox banner, Node warnings and the runner's tab/port line open every engine stderr; they are not diagnostics.
const BANNER =
  /sandboxed \(node |ExperimentalWarning|--trace-warnings|^\[CDP_SANDBOX\]|^\[CDP_RUNNER\] Using /;
/** The stderr file when the call wrote a line beyond the banner, else nothing. */
const diagnostics = (stderr: CapturedOutput) =>
  stderr.bytes &&
  readFileSync(stderr.file, 'utf8')
    .split('\n')
    .some(line => line.trim() && !BANNER.test(line.trim()))
    ? stderr.file
    : undefined;
// Plan bookkeeping (plan, step stream, result) stays behind `evidence` and `flow`.
const isBookkeeping = (row: Artifact) =>
  /(^|[\\/])browser-(result\.json|plan\.json|steps\.jsonl)$/.test(row.path);
const UNTRUSTED_CONTENT_OPS = new Set([
  'snapshot',
  'extract',
  'evaluate',
  'webmcp',
]);
const UNTRUSTED_MARKER_COMMANDS = new Set(['script']);
/** The status a host engine (open, cleanup, proxy, firefox, safari) prints with a refusal or failure. */
export const ENGINE_REFUSAL_STATUS = 'ERROR';
/** A host engine's JSON reply that reports a refusal or failure. */
export const isEngineRefusal = (data: unknown) =>
  isPlainRecord(data) && data.status === ENGINE_REFUSAL_STATUS;

function flowHasUntrustedSteps(flow: unknown): boolean {
  if (!isPlainRecord(flow) || !Array.isArray(flow.steps)) return false;
  return flow.steps.some(
    step =>
      isPlainRecord(step) &&
      typeof step.op === 'string' &&
      UNTRUSTED_CONTENT_OPS.has(step.op)
  );
}

/**
 * The compact success reply: `ok` and the useful content flattened (`data`, `snapshot`, `flow`,
 * `stdout` when it is the answer), then `files` (artifacts to read next), `evidence` (the saved
 * capture manifest), `warnings`, `stderr` (path) and `next` (only continuations that read more).
 */
function successReply(
  parts: {
    data?: unknown;
    snapshot?: string;
    summary?: { lines: string[]; truncated: boolean };
    flow?: unknown;
    downloadedFiles?: unknown[];
    stdout?: string;
    artifacts: Artifact[];
    findings: string[];
    manifest?: string;
    stderr?: string;
    next?: Record<string, ContinuationCall | undefined>;
    untrustedContent?: boolean;
  },
  workspace: string
): CaptureEnvelope {
  const rel = (file: string) => workspacePath(file, workspace);
  let real = workspace;
  try {
    real = realpathSync(workspace);
  } catch {
    // A workspace that cannot be resolved keeps its given path as the only root.
  }
  const roots = [...new Set([real, workspace])];
  const reply: CaptureEnvelope = { ok: true };
  if (
    parts.untrustedContent ||
    Boolean(parts.snapshot) ||
    flowHasUntrustedSteps(parts.flow)
  ) {
    reply.untrustedContent = true;
  }
  if (parts.data !== undefined) reply.data = relativeValues(parts.data, roots);
  if (parts.snapshot) reply.snapshot = parts.snapshot;
  if (parts.summary?.lines.length) {
    reply.summary = parts.summary.lines;
    if (parts.summary.truncated) reply.summaryTruncated = true;
  }
  if (parts.flow)
    reply.flow = relativeValues(parts.flow, roots) as Record<string, unknown>;
  if (parts.downloadedFiles?.length)
    reply.downloadedFiles = relativeValues(
      parts.downloadedFiles,
      roots
    ) as Record<string, unknown>[];
  const next: Record<string, ContinuationCall | undefined> = { ...parts.next };
  const listed: Artifact[] = [];
  let at = 0;
  for (; at < parts.artifacts.length && listed.length < REPLY_FILES; at++) {
    const row = parts.artifacts[at];
    if (isBookkeeping(row)) continue;
    const entry = { label: row.label, path: rel(row.path) };
    if (Buffer.byteLength(JSON.stringify([...listed, entry])) > 4000) break;
    listed.push(entry);
  }
  // Always plain paths: the file name says what it is, and one shape is one parser.
  if (listed.length) reply.files = listed.map(row => row.path);
  if (parts.manifest && at < parts.artifacts.length)
    next.artifacts = {
      tool: 'query',
      query: {
        file: rel(parts.manifest),
        pointer: '/artifacts',
        cursor: at,
        limit: 8,
      },
    };
  if (parts.manifest && (listed.length || parts.flow || parts.findings.length))
    reply.evidence = rel(parts.manifest);
  // Preserve occurrences, including repeated equal lines, in one evidence channel.
  const warned = parts.findings;
  if (warned.length) {
    const warnings: string[] = [];
    for (const line of warned) {
      if (warnings.length >= REPLY_WARNINGS) break;
      if (
        Buffer.byteLength(JSON.stringify([...warnings, line])) >
        INLINE_STDOUT_BYTES
      )
        break;
      warnings.push(line);
    }
    if (warnings.length) reply.warnings = warnings;
    const omitted = warned[warnings.length];
    if (omitted !== undefined) {
      const encodedBytes = Buffer.byteLength(JSON.stringify([omitted]));
      if (encodedBytes > INLINE_STDOUT_BYTES)
        reply.warningsOversized = {
          encodedBytes,
          limitBytes: INLINE_STDOUT_BYTES,
        };
    }
    if (parts.manifest && warned.length > warnings.length)
      next.findings = {
        tool: 'query',
        query: {
          file: rel(parts.manifest),
          pointer: '/findings',
          cursor: warnings.length,
          limit: 8,
        },
      };
  }
  if (
    parts.stdout !== undefined &&
    parts.data === undefined &&
    !parts.snapshot &&
    !listed.length
  )
    reply.stdout = parts.stdout;
  if (parts.stderr) reply.stderr = rel(parts.stderr);
  const seen = new Set<string>();
  for (const [key, call] of Object.entries(next)) {
    const text = JSON.stringify(call);
    if (seen.has(text)) delete next[key];
    else seen.add(text);
  }
  if (Object.keys(next).length) reply.next = next;
  return reply;
}

/** The exact public reader envelope; producers use it to size whole pages before emitting them. */
export function readerReply(
  data: unknown,
  command: string,
  workspace = process.cwd(),
  stderr?: string
) {
  return successReply(
    {
      data: readerPage(data, command, workspace),
      artifacts: [],
      findings: [],
      stderr,
      untrustedContent: UNTRUSTED_CONTENT_OPS.has(command),
    },
    workspace
  );
}
/** The first selected status lines within the reply ceilings; whole lines only. */
export function replySummary(all: string[]) {
  const lines: string[] = [];
  let bytes = 0;
  for (const line of all) {
    bytes += Buffer.byteLength(line);
    if (lines.length >= REPLY_SUMMARY_LINES || bytes > REPLY_SUMMARY_BYTES)
      break;
    lines.push(line);
  }
  return { lines, truncated: lines.length < all.length };
}
export type CaptureEnvelope = Partial<ExitStatus> & {
  ok: boolean;
  untrustedContent?: true;
  data?: unknown;
  snapshot?: string;
  summary?: string[];
  summaryTruncated?: boolean;
  flow?: Record<string, unknown>;
  downloadedFiles?: Record<string, unknown>[];
  files?: string[];
  evidence?: string;
  warnings?: string[];
  warningsOversized?: { encodedBytes: number; limitBytes: number };
  stdout?: string;
  stderr?: string;
  /** `script`: run(cdp)'s JSON value when the reply stays within INLINE_JSON_BYTES. */
  result?: unknown;
  /** `script`: the saved value's size when it is read through `next.read` instead. */
  resultBytes?: number;
  error?: string;
  logs?: { stdout: string; stderr?: string };
  capture?: { file: string; artifacts: number; findings: number };
  next?: Record<string, ContinuationCall | undefined>;
};

/** JSON numbers keep their source text when a JS number would change them. */
const parseExact = (text: string) =>
  JSON.parse(text, (_key, value, context) =>
    typeof value === 'number' &&
    context?.source &&
    String(value) !== context.source
      ? JSON.rawJSON(context.source)
      : value
  );

/**
 * A successful `script` reply plus run(cdp)'s value, from the file the adapter named in this
 * capture folder: inline as `result` when the reply stays within INLINE_JSON_BYTES, else
 * `resultBytes` and a `next.read` call whose pages rebuild the whole value. The value is page
 * data the script read, so the reply is marked untrusted.
 */
function withScriptResult(
  reply: CaptureEnvelope,
  directory: string,
  workspace: string
): CaptureEnvelope {
  const file = join(directory, SCRIPT_RESULT_NAME);
  if (!existsSync(file)) return reply;
  const bytes = statSync(file).size;
  const { ok, untrustedContent: _untrusted, ...rest } = reply;
  if (bytes <= INLINE_JSON_BYTES) {
    const inline: CaptureEnvelope = {
      ok,
      untrustedContent: true,
      result: parseExact(readFileSync(file, 'utf8')),
      ...rest,
    };
    if (Buffer.byteLength(JSON.stringify(inline)) <= INLINE_JSON_BYTES)
      return inline;
  }
  return {
    ok,
    untrustedContent: true,
    resultBytes: bytes,
    ...rest,
    next: {
      ...rest.next,
      read: readNext(file, 'json', RESULT_PAGE_BYTES, workspace),
    },
  };
}

async function* readLfLines(filePath: string): AsyncGenerator<string> {
  let remainder = '';
  for await (const chunk of createReadStream(filePath, { encoding: 'utf8' })) {
    const combined = remainder + chunk;
    const parts = combined.split('\n');
    remainder = parts.pop() ?? '';
    for (const part of parts) {
      yield part.endsWith('\r') ? part.slice(0, -1) : part;
    }
  }
  if (remainder.length > 0) {
    yield remainder.endsWith('\r') ? remainder.slice(0, -1) : remainder;
  }
}

export async function captureResult(
  status: ExitStatus,
  outputs: Record<'stdout' | 'stderr', CapturedOutput>,
  directory: string,
  command: string,
  engineDirectory = dirname(fileURLToPath(import.meta.url)),
  workspace = process.cwd()
): Promise<CaptureEnvelope> {
  const read = (file: string, format = 'text', length = 1000) =>
    readNext(file, format, length, workspace);
  const result: CaptureEnvelope = {
    ok: status.exitCode === 0,
    ...status,
  };
  const stdout = outputs.stdout,
    stderr = outputs.stderr;
  const parseHostMarkers = !UNTRUSTED_MARKER_COMMANDS.has(command);
  const untrustedCommand = UNTRUSTED_CONTENT_OPS.has(command);
  const artifacts: { label: string; path: string }[] = [],
    seen = new Set<string>(),
    findings: string[] = [],
    pageLines: string[] = [],
    metricLines: string[] = [];
  for await (const line of readLfLines(stdout.file)) {
    if (!parseHostMarkers) continue;
    if (line.startsWith('[WARM_TAB] ')) continue;
    const match = line.match(/^\[ARTIFACT\] (.+?) ((?:\/|[A-Za-z]:[\\/]).+)$/);
    if (match) {
      const path = artifactPath(match[2]);
      const key = `${match[1]}\0${path}`;
      if (!seen.has(key)) {
        seen.add(key);
        artifacts.push({ label: match[1], path });
      }
    }
    if (
      /^\[(FINDING|WARNING|ERROR|HEALED)\]/.test(line) ||
      REPLY_NOTE.test(line)
    )
      findings.push(line);
    if (line.startsWith('[METRIC]')) metricLines.push(line);
    // A plan may snapshot more than once: the last page is the one the agent acts on.
    if (line.startsWith('[PAGE] "')) pageLines.length = 0;
    if (/^\[(PAGE|SNAPSHOT|WEBMCP)\]|^\[METRIC\] SNAPSHOT /.test(line))
      pageLines.push(line);
  }
  // JSON-returning commands/readers carry their complete page directly, avoiding
  // an escaped JSON string nested in the transport envelope.
  if (!artifacts.length && stdout.bytes <= INLINE_JSON_BYTES) {
    const text = readFileSync(stdout.file, 'utf8');
    let data;
    try {
      data = parseExact(text);
    } catch (error) {
      if (!(error instanceof SyntaxError)) throw error;
    }
    if (data !== undefined) {
      // A host engine's refusal is a failure whatever its exit status; page output cannot claim one.
      if (parseHostMarkers && !untrustedCommand && isEngineRefusal(data))
        result.ok = false;
      const reply = result.ok
        ? readerReply(data, command, workspace, diagnostics(stderr))
        : { ...result, data: readerPage(data, command, workspace) };
      if (Buffer.byteLength(JSON.stringify(reply)) <= INLINE_JSON_BYTES) {
        // A success keeps benign diagnostics in a stderr file; a failure's stderr is its reason.
        if (result.ok)
          return command === 'script'
            ? withScriptResult(reply, directory, workspace)
            : reply;
        Object.assign(result, reply);
        if (!stderr.bytes) return result;
      }
    }
  }
  const logs = {
    stdout: stdout.file,
    ...(stderr.bytes ? { stderr: stderr.file } : {}),
  };
  const manifest = { ...result, artifacts, findings, logs };
  const file = join(directory, 'capture.json');
  writeFileSync(file, JSON.stringify(manifest, null, 2), {
    mode: 0o600,
    flag: 'wx',
  });
  result.capture = {
    file,
    artifacts: artifacts.length,
    findings: findings.length,
  };
  result.next = { capture: read(file, 'json', 2000) };
  // A complete, small snapshot page is the answer itself: inline its refs so acting on a
  // control costs no further read. A paged or large one keeps the continuation below.
  const snapshot = pageLines.join('\n');
  const inlineSnapshot =
    (command === 'snapshot' || command === 'run') &&
    /refs=\d+ showing=\S+ page=(\d+)\/\1 /.test(snapshot) &&
    Buffer.byteLength(snapshot) <= INLINE_SNAPSHOT_BYTES
      ? snapshot
      : undefined;
  const flow = artifacts.find(row => row.path.endsWith('/browser-result.json'));
  // Every plan result (run, step, cdp, protocol Domain.member) carries its flow page.
  if (flow) {
    const page = await flowPage(
      flow.path,
      read,
      join(engineDirectory, 'evidence-query.mjs'),
      workspace
    );
    Object.assign(result, { flow: page.flow });
    if (
      flowHasUntrustedSteps(page.flow) ||
      Boolean(inlineSnapshot) ||
      untrustedCommand
    ) {
      result.untrustedContent = true;
    }
    if (result.ok)
      return successReply(
        {
          flow: page.flow,
          downloadedFiles: (page.flow as { downloadedFiles?: unknown[] })
            .downloadedFiles,
          snapshot: inlineSnapshot,
          summary:
            !inlineSnapshot && metricLines.length
              ? replySummary(metricLines)
              : undefined,
          artifacts,
          findings,
          manifest: file,
          stderr: diagnostics(stderr),
          next: page.next,
          untrustedContent: result.untrustedContent,
        },
        workspace
      );
    Object.assign(result.next, page.next);
    if (findings.length)
      result.next.findings = {
        tool: 'query',
        query: {
          file: workspacePath(file, workspace),
          pointer: '/findings',
          limit: 8,
        },
      };
    // stderr is preserved in logs and the full manifest; avoid repeating its path.
    return result;
  }
  if (inlineSnapshot) result.snapshot = inlineSnapshot;
  if (inlineSnapshot || untrustedCommand) result.untrustedContent = true;
  if (result.ok) {
    const small = !artifacts.length && stdout.bytes <= INLINE_STDOUT_BYTES;
    const summary = command === 'check' ? replySummary(metricLines) : undefined;
    const reply = successReply(
      {
        snapshot: result.snapshot,
        summary,
        stdout: small ? readFileSync(stdout.file, 'utf8') : undefined,
        artifacts,
        findings,
        manifest: file,
        stderr: diagnostics(stderr),
        next:
          (!artifacts.length && !small) || summary?.truncated
            ? { stdout: read(stdout.file) }
            : undefined,
        untrustedContent: result.untrustedContent,
      },
      workspace
    );
    return command === 'script'
      ? withScriptResult(reply, directory, workspace)
      : reply;
  }
  if (artifacts.length) {
    result.next.artifacts = {
      tool: 'query',
      query: {
        file: workspacePath(file, workspace),
        pointer: '/artifacts',
        limit: 8,
      },
    };
  } else if (stdout.bytes <= INLINE_STDOUT_BYTES)
    // A short whole output (a script's printed result) is the answer: no read call needed.
    result.stdout = readFileSync(stdout.file, 'utf8');
  else result.next.stdout = read(stdout.file);
  if (findings.length)
    result.next.findings = {
      tool: 'query',
      query: {
        file: workspacePath(file, workspace),
        pointer: '/findings',
        limit: 8,
      },
    };
  // The recipe's own findings (with their codes) name the cause when stderr only has a banner.
  if (findings.length) result.summary = replySummary(findings).lines;
  result.logs = logs;
  if (stderr.bytes > 2000) result.next.stderr = read(stderr.file);
  // A failure's stderr is its reason; a success's stderr is diagnostics kept in logs.
  if (!result.ok && stderr.bytes && stderr.bytes <= 2000)
    result.error = readFileSync(stderr.file, 'utf8');
  if (Buffer.byteLength(JSON.stringify(result)) > INLINE_JSON_BYTES)
    delete result.data;
  return result;
}
