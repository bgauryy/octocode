// The package's MCP server over stdio, in two modes from one implementation:
// - `mcp` (octocode-graph mcp): the saved-graph tools (build_graph, query_graph, refresh_graph, diff_graph,
//   check_graph, link_graph); the engine's graphBuild and graphQuery stay CLI commands (`octocode-graph graphBuild`);
// - `channel` (octocode-graph channel): the same, plus the live viewer as a Claude Code channel (research preview):
//   open_graph, reply and the wiki tools, each viewer chat message pushed as a `notifications/claude/channel` event.
// Zero dependencies: newline-delimited JSON-RPC 2.0; stdout carries only JSON-RPC, every log goes to stderr.
// Channel contract: https://code.claude.com/docs/en/channels-reference.md
import { createInterface } from 'node:readline';
import { statSync } from 'node:fs';
import { join, resolve } from 'node:path';
import { defaults } from './pipeline.ts';
import { lspMode, lspModes } from './lib/run-options.ts';
import {
  formatResult,
  runQuery,
  type QueryData,
  type QueryResult,
} from './query-api.ts';
import {
  dataLoader,
  fieldsOf,
  isRecord,
  type WikiAnswer,
} from './serve-answers.ts';
import {
  openBrowser,
  startServer,
  type ChatSelection,
  type ChatTransport,
  type ViewerServer,
} from './serve.ts';
import { errorMessage } from './lib.ts';
import { packageVersion } from './invocation.ts';
import {
  buildGraph,
  openGraph as openSaved,
  previousGraph,
  refreshGraph as refreshSaved,
} from './api.ts';
import { formatDiff } from './diff.ts';
import { runDiff } from './diff-delivery.ts';
import { pageToolAnswer } from './tool-answer-delivery.ts';
import {
  FORMATS as CHECK_FORMATS,
  runPagedCheck,
  type CheckFormat,
} from './check.ts';
import {
  LinkRefused,
  proposeLink,
  readProposed,
  removeLink,
  reviewLink,
} from './links-proposed.ts';
import { editedSince, resultDir as savedDir, withStaleness } from './query.ts';
import { nearest } from './query-forgiving.ts';
import { withProvider } from './search-provider.ts';
import { lintWiki, pageOf, readPage } from './wiki.ts';

/** A JSON-RPC 2.0 request: a method and an id (echoed back as the client sent it). */
interface JsonRpcRequest {
  id: unknown;
  method: string;
  params?: unknown;
}

interface JsonRpcError {
  code: number;
  message: string;
}

/** What this server writes: a response (result or error) to a request, or a notification. */
type JsonRpcMessage =
  | { id: unknown; result: unknown }
  | { id: unknown; error: JsonRpcError }
  | { method: string; params: unknown };

/** A JSON-RPC method handler; `params` are the request's (none: an empty object). */
type MethodHandler = (params: Record<string, unknown>) => unknown;

/** The JSON Schema of one tool argument. */
interface ArgumentSchema {
  type: 'string' | 'boolean' | 'array' | 'object' | 'integer';
  description?: string;
  enum?: readonly string[];
  items?: { type: 'string' };
  minimum?: number;
  maximum?: number;
}

/** One MCP tool as tools/list describes it. */
interface ToolDefinition {
  name: string;
  description: string;
  inputSchema: InputSchema;
}

/** A tool's arguments: only the listed properties are accepted. */
interface InputSchema {
  type: 'object';
  properties: Record<string, ArgumentSchema>;
  required?: string[];
  additionalProperties: false;
}

/** A tools/call result: text content, flagged when the tool failed. */
interface ToolResult {
  content: { type: 'text'; text: string }[];
  isError?: boolean;
}

/** A tools/call's arguments (none: an empty object); each tool checks the ones it reads. */
type ToolArgs = Record<string, unknown>;
/** What a tool returns: a finished result, or a value sent as text (a string verbatim, anything else as JSON). */
type ToolReturn = ToolResult | string | Record<string, unknown>;
type ToolCall = (args: ToolArgs) => Promise<ToolReturn>;

/** An open viewer: `n` numbers its chat ids, `key` is the repository root or the replayed result directory. */
interface Viewer {
  n: number;
  key: string;
  server: ViewerServer;
}

// Claude Code does not register a channel that negotiates MCP revision 2026-07-28 (it cannot carry channel
// messages), so this server answers with an earlier revision: the client's own when it is one of these.
const PROTOCOLS = ['2025-06-18', '2025-03-26', '2024-11-05'];
const SOURCE = 'graph-view';

const CORE_FORMS =
  'search <text> [--files|--symbols] · about <file|symbol> · callers|callees <file#symbol|name> · impact <file...> [depth N] · path <a> <b> [--hops] · cycle [<file>] (run query "help" for all 21 forms & flags)';

