import { readFileSync } from 'node:fs';
import {
  defineCli,
  defineCommand,
  runCli,
  cliView,
  registerOn,
  mcpServerOptions,
} from '@octocodeai/mcp-to-cli';
import { McpServer } from '@modelcontextprotocol/server';
import { StdioServerTransport } from '@modelcontextprotocol/server/stdio';
import {
  chromeAdvertisedSchemaFor,
  chromeCommands,
  chromeInstructions,
  chromeSchemaFor,
  resolveGuideTopic,
} from './contract/chrome.js';
import manifest from '../package.json' with { type: 'json' };
import { closeChromeSession, invoke } from './invocation.js';
import { annotationRules } from './command-policy.js';
export { annotationRules } from './command-policy.js';
export { runCli } from '@octocodeai/mcp-to-cli';
export { call, chrome, closeChrome } from './functions.js';
export type { ChromeCommandName, CallOptions } from './functions.js';

const annotationsFor = (name: keyof typeof annotationRules) => {
  const { kind, openWorld } = annotationRules[name];
  return {
    readOnlyHint: kind === 'readOnly',
    idempotentHint: kind === 'readOnly',
    destructiveHint: kind === 'destructive',
    openWorldHint: openWorld,
  };
};

const normalizeCommandInput = (name: string, value: unknown): unknown => {
  if (
    name === 'schema' &&
    value !== null &&
    typeof value === 'object' &&
    'topic' in value &&
    typeof (value as Record<string, unknown>).topic === 'string'
  ) {
    const resolved = resolveGuideTopic(
      (value as Record<string, unknown>).topic as string
    );
    if (resolved)
      return { ...(value as Record<string, unknown>), topic: resolved };
  }
  return value;
};

export const spec = defineCli({
  name: 'octocode-browser-tools',
  version: manifest.version,
  instructions: chromeInstructions,
  commands: Object.entries(chromeCommands).map(([name, description]) => {
    return defineCommand({
      name,
      description,
      schema: chromeSchemaFor(name),
      annotations: annotationsFor(name as keyof typeof annotationRules),
      run: async (input, context) => {
        const result = await invoke(
          name,
          chromeSchemaFor(name).parse(normalizeCommandInput(name, input)),
          context?.signal
        );
        // invoke() throws on failure (isError, text from failureSummary); only successes reach here.
        // The compact reply is the text and the structured content: a text-only client sees it all.
        return cliView(JSON.stringify(result), { structuredContent: result });
      },
    });
  }),
});

type Registrar = Parameters<typeof registerOn>[0];
type JsonSchema = Record<string, unknown>;
const SAFE_INTEGER = Number.MAX_SAFE_INTEGER;
/** The advertised JSON Schema without what costs tokens and tells a client nothing: `$schema`, and the safe-integer bounds of every integer (the runtime still validates them). */
const trimJsonSchema = (node: unknown, root = true): unknown => {
  if (Array.isArray(node)) return node.map(item => trimJsonSchema(item, false));
  if (node === null || typeof node !== 'object') return node;
  return Object.fromEntries(
    Object.entries(node)
      .filter(
        ([key, value]) =>
          !(root && key === '$schema') &&
          !(
            (key === 'maximum' && value === SAFE_INTEGER) ||
            (key === 'minimum' && value === -SAFE_INTEGER)
          )
      )
      .map(([key, value]) => [key, trimJsonSchema(value, false)])
  );
};
type Standard = {
  validate: (value: unknown) => unknown;
  jsonSchema: { input: (options: unknown) => JsonSchema };
};
const standardOf = (schema: unknown) =>
  (schema as { '~standard': Standard })['~standard'];
/** Registers each tool with its trimmed advertised schema while the command's own schema still validates every call. */
const advertising = (server: Registrar): Registrar => ({
  registerTool: (name, config, callback) => {
    const advertised = standardOf(chromeAdvertisedSchemaFor(name));
    const own = standardOf(config.inputSchema);
    const input = (options: unknown) =>
      trimJsonSchema(advertised.jsonSchema.input(options)) as JsonSchema;
    return server.registerTool(
      name,
      {
        ...config,
        inputSchema: {
          '~standard': {
            ...own,
            validate: (value: unknown) =>
              own.validate(normalizeCommandInput(name, value)),
            jsonSchema: { input, output: input },
          },
        },
      },
      callback
    );
  },
});

type CommandRun = (typeof spec.commands)[number]['run'];
/**
 * `/cli --json` prints one shape on stdout, success or failure: `{structuredContent}` as MCP
 * returns it. A failed call's payload (MCP's `isError` structured content; a failure without one
 * gets `{summary, ok: false, error}`) goes to stdout, and the rethrown error carries only the
 * human summary to stderr and the call's exit code.
 */
