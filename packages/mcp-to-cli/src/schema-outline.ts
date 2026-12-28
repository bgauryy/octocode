// Nested JSON inputs and results share one outline for field types, descriptions and constraints.
import { asSchema, deref, schemaList } from './json-schema.js';
import type { JsonSchema } from './spec.js';
import { constraints, schemaType } from './presentation.js';
import { shellWord } from './usage.js';

export function aligned(rows: Array<{ head: string; tail: string }>, indent: string): string[] {
  const width = Math.max(1, ...rows.map(row => row.head.length));
  return rows.map(row => `${indent}${row.head.padEnd(width)}   ${row.tail}`.trimEnd());
}

function schemaTail(schema: JsonSchema, required: boolean): string {
  const parts: string[] = [];
  if (typeof schema.description === 'string') {
    const description = schema.description.replace(/\s+/g, ' ').trim();
    if (description) parts.push(description);
  }
  if (schema.const !== undefined) parts.push(typeof schema.const === 'string' ? shellWord(schema.const) : JSON.stringify(schema.const));
  if (Array.isArray(schema.enum)) parts.push(`{${schema.enum.map(value => shellWord(String(value))).join('|')}}`);
  if (required) parts.push('(required)');
  if (Object.prototype.hasOwnProperty.call(schema, 'default')) parts.push(`(default ${JSON.stringify(schema.default)})`);
  const limits = constraints(schema);
  if (limits) parts.push(limits);
  return parts.join(' ');
}

function indentOf(depth: number): string {
  return ' '.repeat(depth);
}

interface OutlineContext { depth: number; ancestors: ReadonlySet<JsonSchema> }

export function outlineLines(schema: JsonSchema, root: JsonSchema, prefix: string,
  context: OutlineContext = { depth: 10, ancestors: new Set() }): string[] {
  const { depth, ancestors } = context;
  const resolved = deref(root, schema);
  if (ancestors.has(resolved)) return [`${indentOf(depth)}${prefix}(recursive)`];
  const seen = new Set(ancestors).add(resolved);
  const members = schemaList(resolved.allOf);
  if (members.length) {
    const base = resolved.properties ? fieldLines(resolved, root, prefix, { depth, ancestors: seen }) : [];
    return [...base, ...members.flatMap(member => outlineLines(member, root, prefix, { depth, ancestors: seen }))];
  }
  const alternatives = [...schemaList(resolved.anyOf), ...schemaList(resolved.oneOf)];
  if (alternatives.length > 0) {
    return alternatives.flatMap((branch, index) => {
      const part = deref(root, branch);
      const { anyOf: _anyOf, oneOf: _oneOf, ...base } = resolved;
      const merged = { ...base, ...part,
        properties: { ...asSchema(resolved.properties), ...asSchema(part.properties) },
        required: [...new Set([...(Array.isArray(resolved.required) ? resolved.required : []),
          ...(Array.isArray(part.required) ? part.required : [])])],
      };
      return [
        `${indentOf(depth)}${prefix}shape ${index + 1}`,
        ...fieldLines(merged, root, prefix, { depth, ancestors: seen }),
      ];
    });
  }
  return fieldLines(resolved, root, prefix, { depth, ancestors: seen });
}

function hasFields(schema: JsonSchema): boolean {
  return Boolean(schema.properties || schema.anyOf || schema.oneOf || schema.allOf);
}

function fieldLines(schema: JsonSchema, root: JsonSchema, prefix: string, context: OutlineContext): string[] {
  const { depth, ancestors } = context;
  const resolved = deref(root, schema);
  if (resolved.type === 'array') {
    const item = deref(root, asSchema(resolved.items) ?? {});
    if (hasFields(item)) return outlineLines(item, root, `${prefix}[ ].`, context);
  }
  const properties = asSchema(resolved.properties);
  if (!properties || !Object.keys(properties).length) {
    const tail = schemaTail(resolved, false);
    return [`${indentOf(depth)}${prefix}${schemaType(resolved, root)}${tail ? `   ${tail}` : ''}`];
  }
  const required = new Set(Array.isArray(resolved.required) ? resolved.required.map(String) : []);
  const rows: Array<{ head: string; tail: string; children: string[] }> = [];
  for (const [key, raw] of Object.entries(properties)) {
    const child = asSchema(raw);
    if (!child) continue;
    const resolvedChild = deref(root, child);
    const word = schemaType(resolvedChild, root);
    const element = resolvedChild.type === 'array'
      ? deref(root, asSchema(resolvedChild.items) ?? {})
      : resolvedChild;
    rows.push({
      head: `${prefix}${key} ${word}`,
      tail: schemaTail({ ...resolvedChild, ...child }, required.has(key)),
      children: hasFields(element)
        ? outlineLines(resolvedChild, root, '', { depth: depth + 2, ancestors })
        : [],
    });
  }
  const rendered = aligned(rows, indentOf(depth));
  return rows.flatMap((row, index) => [rendered[index] ?? '', ...row.children]);
}