const SAVED_INSTRUCTIONS =
  'Build a graph once with build_graph, then ask query_graph with its result directory: start with search <name> and about <file|symbol>; every row cites path:line and the answer names the next Octocode call. After edits, query_graph with refresh: true answers from a refreshed graph; refresh_graph, then diff_graph, shows what changed. Use check_graph (since a base rev) for dependency-rule violations; lsp: off skips call-target confirmation (check coverage). link_graph records a link the graph cannot find, with quoted evidence.';
const INSTRUCTIONS = [
  `Viewer messages arrive as <channel source="${SOURCE}" chat_id="...">text</channel>. A selection can include a repository-relative file, line and metrics.`,
  'Send the answer with reply using that chat_id. Include nodes to highlight relevant files, or use path:line for a source link.',
  'Use query_graph for structural questions. Check source or LSP when the answer depends on an uncertain binding.',
  'wiki_read provides community context. Use wiki_promote to save a reply when requested, and refresh_graph when the viewer needs to reflect edits.',
].join(' ');

// Each field is defined once; the tools compose them.
const FIELD = {
  source: {
    type: 'string',
    description:
      'Source file or directory to graph (absolute, or relative to the session working directory).',
  },
  lsp: {
    type: 'string',
    enum: lspModes,
    description:
      'Confirm calls with the language server: smart (default) in hub files, across chunks and for unresolved receivers; all for every function; off skips language-server confirmation while retaining syntax calls.',
  },
  whole: {
    type: 'boolean',
    description:
      'One export partition instead of package groups; both use one repository binding snapshot unless the native scope is refused.',
  },
  result: {
    type: 'string',
    description:
      'A saved result directory, or a project directory: its newest saved graph under .octocode/octocode-graph, else the newest the per-user graph registry lists for it (a build with an output directory elsewhere).',
  },
  viewer: {
    type: 'string',
    description:
      'Which open viewer (its repository path or result directory); default: the most recently used.',
  },
  format: {
    type: 'string',
    enum: ['text', 'json'],
    description: 'text (default): the readable answer; json: every field.',
  },
  slug: { type: 'string', description: 'Wiki page slug.' },
  chat_id: {
    type: 'string',
    description: 'The chat_id attribute of the <channel> message.',
  },
  tokens: {
    type: 'integer',
    minimum: 1,
    maximum: Number.MAX_SAFE_INTEGER,
    description:
      'Estimated JSON delivery budget (characters divided by four); default 4096. Whole oversized evidence is disclosed. Follow next.tool with next.arguments unchanged.',
  },
  cursor: {
    type: 'string',
    description:
      'Opaque continuation from next.arguments. Replays the retained answer; keep the other arguments unchanged. Start without a cursor for a new answer.',
  },
} satisfies Record<string, ArgumentSchema>;

const object = (
  properties: Record<string, ArgumentSchema>,
  required: string[] = []
): InputSchema => ({
  type: 'object',
  properties,
  ...(required.length && { required }),
  additionalProperties: false,
});

