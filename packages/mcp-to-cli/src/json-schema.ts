// Read-only navigation of a JSON Schema: narrow a value to a schema object, list a
// keyword's schemas, and follow local `$ref`s.
import type { JsonSchema } from './spec.js';

/** A plain JSON object (not an array). */
export function isRecord(value: unknown): value is Record<string, unknown> {
  return Boolean(value) && typeof value === 'object' && !Array.isArray(value);
}

/** Any object a JSON pointer can step into (arrays included). */
function isIndexable(value: unknown): value is Record<string, unknown> {
  return Boolean(value) && typeof value === 'object';
}

export function asSchema(value: unknown): JsonSchema | undefined {
  return isRecord(value) ? value : undefined;
}

export function schemaList(value: unknown): JsonSchema[] {
  if (!Array.isArray(value)) return [];
  return value.map(asSchema).filter((item): item is JsonSchema => item !== undefined);
}

export function deref(root: JsonSchema, schema: JsonSchema, seen = new Set<string>()): JsonSchema {
  const ref = schema.$ref;
  if (ref === '#') return root;
  if (typeof ref !== 'string' || !ref.startsWith('#/') || seen.has(ref)) return schema;
  seen.add(ref);
  let cursor: unknown = root;
  let pointer: string;
  try {
    pointer = decodeURIComponent(ref.slice(2));
  } catch {
    return schema;
  }
  for (const segment of pointer.split('/')) {
    const part = segment.replaceAll('~1', '/').replaceAll('~0', '~');
    if (!isIndexable(cursor) || !Object.hasOwn(cursor, part)) return schema;
    cursor = cursor[part];
  }
  const next = asSchema(cursor);
  return next ? deref(root, next, seen) : schema;
}
