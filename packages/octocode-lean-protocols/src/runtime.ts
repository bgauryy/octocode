import type { z } from 'zod';
import { extractZod4JsonSchema } from './zod4.js';
import { simplifyJsonSchema, stripStrictNulls } from './simplify.js';
import { renderSignature, type SignatureParts } from './signature.js';
import type {
  JsonSchemaNode,
  LeanSchemaOptions,
  LeanSchemaResult,
  LeanTool,
  LeanToolCallResult,
  LeanToolConfig,
  ValidateOptions,
  ValidationIssue,
  ValidationResult,
} from './types.js';

const utf8 = new TextEncoder();

/** UTF-8 byte length; TextEncoder runs in Node, Bun, Deno, browsers and edge workers alike. */
function byteLength(str: string): number {
  return utf8.encode(str).length;
}

function reductionPct(rawBytes: number, nextBytes: number): number {
  if (rawBytes <= 0) return 0;
  return Number((((rawBytes - nextBytes) / rawBytes) * 100).toFixed(1));
}

/**
 * Compiles a Zod 4 schema into the two views an agent needs:
 * - `json`: protocol-valid Lean (or Strict) JSON Schema for MCP and provider tool APIs
 * - `signature`: token-dense TypeScript-like signature for prompts
 * alongside exact UTF-8 byte reduction stats against raw `z.toJSONSchema()` output.
 */
export function toLeanSchema(
  schema: z.ZodType,
  options: LeanSchemaOptions = {},
): LeanSchemaResult {
  return compileLeanSchema(schema, options).result;
}

function compileLeanSchema(
  schema: z.ZodType,
  options: LeanSchemaOptions,
): { raw: JsonSchemaNode; result: LeanSchemaResult; signatureParts: SignatureParts } {
  const raw = extractZod4JsonSchema(schema);
  const json = simplifyJsonSchema(raw, options.json);
  const signatureParts = renderSignature(raw, options.signature);
  const signature = [...signatureParts.declarations, signatureParts.body].join('\n');

  const rawBytes = byteLength(JSON.stringify(raw));
  const jsonBytes = byteLength(JSON.stringify(json));
  const signatureBytes = byteLength(signature);

  return {
    raw,
    result: {
      json,
      signature,
      stats: {
        rawBytes,
        jsonBytes,
        signatureBytes,
        jsonReductionPct: reductionPct(rawBytes, jsonBytes),
        signatureReductionPct: reductionPct(rawBytes, signatureBytes),
      },
    },
    signatureParts,
  };
}

/**
 * Validates an agent payload against the original, unmodified Zod 4 schema.
 * When `options.mode === 'strict'`, omits `null` on non-nullable optional/defaulted fields
 * produced by OpenAI Structured Outputs before Zod parses.
 * On failure, returns 1-line-per-issue repair directives without echoing raw input values.
 */
export function validateProtocol<TSchema extends z.ZodType>(
  schema: TSchema,
  payload: unknown,
  options?: ValidateOptions,
): ValidationResult<z.output<TSchema>> {
  const normalized =
    options?.mode === 'strict' ? stripStrictNulls(extractZod4JsonSchema(schema), payload) : payload;
  return runZodValidation(schema, normalized);
}

function runZodValidation<TSchema extends z.ZodType>(
  schema: TSchema,
  payload: unknown,
): ValidationResult<z.output<TSchema>> {
  const parsed = schema.safeParse(payload);
  if (parsed.success) {
    return { ok: true, data: parsed.data };
  }

  const issues: ValidationIssue[] = parsed.error.issues.map((issue) => ({
    path: issue.path.length > 0 ? issue.path.map(String).join('.') : '<root>',
    code: issue.code,
    message: issue.message,
  }));

  const lines = issues.map((i) => `- ${i.path}: ${i.message} (${i.code})`);
  return {
    ok: false,
    issues,
    feedback: `Protocol validation failed. Fix these fields:\n${lines.join('\n')}`,
  };
}

/**
 * Registers an agentic tool once from a Zod 4 schema, exposing Lean JSON Schema (`inputSchema`)
 * and a `promptSignature`, while enforcing the original Zod 4 schema at execution time via
 * `call(rawInput)`.
 */
export function createLeanTool<TSchema extends z.ZodType, TOutput = unknown>(
  config: LeanToolConfig<TSchema, TOutput>,
): LeanTool<TSchema, TOutput> {
  const { raw, result, signatureParts } = compileLeanSchema(config.schema, config.options ?? {});
  const isStrict = config.options?.json?.mode === 'strict';
  const { json, stats } = result;
  // Shared `type Name = ...` declarations go above the call line, never inside its parentheses.
  const callLine = `${config.name}(${signatureParts.body})`;
  const promptSignature = [
    ...signatureParts.declarations,
    config.description ? `${callLine} // ${config.description}` : callLine,
  ].join('\n');

  return {
    name: config.name,
    description: config.description,
    inputSchema: json,
    promptSignature,
    stats,
    schema: config.schema,
    async call(rawInput: unknown): Promise<LeanToolCallResult<TOutput>> {
      const normalized = isStrict ? stripStrictNulls(raw, rawInput) : rawInput;
      const checked = runZodValidation(config.schema, normalized);
      if (!checked.ok) {
        return {
          isError: true,
          content: checked.feedback,
          issues: checked.issues,
        };
      }
      const content = await config.handler(checked.data);
      return { isError: false, content };
    },
  };
}