async function jsonFailureOnStdout(
  run: CommandRun,
  input: Parameters<CommandRun>[0],
  context: Parameters<CommandRun>[1],
  stdout: (text: string) => void
) {
  try {
    return await run(input, context);
  } catch (error) {
    const message = error instanceof Error ? error.message : String(error);
    const own = (error as { structuredContent?: unknown } | undefined)
      ?.structuredContent;
    const structuredContent =
      own !== null && typeof own === 'object' && !Array.isArray(own)
        ? (own as Record<string, unknown>)
        : { summary: `Failed: ${message}`, ok: false, error: message };
    stdout(JSON.stringify({ structuredContent }));
    const exitCode = (error as { exitCode?: unknown } | undefined)?.exitCode;
    throw Object.assign(
      Error(
        typeof structuredContent.summary === 'string'
          ? structuredContent.summary
          : message
      ),
      typeof exitCode === 'number' ? { exitCode } : {}
    );
  }
}

export async function main(argv = process.argv.slice(2)) {
  const isMcp = argv[0] === '--mcp' || argv[0] === 'mcp';
  if (!isMcp) {
    // Whole-input files/stdin avoid OS argument-size limits for large typed plans.
    if (argv.includes('--input')) {
      const at = argv.indexOf('--input'),
        path = argv[at + 1],
        name = argv[0];
      if (at !== 1 || !path || argv.slice(3).some(value => value !== '--json'))
        throw Error(
          'Usage: octocode-browser-tools /cli <command> --input <file|-> [--json]'
        );
      const command = spec.commands.find(command => command.name === name);
      if (!command) throw Error(`Unknown command ${name}`);
      const rawInput = JSON.parse(
        readFileSync(path === '-' ? 0 : path, 'utf8')
      );
      const input = normalizeCommandInput(name, rawInput) as Record<
        string,
        unknown
      >;
      command.schema!.parse(input);
      argv = [
        name,
        ...command.flags
          .filter(flag => Object.hasOwn(input, flag.property))
          .flatMap(flag => [
            `--${flag.name}`,
            typeof input[flag.property] === 'object'
              ? JSON.stringify(input[flag.property])
              : String(input[flag.property]),
          ]),
        ...(argv.includes('--json') ? ['--json'] : []),
      ];
    }
    if (argv[0] === 'schema') {
      argv = argv.map((token, idx) => {
        if (idx > 0 && argv[idx - 1] === '--topic') {
          return resolveGuideTopic(token) ?? token;
        }
        if (token.startsWith('--topic=')) {
          const raw = token.slice('--topic='.length);
          return `--topic=${resolveGuideTopic(raw) ?? raw}`;
        }
        return token;
      });
    }
    const compact = argv.includes('--json');
    const stdout = (text: string) =>
      process.stdout.write(
        `${JSON.stringify(
          JSON.parse(text, (_key, value, context) =>
            typeof value === 'number' && context?.source
              ? JSON.rawJSON(context.source)
              : value
          )
        )}\n`
      );
    return runCli(
      {
        ...spec,
        name: `${spec.name} /cli`,
        commands: compact
          ? spec.commands.map(command => ({
              ...command,
              run: (input, context) =>
                jsonFailureOnStdout(command.run, input, context, stdout),
            }))
          : spec.commands,
      },
      argv,
      compact
        ? { stdout, stderr: text => process.stderr.write(text) }
        : undefined
    );
  }
  const usage =
    'Usage: octocode-browser-tools --mcp [--browser-lifetime=server|host] (all tools enabled; start from the workspace cwd)';
  const lifetime = argv[1] ?? '--browser-lifetime=server';
  if (
    argv.length > 2 ||
    !['--browser-lifetime=server', '--browser-lifetime=host'].includes(lifetime)
  )
    throw Error(usage);
  const browserLifetime =
    lifetime === '--browser-lifetime=host' ? 'host' : 'server';
  // Stdio MCP speaks JSON-RPC on process.stdout; route console.log/info/debug/warn to stderr so no stray log can corrupt framing.
  const writeStderr = (...items: unknown[]) => {
    try {
      process.stderr.write(
        `${items.map(v => (typeof v === 'string' ? v : JSON.stringify(v))).join(' ')}\n`
      );
    } catch {
      // ENOSPC / EPIPE on stderr must never crash the MCP server.
    }
  };
  Object.assign(globalThis.console, {
    log: writeStderr,
    info: writeStderr,
    debug: writeStderr,
    warn: writeStderr,
  });
  const server = new McpServer(
    { name: spec.name, version: spec.version },
    mcpServerOptions(spec)
  );
  registerOn(advertising(server), spec);
  let stopping: Promise<void> | undefined;
  const stop = () => {
    stopping ??= (async () => {
      await closeChromeSession(browserLifetime);
      await server.close().catch(() => {});
      process.exit(0);
    })();
    return stopping;
  };
  process.once('SIGINT', () => void stop());
  process.once('SIGTERM', () => void stop());
  await server.connect(new StdioServerTransport());
  process.stdin.once('end', () => void stop());
  process.stdin.once('close', () => void stop());
  return 0;
}