const TOOLS_ALL: ToolDefinition[] = [
  {
    name: 'build_graph',
    description:
      'Build the stitched code graph of a file or directory, without a viewer. Returns the result directory with file, import and call counts and the LSP state: the result for query_graph, refresh_graph and diff_graph.',
    inputSchema: object(
      { path: FIELD.source, lsp: FIELD.lsp, whole: FIELD.whole },
      ['path']
    ),
  },
  {
    name: 'query_graph',
    description:
      'Answer a structural question from a saved graph: callers, impact, dependency paths, cycles, rankings, critical code. Start with `search <name>`, then `about <file|symbol>`. Answers page whole evidence under an approximate token budget (--tokens N); follow next.query unchanged until absent. Source evidence cites path:line; aggregates are graph measurements; readAs explains interpreted words, freshness and coverage describe gaps, and next.read/confirm lead to source or LSP. With path instead of result, the open viewer answers and highlights the rows.',
    inputSchema: object(
      {
        query: {
          type: 'string',
          description: `One query in words; natural phrasing and typos are read as the nearest form. Core forms: ${CORE_FORMS}`,
        },
        result: FIELD.result,
        path: FIELD.viewer,
        format: FIELD.format,
        refresh: {
          type: 'boolean',
          description:
            'true: check the current source inventory and native snapshot identities, refresh changed chunks (as refresh_graph), then answer. Detects additions, deletions, preserved-timestamp edits and resolver-input changes; unchanged chunks are reused.',
        },
      },
      ['query']
    ),
  },
  {
    name: 'refresh_graph',
    description:
      'Update a graph after edits: rebuilds the changed semantic snapshot, reusing native parsed facts, then checks and measures the graph again. Returns the time and the rebuilt chunks; the replaced graph stays for diff_graph. An open viewer updates in place.',
    inputSchema: object({ result: FIELD.result, path: FIELD.viewer }),
  },
  {
    name: 'diff_graph',
    description:
      'Compare two saved snapshots, such as a PR merge-base and head. Returns snapshot identities, coverage limits, declaration and call changes with witnesses, import semantics and architectural review findings. With result alone: compare its previous refresh to now. Large answers page; call next.tool with next.arguments unchanged until no next remains. Saved structural data cannot establish body-only source changes.',
    inputSchema: object({
      result: FIELD.result,
      before: {
        ...FIELD.result,
        description: 'The older saved graph, with after.',
      },
      after: {
        ...FIELD.result,
        description: 'The newer saved graph; default: result.',
      },
      format: FIELD.format,
      tokens: {
        type: 'integer',
        minimum: 1,
        maximum: Number.MAX_SAFE_INTEGER,
        description:
          'Estimated JSON delivery budget (characters divided by four); default 4096. A whole oversized evidence value is disclosed.',
      },
      cursor: {
        type: 'string',
        description:
          'Opaque continuation from next.arguments; keep both saved paths and tokens unchanged.',
      },
    }),
  },
  {
    name: 'check_graph',
    description:
      'Check dependency rules over a saved graph, as CI does: forbidden, allowed and required rules (paths as regular expressions over file ids and pkg:<name>; reachable, circular with via and viaOnly, dependencyTypes, $1 captures, a load per rule) from .octocode/graph-rules.json at the graph root. Returns each violation with its chain of imports, each hop with its line and kinds. A baseline marks known violations, which never fail; since refreshes changed chunks and compares against a usable merge-base graph, or explicitly reports all violations when no base is available. An error violation the baseline does not list makes the result an error.',
    inputSchema: object({
      result: FIELD.result,
      rules: {
        type: 'string',
        description:
          'The rules file; default: .octocode/graph-rules.json at the graph root.',
      },
      baseline: {
        type: 'string',
        description:
          'Known violations; default: graph-rules.baseline.json beside the rules file, when it exists.',
      },
      write_baseline: {
        type: 'boolean',
        description:
          'true: record every current violation as known in the baseline file.',
      },
      since: {
        type: 'string',
        description:
          'A git revision: refresh changed chunks and report introduced violations against a usable merge-base graph; without that base, disclose the gap and report all violations. Git is only read.',
      },
      format: {
        type: 'string',
        enum: [...CHECK_FORMATS],
        description:
          'text (default); json: every field; sarif: SARIF 2.1.0 with each chain as codeFlows.',
      },
      tokens: FIELD.tokens,
      cursor: FIELD.cursor,
    }),
  },
  {
    name: 'link_graph',
    description:
      "Record a link between files or symbols that static rules cannot settle (a doc's ambiguous or unconfirmed mention, a config a file reads, a concept spread over files), with quoted evidence; the tool verifies every quote before it stores the link, and every build re-checks it. Find candidates with query_graph `links --unresolved`. Returns the stored link with its confidence (candidate, likely, confirmed), or the refusal reason.",
    inputSchema: object(
      {
        result: FIELD.result,
        action: {
          type: 'string',
          enum: ['add', 'remove', 'review', 'list'],
          description:
            'add a link, remove one by id, review one (a second reviewer confirms it), or list them.',
        },
        link: {
          type: 'object',
          description:
            "For add: {relation: documents|configures|relates, source, target (file or file#symbol), claim, anchors: [{path, line, endLine?, quote}] with one in each endpoint's file, each quote at its lines and once in its file, proposedBy}.",
        },
        id: {
          type: 'string',
          description: 'For remove and review: the link id.',
        },
        reviewer: {
          type: 'string',
          description: 'For review: who confirms it (not its proposer).',
        },
        tokens: FIELD.tokens,
        cursor: FIELD.cursor,
      },
      ['result', 'action']
    ),
  },
  {
    name: 'open_graph',
    description:
      'Show the live code graph of a file or directory in the browser viewer (an open viewer for it is reused), or reopen a saved result. Returns the viewer URL; questions typed there arrive as <channel> messages.',
    inputSchema: object({
      path: FIELD.source,
      result: FIELD.result,
      lsp: FIELD.lsp,
      whole: FIELD.whole,
    }),
  },
  {
    name: 'reply',
    description:
      "Answer a viewer chat message; the answer appears in the viewer's chat drawer.",
    inputSchema: object(
      {
        chat_id: FIELD.chat_id,
        text: {
          type: 'string',
          description:
            'The answer: `code` spans render as code; path:line mentions of graph files become links.',
        },
        nodes: {
          type: 'array',
          items: { type: 'string' },
          description:
            'Files to highlight: paths, unique suffixes or node ids. An unknown or ambiguous one refuses the reply with candidates.',
        },
      },
      ['chat_id', 'text']
    ),
  },
  {
    name: 'wiki_read',
    description:
      'Read a saved or open graph wiki page by slug or the community holding a file. Returns markdown; large answers return structured pages. Follow next.tool with next.arguments unchanged to replay the retained answer.',
    inputSchema: object({
      result: FIELD.result,
      slug: FIELD.slug,
      file: {
        type: 'string',
        description:
          'A file (path, suffix or id) whose community page to read.',
      },
      path: FIELD.viewer,
      tokens: FIELD.tokens,
      cursor: FIELD.cursor,
    }),
  },
  {
    name: 'wiki_note',
    description:
      "Replace a wiki page's agent notes with this markdown; the viewer shows the updated page.",
    inputSchema: object(
      {
        slug: FIELD.slug,
        text: { type: 'string', description: 'The notes, markdown.' },
        path: FIELD.viewer,
      },
      ['slug', 'text']
    ),
  },
  {
    name: 'wiki_promote',
    description:
      "Append an answer to a wiki page's notes with its date and source: the latest reply to a chat_id, or text. Without slug: the page of the file asked about.",
    inputSchema: object({
      slug: FIELD.slug,
      chat_id: FIELD.chat_id,
      text: {
        type: 'string',
        description: 'Text to append instead of a chat reply.',
      },
      path: FIELD.viewer,
    }),
  },
  {
    name: 'wiki_lint',
    description:
      'Check the wiki against the graph and files. Returns stale or missing pages and notes, invalid citations and broken links; does not judge prose contradictions.',
    inputSchema: object({
      result: FIELD.result,
      path: FIELD.viewer,
      root: {
        type: 'string',
        description:
          'Source root for citation checks on a saved result; default: the wiki root.',
      },
      top: {
        type: 'integer',
        minimum: 0,
        description:
          'Also report missing notes on the highest-ranked N pages; zero (default) disables this additional check. All pages still receive structural checks.',
      },
      tokens: FIELD.tokens,
      cursor: FIELD.cursor,
    }),
  },
];

