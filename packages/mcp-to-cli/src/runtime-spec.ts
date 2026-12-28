import type { ZodType } from 'zod';
import { flagsFromJsonSchema, objectProperties } from './json-schema-flags.js';
import { notesOf } from './flag-names.js';
import { isRecord } from './json-schema.js';

const RESERVED_COMMANDS = new Set(['help', 'version']);
const COMMAND_WORD = /^[A-Za-z0-9_.][A-Za-z0-9_.-]*$/;

export type FlagKind =
  | 'string'
  | 'integer'
  | 'number'
  | 'boolean'
  | 'enum'
  | 'array'
  | 'json';

export type ItemKind = 'string' | 'integer' | 'number' | 'boolean';

export interface Flag {
  property: string;
  name: string;
  kind: FlagKind;
  required: boolean;
  presence: boolean;
  partial: boolean;
  hasDefault: boolean;
  description?: string;
  defaultValue?: unknown;
  enumValues?: unknown[];
  itemKind?: ItemKind;
}

export type JsonSchema = Record<string, unknown>;

export interface ToolAnnotations {
  title?: string;
  readOnlyHint?: boolean;
  destructiveHint?: boolean;
  idempotentHint?: boolean;
  openWorldHint?: boolean;
}

export interface CliCommand {
  name: string;
  description: string;
  title?: string;
  flags: readonly Flag[];
  source: 'zod' | 'mcp';
  /** Validate the payload against its owning schema before execution or rendering an example. */
  parsePayload(value: unknown): unknown;
  schema?: ZodType;
  inputSchema?: JsonSchema;
  outputSchema?: JsonSchema;
  annotations?: ToolAnnotations;
  mcpName?: string;
  fidelityNotes: readonly string[];
  run: (input: Record<string, unknown>, context?: { signal?: AbortSignal }) => unknown;
}

export type McpCliCommand = Omit<CliCommand, 'source' | 'schema' | 'inputSchema'> & {
  source: 'mcp';
  schema?: never;
  inputSchema: JsonSchema;
};

export interface CliSpec<TCommand extends CliCommand = CliCommand> {
  name: string;
  /** Executable and fixed arguments for help when the launcher differs from the MCP name. */
  invocation?: readonly string[];
  instructions: string;
  version: string;
  commands: readonly TCommand[];
}

export interface DefineCommandInput {
  name: string;
  description: string;
  run: CliCommand['run'];
  title?: string;
  schema?: ZodType;
  inputSchema?: JsonSchema;
  outputSchema?: JsonSchema | ZodType;
  annotations?: ToolAnnotations;
  source?: 'zod' | 'mcp';
  mcpName?: string;
  notes?: readonly string[];
}

/** `token` without its leading dashes and its one trailing run of dots or of dashes, in one linear pass. */
function trimToken(token: string): string {
  let start = 0;
  while (token[start] === '-') start++;
  let end = token.length;
  const last = token[end - 1];
  if (last === '.' || last === '-') while (end > start && token[end - 1] === last) end--;
  return token.slice(start, end);
}

export function commandToken(name: string): string {
  if (COMMAND_WORD.test(name) && !RESERVED_COMMANDS.has(name)) return name;
  let token = trimToken(name.replace(/[^A-Za-z0-9_.-]+/g, '-'));
  if (!COMMAND_WORD.test(token)) token = `tool-${token || 'command'}`;
  if (RESERVED_COMMANDS.has(token)) token = `${token}-command`;
  return token;
}

function assertCommandName(name: string): void {
  if (RESERVED_COMMANDS.has(name)) {
    throw new Error(`Reserved command name: ${name}`);
  }
  if (!COMMAND_WORD.test(name)) {
    throw new Error(`Command name must match ${COMMAND_WORD}: ${name}`);
  }
}

export function assembleCommand(
  input: DefineCommandInput,
  source: CliCommand['source'],
  inputSchema: JsonSchema,
  outputSchema: JsonSchema | undefined,
  parsePayload: CliCommand['parsePayload'],
): CliCommand {
  assertCommandName(input.name);
  const built = flagsFromJsonSchema(inputSchema);
  return {
    name: input.name,
    description: input.description,
    ...(input.title ? { title: input.title } : {}),
    flags: built.flags,
    source,
    ...(input.schema ? { schema: input.schema } : {}),
    inputSchema,
    parsePayload,
    ...(outputSchema ? { outputSchema } : {}),
    ...(input.annotations ? { annotations: input.annotations } : {}),
    ...(input.mcpName ? { mcpName: input.mcpName } : {}),
    fidelityNotes: notesOf([...(input.notes ?? [])], built.notes),
    run: input.run,
  };
}

/** For a local object tool that already has an authoritative synchronous validator.
 * Remote tool catalogs always go through defineCommand and JSON Schema validation.
 */
export function defineLocalCommand(input: Omit<DefineCommandInput, 'schema' | 'source' | 'outputSchema'> & {
  inputSchema: JsonSchema;
  outputSchema?: JsonSchema;
  validate: (value: Record<string, unknown>) => undefined;
}): McpCliCommand {
  if (!objectProperties(input.inputSchema)) throw new Error('A local command requires an object schema');
  return assembleCommand(input, 'mcp', input.inputSchema, input.outputSchema, value => {
    if (!isRecord(value)) throw new Error('Expected an object');
    input.validate(value);
    return value;
  }) as McpCliCommand;
}

export function defineCli<TCommand extends CliCommand = CliCommand>(input: {
  name: string;
  /** Executable and fixed arguments for help when the launcher differs from the MCP name. */
  invocation?: readonly string[];
  instructions: string;
  version?: string;
  commands: readonly TCommand[];
}): CliSpec<TCommand> {
  const seen = new Set<string>();
  for (const command of input.commands) {
    assertCommandName(command.name);
    if (seen.has(command.name)) throw new Error(`Duplicate command: ${command.name}`);
    seen.add(command.name);
  }
  return {
    name: input.name,
    ...(input.invocation?.length ? { invocation: [...input.invocation] } : {}),
    instructions: input.instructions,
    version: input.version ?? '0.0.0',
    commands: [...input.commands],
  };
}

export function commandJsonSchema(command: CliCommand): JsonSchema {
  if (command.source === 'zod' && !command.schema) throw new Error(`Zod command ${command.name} has no schema`);
  if (!command.inputSchema) throw new Error(`MCP command ${command.name} has no inputSchema`);
  return command.inputSchema;
}

export function parseCommandInput(
  command: CliCommand,
  raw: Record<string, unknown>,
): Record<string, unknown> {
  const value: Record<string, unknown> = { ...raw };
  for (const flag of command.flags) {
    if (value[flag.property] === undefined && flag.hasDefault) {
      value[flag.property] = flag.defaultValue;
    }
  }
  const payload = objectProperties(commandJsonSchema(command)) !== undefined ? value : value.input;
  const parsed = command.parsePayload(payload);
  return isRecord(parsed) ? parsed : { input: parsed };
}
