import { z } from 'zod';
import type { JsonSchemaNode } from './types.js';

/** Internal symbol linking a `toLeanZod()` wrapper back to its original unmodified Zod 4 schema. */
export const ORIGINAL_ZOD_SCHEMA = Symbol.for('@octocodeai/octocode-lean-protocols/original-zod');

/** Type guard checking whether a value is a Zod 4 schema (`_zod` marker + `safeParse`). */
export function isZod4Schema(value: unknown): value is z.ZodType {
  return (
    typeof value === 'object' &&
    value !== null &&
    '_zod' in value &&
    typeof (value as { safeParse?: unknown }).safeParse === 'function'
  );
}

/**
 * Type guard checking whether a plain object is a Zod 4 raw shape (`{ field: z.string() }`),
 * matching the raw-shape shorthand accepted by MCP SDK `registerTool` / `tool`.
 */
export function isZod4RawShape(value: unknown): value is Record<string, z.ZodType> {
  if (typeof value !== 'object' || value === null || isZod4Schema(value)) return false;
  if ('~standard' in value) return false;
  const proto = Object.getPrototypeOf(value);
  if (proto !== Object.prototype && proto !== null) return false;
  const entries = Object.values(value);
  return entries.length > 0 && entries.every(isZod4Schema);
}

/** Returns the underlying unmodified Zod 4 schema if `schema` was wrapped by `toLeanZod()`. */
export function unwrapLeanZod<TSchema extends z.ZodType>(schema: TSchema): TSchema {
  const original = (schema as unknown as Record<symbol, unknown>)[ORIGINAL_ZOD_SCHEMA];
  return (isZod4Schema(original) ? original : schema) as TSchema;
}

/**
 * Runtime guard verifying the input is a Zod 4 schema (`_zod` internal marker).
 * Explicitly rejects Zod v3 schemas (`_def` without `_zod`) and plain values.
 */
export function assertZod4Schema(schema: unknown): asserts schema is z.ZodType {
  if (!isZod4Schema(schema)) {
    throw new TypeError(
      '@octocodeai/octocode-lean-protocols only supports Zod v4 schemas (expected a z.ZodType with `_zod`).',
    );
  }
}

/** Zod 4 string-format constructors whose JSON Schema carries a built-in `pattern`. */
const FORMAT_CONSTRUCTORS = [
  'email', 'uuid', 'uuidv4', 'uuidv6', 'uuidv7', 'guid', 'hostname', 'emoji', 'base64',
  'base64url', 'hex', 'jwt', 'nanoid', 'cuid', 'cuid2', 'ulid', 'xid', 'ksuid', 'ipv4', 'ipv6',
  'mac', 'cidrv4', 'cidrv6', 'e164',
] as const;

/** Precision values Zod 4 accepts for ISO times: `undefined` (any), `-1` (minutes), `0`–`9` digits. */
const ISO_PRECISIONS = [undefined, -1, 0, 1, 2, 3, 4, 5, 6, 7, 8, 9] as const;

let builtinPatterns: Map<string, string> | undefined;

/**
 * Maps every regex Zod 4 emits for a string format to that format's name, built once from Zod's
 * public constructors so it always matches the installed Zod version. Zod writes a built-in regex
 * next to `format`, alone (`z.iso.time()`), or inside `allOf` without `format` once `.regex()` is
 * added; only an exact match counts as built-in, so a custom regex is never mistaken for one.
 */
export function zodBuiltinPatterns(): ReadonlyMap<string, string> {
  if (builtinPatterns) return builtinPatterns;
  const map = new Map<string, string>();
  // `name` covers constructors whose regex Zod emits without a `format` (z.iso.time()).
  const record = (make: () => z.ZodType, name?: string): void => {
    let jsonSchema: JsonSchemaNode;
    try {
      jsonSchema = z.toJSONSchema(make(), { io: 'input', unrepresentable: 'any' });
    } catch {
      return; // option combination this Zod version does not support
    }
    const format = typeof jsonSchema.format === 'string' ? jsonSchema.format : name;
    if (typeof jsonSchema.pattern === 'string' && format) map.set(jsonSchema.pattern, format);
  };
  const constructors = z as unknown as Record<string, unknown>;
  for (const name of FORMAT_CONSTRUCTORS) {
    const make = constructors[name];
    if (typeof make === 'function') record(() => (make as () => z.ZodType)());
  }
  record(() => z.iso.date());
  record(() => z.iso.duration());
  for (const precision of ISO_PRECISIONS) {
    record(() => z.iso.time({ precision }), 'time');
    for (const offset of [false, true]) {
      for (const local of [false, true]) {
        record(() => z.iso.datetime({ precision, offset, local }));
      }
    }
  }
  builtinPatterns = map;
  return map;
}

let patternFormats: ReadonlySet<string> | undefined;

/** Formats for which Zod 4 writes its own `pattern` next to `format`. */
export function zodPatternFormats(): ReadonlySet<string> {
  patternFormats ??= new Set(zodBuiltinPatterns().values());
  return patternFormats;
}

/**
 * Extracts a JSON Schema from a Zod 4 schema using Zod 4's official `z.toJSONSchema()`.
 * Always unwraps `toLeanZod()` wrappers so stats and simplification start from the original
 * unmodified schema.
 */
export function extractZod4JsonSchema(
  schema: z.ZodType,
  io: 'input' | 'output' = 'input',
  target?: string,
): JsonSchemaNode {
  assertZod4Schema(schema);
  const params: Parameters<typeof z.toJSONSchema>[1] = {
    io,
    unrepresentable: 'any',
  };
  if (target) {
    params.target = target as Parameters<typeof z.toJSONSchema>[1] extends { target?: infer T }
      ? T
      : never;
  }
  return z.toJSONSchema(unwrapLeanZod(schema), params);
}