/** Which tools a mode serves: `mcp` the saved-graph tools, `channel` those and the viewer's. */
export type Mode = 'mcp' | 'channel';
const VIEWER_TOOLS = new Set([
  'open_graph',
  'reply',
  'wiki_read',
  'wiki_note',
  'wiki_promote',
  'wiki_lint',
]);
const VIEWER_SENTENCES = [
  ' With path instead of result, the open viewer answers and highlights the rows.',
  ' An open viewer updates in place.',
];

// Without a viewer, a saved-graph tool takes its result directory, and its text names no viewer.
function toolsFor(mode: Mode): ToolDefinition[] {
  if (mode === 'channel') return TOOLS_ALL;
  return TOOLS_ALL.filter(tool => !VIEWER_TOOLS.has(tool.name)).map(tool => {
    if (!('path' in tool.inputSchema.properties) || tool.name === 'build_graph')
      return tool;
    const { path: _viewer, ...properties } = tool.inputSchema.properties;
    return {
      ...tool,
      description: VIEWER_SENTENCES.reduce(
        (d, s) => d.replace(s, ''),
        tool.description
      ),
      inputSchema: object(properties, [
        ...new Set([...(tool.inputSchema.required ?? []), 'result']),
      ]),
    };
  });
}
let mode: Mode = 'channel';
let TOOLS: ToolDefinition[] = TOOLS_ALL;

const log = (text: string) =>
  process.stderr.write(`graph-view channel: ${text}\n`);
const write = (message: JsonRpcMessage) =>
  process.stdout.write(`${JSON.stringify({ jsonrpc: '2.0', ...message })}\n`);
const text = (value: unknown): ToolResult => ({
  content: [
    {
      type: 'text',
      text: typeof value === 'string' ? value : JSON.stringify(value),
    },
  ],
});

// A string argument where a path or directory is expected.
function pathArg(value: unknown, name: string) {
  if (typeof value !== 'string')
    throw new TypeError(`${name} must be a string`);
  return value;
}

// Open viewers by key (repository root or replayed result directory); channel chat_ids map back to their viewer.
const viewers = new Map<string, Viewer>();
const chats = new Map<string, { viewer: Viewer; id: string }>();
let lastViewer: Viewer | null = null;
let nextViewer = 1;

