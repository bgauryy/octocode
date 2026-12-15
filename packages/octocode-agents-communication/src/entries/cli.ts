import { defineCli, defineCommand, commandToken, parseCommandInput, runCli, type CliCommand } from '@octocodeai/mcp-to-cli';
import { catalog as runtimeCatalog, definition } from '../runtime/catalog.js';
import { asObject, isObject, type JsonObject } from '../runtime/validation.js';
import { capture, stream } from '../runtime/cli.js';
import manifest from '../../package.json' with { type: 'json' };

export type CommunicationJsonSchema = Record<string, unknown>;
export interface CommunicationCliIo {
  stdout: (text: string) => void;
  stderr: (text: string) => void;
}
export interface CommunicationCliFlag {
  property: string;
  name: string;
  kind: 'string' | 'integer' | 'number' | 'boolean' | 'enum' | 'array' | 'json';
  required: boolean;
  presence: boolean;
  partial: boolean;
  hasDefault: boolean;
  description?: string;
  defaultValue?: unknown;
  enumValues?: unknown[];
  itemKind?: 'string' | 'integer' | 'number' | 'boolean';
}
export interface CommunicationToolAnnotations {
  title?: string;
  readOnlyHint?: boolean;
  destructiveHint?: boolean;
  idempotentHint?: boolean;
  openWorldHint?: boolean;
}
export interface CommunicationCliCommand {
  name: string;
  description: string;
  title?: string;
  flags: readonly CommunicationCliFlag[];
  source: 'mcp';
  parsePayload(payload: unknown): unknown;
  schema?: never;
  inputSchema: CommunicationJsonSchema;
  outputSchema?: CommunicationJsonSchema;
  annotations?: CommunicationToolAnnotations;
  mcpName?: string;
  fidelityNotes: readonly string[];
  run: (input: Record<string, unknown>, context?: { signal?: AbortSignal }) => unknown;
}
export interface CommunicationCliSpec {
  name: string;
  instructions: string;
  version: string;
  commands: readonly CommunicationCliCommand[];
}
export type { CommunicationCliIo as CliIo, CommunicationCliSpec as CliSpec };
const maxInputBytes = 8 * 1024 * 1024;
async function readStdin(): Promise<string> {
  const chunks: Buffer[] = [];
  let bytes = 0;
  for await (const chunk of process.stdin) {
    const buffer = Buffer.isBuffer(chunk) ? chunk : Buffer.from(chunk);
    bytes += buffer.length;
    if (bytes > maxInputBytes) throw new Error('JSON input exceeds 8 MiB');
    chunks.push(buffer);
  }
  return Buffer.concat(chunks, bytes).toString('utf8');
}
const flagProperty = (name: string) => name.replace(/-([a-z])/g, (_, letter) => letter.toUpperCase());
const transportDescriptions: Record<string, string> = {
  workspace: 'Checkout root for this invocation; defaults to the current directory.',
  database: 'SQLite store path; defaults to shared Octocode configuration.',
  session: 'Existing communication identity; inspect join output. Required for bound operations.',
  vendor: 'Host vendor for setup or managed identity.', model: 'Vendor model identifier.',
  name: 'Unique managed identity name.', prompt: 'User task for this worker.',
  durationMs: 'Maximum lifetime in milliseconds.', trace: 'Emit protocol trace diagnostics.',
  managed: 'Create an identity owned by this MCP connection; close expires its leases.',
  autoSession: 'Automatically bind a session for this workspace and parent process; expose the selected tools immediately.',
  tools: 'Tool profile or comma-separated tool names; inspect schema-tools.',
  compact: 'Return compact record-type summaries.',
};
const flagOnly = new Set(['mcp', 'run', 'listen', 'host-hook', 'host-config', 'skill', 'schema', 'schema tools', 'db info', 'db protocol']);
const streaming = new Set(['mcp', 'run', 'listen', 'host-hook', 'hook', 'view']);
const booleanFlags = new Set(['trace', 'managed', 'auto-session', 'compact']);
const payloadSchemas = new WeakMap<CliCommand, CommunicationJsonSchema>();
const nullableStringFlags = new WeakMap<CliCommand, Set<string>>();

function encodeNullableString(raw: string): string {
  if (raw === 'null') return raw;
  if (raw.startsWith('"')) {
    try {
      if (typeof JSON.parse(raw) === 'string') return raw;
    } catch {
      // Bare quote-prefixed text stays a literal string value.
    }
  }
  return JSON.stringify(raw);
}

