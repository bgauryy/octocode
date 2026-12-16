import addFormats from 'ajv-formats';
import Ajv2020 from 'ajv/dist/2020.js';
import { z, ZodError, type ZodType } from 'zod';
import { assembleCommand, type CliCommand, type DefineCommandInput, type JsonSchema, type McpCliCommand } from './runtime-spec.js';

export * from './runtime-spec.js';

const zodInputSchemas = new WeakMap<ZodType, JsonSchema>();

/**
 * The input JSON Schema a Zod command's flags are read from. A type JSON Schema cannot
 * express (a date, a custom check) becomes `{}`, so its property is one partial JSON flag
 * and Zod still validates it.
 */
function zodInputSchema(schema: ZodType): JsonSchema {
  let json = zodInputSchemas.get(schema);
  if (!json) {
    json = z.toJSONSchema(schema, { io: 'input', unrepresentable: 'any' }) as JsonSchema;
    zodInputSchemas.set(schema, json);
  }
  return json;
}
const validators = new WeakMap<object, (data: unknown) => string | undefined>();

export function defineCommand(
  input: Omit<DefineCommandInput, 'schema' | 'source' | 'inputSchema'> & {
    inputSchema: JsonSchema;
    source?: 'mcp';
    schema?: undefined;
  },
): McpCliCommand;
export function defineCommand(input: DefineCommandInput): CliCommand;
export function defineCommand(input: DefineCommandInput): CliCommand {
  const source = input.source ?? (input.schema && !input.inputSchema ? 'zod' : 'mcp');
  if (source === 'zod' && !input.schema) {
    throw new Error(`Zod command ${input.name} requires schema`);
  }
  if (source === 'mcp' && !input.inputSchema) {
    throw new Error(`MCP command ${input.name} requires inputSchema`);
  }
  const output = input.outputSchema;
  const outputSchema = output instanceof z.ZodType
    ? z.toJSONSchema(output, { io: 'output', unrepresentable: 'any' }) as JsonSchema
    : output;
  const schema = source === 'zod' ? zodInputSchema(input.schema as ZodType) : input.inputSchema as JsonSchema;
  const run = output instanceof z.ZodType
    ? async (args: Record<string, unknown>, context?: { signal?: AbortSignal }) => output.parseAsync(await input.run(args, context))
    : input.run;
  return assembleCommand({ ...input, run }, source, schema, outputSchema, parsePayload);
}

function validatorFor(schema: JsonSchema): (data: unknown) => string | undefined {
  const cached = validators.get(schema);
  if (cached) return cached;
  const ajv = new Ajv2020({ allErrors: true, strict: false, validateSchema: false });
  addFormats(ajv);
  const validate = ajv.compile(schema);
  const run = (data: unknown): string | undefined => {
    if (validate(data)) return undefined;
    const issue = validate.errors?.[0];
    const where = issue?.instancePath ? issue.instancePath : '';
    return `${where} ${issue?.message ?? 'does not match the schema'}`.trim();
  };
  validators.set(schema, run);
  return run;
}

function parsePayload(this: CliCommand, payload: unknown): unknown {
  if (this.source === 'zod' && this.schema) {
    try {
      return this.schema.parse(payload);
    } catch (error) {
      if (error instanceof ZodError) {
        const issue = error.issues[0];
        const path = issue?.path.join('.') ?? '';
        throw new Error(path ? `${path}: ${issue?.message}` : (issue?.message ?? error.message));
      }
      throw error;
    }
  }
  if (!this.inputSchema) throw new Error(`MCP command ${this.name} has no inputSchema`);
  const message = validatorFor(this.inputSchema)(payload);
  if (message) throw new Error(message);
  return payload;
}