function metricLine(metrics: ChatSelection['metrics']) {
  const parts = Object.entries(metrics ?? {}).map(
    ([k, v]) =>
      `${k}=${typeof v === 'number' && !Number.isInteger(v) ? v.toPrecision(4) : v}`
  );
  return parts.length ? `\n\n(selected node metrics: ${parts.join(', ')})` : '';
}

// The viewer's transport: only messages from its token-authenticated browser socket reach this function.
function deliverer(viewer: Viewer): ChatTransport {
  return m => {
    const chatId = `${viewer.n}_${m.id}`;
    chats.set(chatId, { viewer, id: m.id });
    lastViewer = viewer;
    const meta = {
      chat_id: chatId,
      ...(m.context
        ? { file: m.context.file, line: String(m.context.line) }
        : {}),
    };
    write({
      method: 'notifications/claude/channel',
      params: { content: `${m.text}${metricLine(m.context?.metrics)}`, meta },
    });
  };
}

function viewerFor(path: unknown) {
  if (path) {
    const target = resolve(pathArg(path, 'path'));
    const available = [...viewers.values()].toReversed();
    const v =
      available.find(x => x.server.out === target) ??
      [lastViewer, ...available].find(
        x => x && (x.key === target || x.server.root() === target)
      );
    if (!v)
      throw new Error(`no graph is open for ${target}; call open_graph first`);
    return v;
  }
  if (!lastViewer) throw new Error('no graph is open; call open_graph first');
  return lastViewer;
}

function directory(path: unknown, what: string) {
  const p = resolve(pathArg(path, what));
  if (!statSync(p, { throwIfNoEntry: false })?.isDirectory())
    throw new Error(`${what} ${p} is not a directory`);
  return p;
}

async function openGraph(args: ToolArgs) {
  if (!args.path && !args.result)
    throw new Error(
      'open_graph needs path (a source file or directory) or result (a result directory)'
    );
  const replay = Boolean(args.result);
  const key = replay
    ? directory(args.result, 'result')
    : resolve(pathArg(args.path, 'path'));
  const root = replay ? null : key;
  const opts = {
    ...defaults(),
    whole: Boolean(args.whole),
    lsp: lspMode(args.lsp),
  };
  const buildKey = JSON.stringify(replay ? [key] : [key, opts.whole, opts.lsp]);
  const open = process.env.GRAPH_VIEW_NO_OPEN !== '1';
  const known = viewers.get(buildKey);
  if (known) {
    if (open) openBrowser(known.server.url);
    lastViewer = known;
    return { url: known.server.url, out: known.server.out, reused: true };
  }
  // `server` is set right below: a chat needs the browser, which connects only after startServer returns.
  const viewer = { n: nextViewer++, key } as Viewer;
  viewer.server = await startServer({
    root,
    out: replay ? key : undefined,
    opts,
    replay,
    open,
    transport: deliverer(viewer),
  });
  viewers.set(buildKey, viewer);
  lastViewer = viewer;
  void viewer.server.finished.then(r =>
    log(`${key}: build ${r.ok ? 'done' : `failed: ${r.error}`}`)
  );
  log(`viewer for ${key}: ${viewer.server.url}`);
  return { url: viewer.server.url, out: viewer.server.out, building: !replay };
}

async function reply(args: ToolArgs) {
  const chat = chatOf(args.chat_id);
  lastViewer = chat.viewer;
  const r = await chat.viewer.server.reply({
    text: args.text,
    chat_id: chat.id,
    nodes: args.nodes,
  });
  return r.nodes
    ? `sent; pointing at ${r.nodes.length} node${r.nodes.length > 1 ? 's' : ''}: ${r.nodes.join(', ')}`
    : 'sent';
}

let saved: { out: string; read: () => Promise<QueryData> } | undefined;
// One output for both modes: the text an agent reads (rows with path:line, `read as:`, warnings and the next
// Octocode call), or with format "json" every field of the answer.
function answer(r: QueryResult, format: unknown): ToolResult {
  return {
    ...text(format === 'json' ? r : formatResult(r)),
    // A broken rule (reach --forbid: `failed`) is an error result like a failed query; the text and json keep it.
    ...(r.ok && !r.failed ? {} : { isError: true }),
  };
}

// A saved graph's result directory: the directory itself, or the newest saved graph of a project directory (the
// default places, then the graph registry).
const resultDir = (arg: unknown) => savedDir(pathArg(arg, 'result'));

// A saved result refreshes through this channel's viewer when one serves it, so its page follows; any other here
// (refreshGraph refuses a run another process's viewer serves).
async function refreshOut(out: string) {
  const mine = [...viewers.values()].find(v => v.server.out === out);
  return mine
    ? { ...(await mine.server.refresh()), viewer: true }
    : await refreshSaved(out);
}