function firstPositionalAfter(args: readonly string[], start: number, command?: CliCommand): number {
  for (let index = start; index < args.length; index += 1) {
    const token = args[index];
    if (token === '--') return index + 1 < args.length ? index + 1 : -1;
    if (token === '-' || !token.startsWith('-')) return index;
    if (command && token.startsWith('--') && !token.includes('=')) {
      const name = token.slice(2);
      const flag = command.flags.find(item => item.name === name);
      if (flag && !flag.presence && index + 1 < args.length) index += 1;
    }
  }
  return -1;
}
export function createCommunicationCli(): CommunicationCliSpec {
  const catalog = runtimeCatalog();
  catalog.commands.push(...catalog.tools.map(tool => definition(tool.name)));
  catalog.commands.push(
    { name: 'schema types', description: 'Discover every record type; --compact returns a summary.', usage: 'schema types', cliFlags: ['compact'], inputSchema: { type: 'object', properties: {}, additionalProperties: false } },
    { name: 'schema type', description: 'Inspect one exact record type and its example.', usage: 'schema type', cliFlags: [], inputSchema: { type: 'object', properties: { type: { type: 'string', description: 'Exact record type name, for example coordinate.in.' } }, required: ['type'], additionalProperties: false } },
  );
  const commands = catalog.commands.map(descriptor => {
    const payloadSchema = asObject(descriptor.inputSchema ?? { type: 'object', properties: {}, additionalProperties: false }, `${descriptor.name} inputSchema`);
    const schema: JsonObject = structuredClone(payloadSchema);
    schema.properties ??= {};
    const properties = asObject(schema.properties, `${descriptor.name} properties`);
    const requiredNames = (): string[] => (Array.isArray(schema.required) ? schema.required.filter((name): name is string => typeof name === 'string') : []);
    if (descriptor.name === 'schema') properties.command = { type: 'string', description: 'Exact canonical command name to inspect; omit for the complete catalog.' };
    const transport = new Map<string, string>();
    for (const name of descriptor.cliFlags) {
      const property = flagProperty(name);
      transport.set(property, name);
      properties[property] ??= { type: booleanFlags.has(name) ? 'boolean' : name === 'duration-ms' ? 'integer' : 'string', ...(transportDescriptions[property] === undefined ? {} : { description: transportDescriptions[property] }) };
      if (booleanFlags.has(name)) asObject(properties[property], property).default = false;
    }
    if (descriptor.usage.includes('--session <id>') && !['mcp', 'run'].includes(descriptor.name)) schema.required = [...new Set([...requiredNames(), 'session'])];
    if (descriptor.cliSchema) {
      const extra = asObject(descriptor.cliSchema, `${descriptor.name} cliSchema`);
      schema.required = [...new Set([...requiredNames(), ...(Array.isArray(extra.required) ? extra.required.filter((name): name is string => typeof name === 'string') : [])])];
      schema.properties = { ...properties, ...(isObject(extra.properties) ? extra.properties : {}) };
      if (extra.oneOf) schema.oneOf = extra.oneOf;
    }
    const command = defineCommand({ name: commandToken(descriptor.name), description: descriptor.description,
      mcpName: descriptor.name,
      inputSchema: schema, annotations: descriptor.annotations,
      run: async (input: Record<string, unknown>) => {
        const args = descriptor.name.split(' '), payload = { ...input };
        if (descriptor.name === 'schema' && payload.command !== undefined) { args.push(payload.command as string); delete payload.command; }
        if (descriptor.name === 'schema type') { args.push(payload.type as string); delete payload.type; }
        for (const [property, name] of transport) {
          delete payload[property]; const value = input[property];
          if (value === undefined || value === false) continue;
          args.push(`--${name}`);
          if (value !== true) args.push(String(value));
        }
        const hasPayload = !flagOnly.has(descriptor.name) && !descriptor.name.startsWith('schema ');
        if (hasPayload) args.push('-');
        const text = hasPayload ? JSON.stringify(payload) : undefined;
        return streaming.has(descriptor.name) ? stream(args, text) : capture(args, text);
      },
    });
    payloadSchemas.set(command, payloadSchema);
    const nullableStrings = new Set<string>();
    const schemaProps = asObject(schema.properties, `${descriptor.name} properties`);
    for (const flag of command.flags) {
      const propDef = schemaProps[flag.property];
      const types = isObject(propDef) && Array.isArray(propDef.type) ? propDef.type : null;
      if (flag.kind === 'json' && types && types.includes('string') && types.includes('null')) nullableStrings.add(flag.name);
    }
    nullableStringFlags.set(command, nullableStrings);
    return command;
  });
  return defineCli({ name: 'npx -y @octocodeai/octocode-agents-communication /cli', version: manifest.version,
    instructions: 'Durable cross-vendor communication. Reuse the host binding with --session; when none exists, join with your agent name and actual host vendor. Use lock or lock_many when the workflow needs path coordination. For ongoing delivery or host integration, inspect host-config and the SDK guide returned by skill. Every command has --help and --help --json. Use --json for machine output and copy next.input for every page. --workspace selects the invocation checkout. The default package entry serves MCP; this /cli route runs operations without closing your identity.', commands });
}
export async function runCommunicationCli(argv: readonly string[] = process.argv.slice(2), io?: CommunicationCliIo): Promise<number> {
  const spec = createCommunicationCli();
  const args = [...argv];
  const stderr = io?.stderr ?? (text => process.stderr.write(text));
  let head = args.findIndex(token => !token.startsWith('-'));
  const isHelp = args.includes('--help') || args.includes('-h') || (head !== -1 && args[head] === 'help');
  if (head !== -1 && args[head] === 'help') head = firstPositionalAfter(args, head + 1);
  // Preserve canonical multiword discovery and database names even after --json or help.
  if (head !== -1) {
    const second = firstPositionalAfter(args, head + 1);
    for (const prefix of ['db', 'inbox', 'schema']) {
      if (args[head] === prefix && second !== -1 && spec.commands.some(command => command.name === `${prefix}-${args[second]}`)) {
        args[head] = `${prefix}-${args[second]}`;
        args.splice(second, 1);
        break;
      }
    }
  }
  const command = !isHelp && head !== -1 ? spec.commands.find(item => item.name === args[head]) : undefined;
  if (command) {
    let position = firstPositionalAfter(args, head + 1, command);
    if (command.name === 'schema' && position !== -1 && args[position] !== '-' && !args[position].startsWith('{')) {
      const next = firstPositionalAfter(args, position + 1, command);
      if ((args[position] === 'db' || args[position] === 'inbox' || args[position] === 'schema') && next === position + 1 && !args[next].startsWith('-')) {
        args.splice(position, 2, '--command', `${args[position]} ${args[next]}`);
      } else {
        args.splice(position, 1, '--command', args[position]);
      }
      position = -1;
    } else if (command.name === 'schema-type' && position !== -1 && args[position] !== '-' && !args[position].startsWith('{')) {
      args.splice(position, 1, '--type', args[position]);
      position = -1;
    }
    // Existing JSON invocations remain valid; all values still pass shared schema validation.
    if (position !== -1 && (args[position].startsWith('{') || args[position] === '-')) {
      try {
        const raw = args[position] === '-' ? await readStdin() : args[position];
        if (Buffer.byteLength(raw) > maxInputBytes) throw new Error('JSON input exceeds 8 MiB');
        const input: unknown = JSON.parse(raw);
        if (!input || typeof input !== 'object' || Array.isArray(input)) throw new Error('JSON input must be an object');
        // Validate before converting JSON to text flags, so coercion cannot hide bad types.
        parseCommandInput(defineCommand({ name: 'validate', description: '', inputSchema: payloadSchemas.get(command), run() {} }), input as Record<string, unknown>);
        const flags: string[] = [];
        for (const [key, value] of Object.entries(input)) {
          const flag = command.flags.find(item => item.property === key);
          if (!flag) throw new Error(`Unknown input field: ${key}`);
          const add = (item: unknown) => flags.push(`--${flag.name}=${typeof item === 'object' || flag.kind === 'json' ? JSON.stringify(item) : String(item)}`);
          if (flag.presence) { if (value === true) flags.push(`--${flag.name}`); else if (value !== false) throw new Error(`${key} must be boolean`); }
          else if (flag.kind === 'array' && Array.isArray(value)) flags.push(`--${flag.name}=${JSON.stringify(value)}`);
          else add(value);
        }
        args.splice(position, 1, ...flags);
      } catch (error) {
        const message = error instanceof Error ? error.message : String(error);
        stderr(message.endsWith('\n') ? message : `${message}\n`);
        return 2;
      }
    }
    const nullableStrings = nullableStringFlags.get(command);
    if (nullableStrings?.size) {
      for (let index = head + 1; index < args.length; index += 1) {
        const token = args[index];
        if (token === '--') break;
        if (!token.startsWith('--')) continue;
        const equals = token.indexOf('=');
        const name = equals < 0 ? token.slice(2) : token.slice(2, equals);
        if (!nullableStrings.has(name)) {
          const flag = equals < 0 ? command.flags.find(item => item.name === name) : undefined;
          if (flag && !flag.presence && index + 1 < args.length) index += 1;
          continue;
        }
        if (equals >= 0) args[index] = `--${name}=${encodeNullableString(token.slice(equals + 1))}`;
        else if (index + 1 < args.length && args[index + 1] !== '--') {
          args[index + 1] = encodeNullableString(args[index + 1]);
          index += 1;
        }
      }
    }
  }
  return runCli(spec, args, io);
}