// Explicit refresh checks the native snapshot identities and source inventory, not just the indexed files' times.
async function refreshEdited(out: string) {
  await refreshOut(out);
}

async function queryGraph(args: ToolArgs): Promise<ToolResult> {
  if (args.result !== undefined) {
    if (args.path !== undefined)
      throw new Error('query_graph takes result or path');
    const out = resultDir(args.result);
    if (args.refresh === true) await refreshEdited(out);
    if (saved?.out !== out) saved = { out, read: dataLoader({ out }) };
    const D = await saved.read();
    return answer(
      await withProvider(
        withStaleness(
          runQuery(D, args.query),
          editedSince(D, join(out, 'data.json')),
          args.refresh === true
        )
      ),
      args.format
    );
  }
  const viewer = viewerFor(args.path);
  if (args.refresh === true) await refreshEdited(viewer.server.out);
  return answer(
    await viewer.server.query(args.query, args.refresh === true),
    args.format
  );
}

// A wiki chat_id is the channel's; the server knows the viewer's own message id.
function chatOf(chatId: unknown) {
  const chat = typeof chatId === 'string' ? chats.get(chatId) : undefined;
  if (!chat)
    throw new Error(
      `unknown chat_id ${String(chatId)}: pass the chat_id attribute of the <channel> message`
    );
  return chat;
}

const pretty = (r: WikiAnswer) =>
  typeof r.markdown === 'string'
    ? `# ${r.slug}\n\n${r.markdown}`
    : JSON.stringify(r, null, 2);
const WIKI: Record<string, (a: ToolArgs) => Promise<WikiAnswer>> = {
  wiki_read: a =>
    viewerFor(a.path).server.wiki({
      action: 'read',
      slug: a.slug,
      file: a.file,
    }),
  wiki_note: a =>
    viewerFor(a.path).server.wiki({
      action: 'note',
      slug: a.slug,
      text: a.text,
    }),
  wiki_promote: a => {
    const chat = a.chat_id ? chatOf(a.chat_id) : null;
    const server = chat ? chat.viewer.server : viewerFor(a.path).server;
    return server.wiki({
      action: 'promote',
      slug: a.slug,
      text: a.text,
      chat_id: chat?.id,
    });
  },
  wiki_lint: a => viewerFor(a.path).server.wiki({ action: 'lint' }),
};
const wikiCall =
  (name: string, call: (a: ToolArgs) => Promise<WikiAnswer>): ToolCall =>
  async args => {
    if (name !== 'wiki_read' && name !== 'wiki_lint')
      return pretty(await call(args));
    if (args.result !== undefined && args.path !== undefined)
      throw new Error(`${name} takes result or path`);
    if (args.result !== undefined)
      args = { ...args, result: resultDir(args.result) };
    const page = await pageToolAnswer(name, args, () => {
      if (args.result === undefined) {
        if (args.root !== undefined || args.top !== undefined)
          throw new Error('root and top require a saved result');
        if (name === 'wiki_lint')
          return call(args).then(value => ({
            ...value,
            failed: Boolean(value.issues?.length),
            issueCount: value.issues?.length ?? 0,
          }));
        return call(args);
      }
      const out = resultDir(args.result);
      if (name === 'wiki_lint') {
        const lint = lintWiki({
          out,
          root: args.root as string | undefined,
          top: args.top as number | undefined,
        });
        return {
          ok: true as const,
          ...lint,
          failed: lint.issues.length > 0,
          issueCount: lint.issues.length,
        };
      }
      const found = readPage({
        out,
        slug:
          args.file === undefined
            ? (args.slug as string | undefined)
            : pageOf({ out, file: args.file as string }),
      });
      if (!found)
        throw new Error('No wiki page found; read index for available slugs');
      return { ok: true as const, ...found };
    });
    const output = page.pagination ? JSON.stringify(page) : pretty(page);
    return name === 'wiki_lint' && 'failed' in page && page.failed
      ? { ...text(output), isError: true }
      : output;
  };

async function refreshGraph(args: ToolArgs) {
  if (args.result !== undefined) {
    const out = resultDir(args.result);
    const r = await refreshOut(out);
    if ('viewer' in r)
      return `graph refreshed in ${(r.ms / 1000).toFixed(1)} s`;
    return `graph refreshed in ${(r.ms / 1000).toFixed(1)} s; rebuilt chunks: ${JSON.stringify(r.chunks ?? [])}; diff_graph({"result":${JSON.stringify(out)}}) shows what changed`;
  }
  const r = await viewerFor(args.path).server.refresh();
  return `graph refreshed in ${(r.ms / 1000).toFixed(1)} s`;
}

async function buildSaved(args: ToolArgs) {
  const r = await buildGraph(pathArg(args.path, 'path'), {
    lsp: lspMode(args.lsp),
    whole: Boolean(args.whole),
  });
  return `built ${r.out} in ${(r.ms / 1000).toFixed(1)} s: ${r.files} files, ${r.imports} imports, ${r.calls} calls, LSP ${r.lsp}. Next: query_graph({"result":${JSON.stringify(r.out)},"query":"search <name>"})`;
}

async function linkGraph(args: ToolArgs) {
  if (args.action === 'list') {
    args = { ...args, result: resultDir(args.result) };
    const page = await pageToolAnswer('link_graph', args, () => ({
      links: readProposed(resultDir(args.result)),
    }));
    return JSON.stringify(page.pagination ? page : page.links);
  }
  if (args.tokens !== undefined || args.cursor !== undefined)
    throw new Error('tokens and cursor are available only for link list');
  const out = resultDir(args.result);
  try {
    if (args.action === 'add')
      return JSON.stringify(proposeLink(out, args.link));
    const id = pathArg(args.id, 'id');
    if (args.action === 'remove') {
      removeLink(out, id);
      return `removed ${id}`;
    }
    const reviewer = typeof args.reviewer === 'string' ? args.reviewer : '';
    return JSON.stringify(reviewLink(out, id, reviewer));
  } catch (error) {
    if (error instanceof LinkRefused)
      return { ...text(`refused: ${error.message}`), isError: true };
    throw error;
  }
}

async function diffGraph(args: ToolArgs) {
  const after = args.after ?? args.result;
  if (after === undefined)
    throw new Error(
      'diff_graph needs result (its last refresh against now) or before and after'
    );
  const now = openSaved(pathArg(after, 'after'));
  const then =
    args.before === undefined
      ? previousGraph(resultDir(after))
      : openSaved(pathArg(args.before, 'before'));
  const d = runDiff(then.data, now.data, {
    before: then.path,
    after: now.path,
    ...(args.tokens !== undefined && { tokens: args.tokens as number }),
    ...(args.cursor !== undefined && {
      cursor: pathArg(args.cursor, 'cursor'),
    }),
  });
  return args.format === 'json' ? JSON.stringify(d) : formatDiff(d);
}

// check_graph: the CLI's `check`; a check that cannot run is an error result, a failing one too (isError).
async function checkGraph(args: ToolArgs): Promise<ToolResult> {
  const r = await runPagedCheck({
    graph: args.result === undefined ? '.' : pathArg(args.result, 'result'),
    ...(args.rules !== undefined && { rules: pathArg(args.rules, 'rules') }),
    ...(args.baseline !== undefined && {
      baseline: pathArg(args.baseline, 'baseline'),
    }),
    ...(args.since !== undefined && { since: pathArg(args.since, 'since') }),
    writeBaseline: args.write_baseline === true,
    format: (args.format ?? 'text') as CheckFormat,
    ...(args.tokens !== undefined && { tokens: args.tokens as number }),
    ...(args.cursor !== undefined && {
      cursor: pathArg(args.cursor, 'cursor'),
    }),
  });
  return { ...text(r.output), ...(r.exitCode ? { isError: true } : {}) };
}

const CALLS: Partial<Record<string, ToolCall>> = {
  open_graph: openGraph,
  build_graph: buildSaved,
  reply,
  refresh_graph: refreshGraph,
  query_graph: queryGraph,
  diff_graph: diffGraph,
  check_graph: checkGraph,
  link_graph: linkGraph,
  ...Object.fromEntries(
    Object.entries(WIKI).map(([name, call]) => [name, wikiCall(name, call)])
  ),
};

const isResult = (r: ToolReturn): r is ToolResult =>
  typeof r === 'object' && Boolean(r.content);

const METHODS: Partial<Record<string, MethodHandler>> = {
  initialize: p => {
    const protocolVersion =
      typeof p.protocolVersion === 'string' &&
      PROTOCOLS.includes(p.protocolVersion)
        ? p.protocolVersion
        : PROTOCOLS[0];
    return {
      protocolVersion,
      capabilities:
        mode === 'channel'
          ? { experimental: { 'claude/channel': {} }, tools: {} }
          : { tools: {} },
      serverInfo: {
        name: mode === 'channel' ? SOURCE : 'octocode-graph',
        version: packageVersion(),
      },
      instructions:
        mode === 'channel'
          ? `${SAVED_INSTRUCTIONS} ${INSTRUCTIONS}`
          : SAVED_INSTRUCTIONS,
    };
  },
  ping: () => ({}),
  'tools/list': () => ({ tools: TOOLS }),
  'tools/call': async (p): Promise<ToolResult> => {
    const name = String(p.name);
    const call = Object.hasOwn(CALLS, name) ? CALLS[name] : undefined;
    if (!call)
      throw Object.assign(new Error(`unknown tool ${String(p.name)}`), {
        code: -32602,
      });
    try {
      const r = await call(checkArgs(name, fieldsOf(p.arguments)));
      return isResult(r) ? r : text(r);
    } catch (error) {
      const detail = isRecord(error) ? error.detail : undefined;
      return {
        ...text(
          detail
            ? `${errorMessage(error)}\n${JSON.stringify(detail)}`
            : errorMessage(error)
        ),
        isError: true,
      };
    }
  },
};

const isType = (type: ArgumentSchema['type'], value: unknown) =>
  type === 'integer'
    ? Number.isSafeInteger(value)
    : type === 'array'
      ? Array.isArray(value)
      : type === 'object'
        ? typeof value === 'object' && value !== null && !Array.isArray(value)
        : typeof value === type;

// Arguments are checked against the tool's own schema, so a wrong name or value is refused with what is accepted.
function checkArgs(name: string, args: ToolArgs): ToolArgs {
  const schema = TOOLS.find(tool => tool.name === name)?.inputSchema;
  if (!schema) return args;
  const accepted = Object.keys(schema.properties);
  const problems: string[] = [];
  for (const [key, value] of Object.entries(args)) {
    const field = schema.properties[key];
    if (!field) {
      const near = nearest(key, accepted).best;
      problems.push(
        `unknown field ${key}${near.length ? ` (did you mean ${near.join(' or ')}?)` : ''}`
      );
    } else if (!isType(field.type, value))
      problems.push(`${key} must be a ${field.type}`);
    else if (
      typeof value === 'number' &&
      field.minimum !== undefined &&
      value < field.minimum
    )
      problems.push(`${key} must be at least ${field.minimum}`);
    else if (
      typeof value === 'number' &&
      field.maximum !== undefined &&
      value > field.maximum
    )
      problems.push(`${key} must be at most ${field.maximum}`);
    else if (field.enum && !field.enum.includes(String(value)))
      problems.push(`${key} must be one of ${field.enum.join(', ')}`);
  }
  for (const key of schema.required ?? [])
    if (args[key] === undefined) problems.push(`${key} is required`);
  if (problems.length)
    throw new Error(
      `${name}: ${problems.join('; ')}. Fields: ${accepted.join(', ')}`
    );
  return args;
}

// The JSON-RPC error code a handler failure carries (unknown tool: invalid params), else an internal error.
const errorCode = (error: unknown) =>
  isRecord(error) && typeof error.code === 'number' ? error.code : -32603;

async function request(msg: JsonRpcRequest) {
  const handler = Object.hasOwn(METHODS, msg.method)
    ? METHODS[msg.method]
    : undefined;
  if (!handler) {
    write({
      id: msg.id,
      error: { code: -32601, message: `method not found: ${msg.method}` },
    });
    return;
  }
  try {
    write({ id: msg.id, result: await handler(fieldsOf(msg.params)) });
  } catch (error) {
    write({
      id: msg.id,
      error: { code: errorCode(error), message: errorMessage(error) },
    });
  }
}

const isRequest = (msg: unknown): msg is JsonRpcRequest =>
  isRecord(msg) &&
  typeof msg.method === 'string' &&
  msg.id !== undefined &&
  msg.id !== null;

const MAX_RPC_LINE_BYTES = 16 * 1024 * 1024;

function onLine(line: string) {
  if (!line.trim()) return;
  if (Buffer.byteLength(line, 'utf8') > MAX_RPC_LINE_BYTES) {
    write({
      id: null,
      error: { code: -32600, message: 'request exceeds maximum line size' },
    });
    return;
  }
  let msg: unknown;
  try {
    msg = JSON.parse(line);
  } catch {
    write({ id: null, error: { code: -32700, message: 'parse error' } });
    return;
  }
  // Requests carry an id; notifications (initialized, cancelled) and responses need no answer.
  if (isRequest(msg)) void request(msg);
}

async function shutdown() {
  await Promise.allSettled([...viewers.values()].map(v => v.server.close()));
  process.exit(0);
}

/** Serve MCP on stdin and stdout in `m` mode until stdin closes. */
export function serve(m: Mode) {
  mode = m;
  TOOLS = toolsFor(m);
  createInterface({ input: process.stdin, crlfDelay: Infinity })
    .on('line', onLine)
    .on('close', () => void shutdown());
  process.once('SIGTERM', () => void shutdown());
  process.once('SIGINT', () => void shutdown());
}
