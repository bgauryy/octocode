// Shared by command help and build-time consumers. No client or validator is needed.
import { asSchema, deref, schemaList } from './json-schema.ts';
import type { JsonSchema } from './spec.js';

export function descriptionText(description: string): string {
  return description.trim().replace(/^<when>([\s\S]*?)<\/when>\s*/, '$1\n').trim();
}

/** Keep a routing sentence intact, including abbreviations such as "e.g. a file". */
export function toolSummary(description: string): string {
  const lead = descriptionText(description).split('\n')[0] ?? '';
  return lead.split(/(?<=[.!?])\s+(?=[^\s\p{Ll}])/u)[0]?.trim() ?? '';
}

/** Only a standalone, explicitly labelled JSON object is a candidate.
 * Each consumer validates it against the tool before rendering a command. */
export function descriptionExample(description: string) {
  const match = /^Example:[ \t]*(\{[^\r\n]*\})[ \t]*$/im.exec(description);
  if (!match?.[1]) return undefined;
  try {
    const input = asSchema(JSON.parse(match[1]));
    return input && { input, line: match[0] };
  } catch {
    return undefined;
  }
}

export function constraints(schema: JsonSchema): string {
  const parts: string[] = [];
  const range = (min: unknown, max: unknown, unit = '') => {
    if (typeof min === 'number' && typeof max === 'number') {
      parts.push((min === max ? String(min) : `${min}..${max}`) + unit);
    } else if (typeof min === 'number') parts.push(`≥${min}${unit}`);
    else if (typeof max === 'number') parts.push(`≤${max}${unit}`);
  };
  range(schema.minimum === Number.MIN_SAFE_INTEGER ? undefined : schema.minimum,
    schema.maximum === Number.MAX_SAFE_INTEGER ? undefined : schema.maximum);
  if (typeof schema.exclusiveMinimum === 'number') parts.push(`>${schema.exclusiveMinimum}`);
  if (typeof schema.exclusiveMaximum === 'number') parts.push(`<${schema.exclusiveMaximum}`);
  range(schema.minItems, schema.maxItems, ' items');
  range(schema.minLength, schema.maxLength, ' chars');
  if (typeof schema.format === 'string') parts.push(schema.format);
  return parts.length ? `(${parts.join(', ')})` : '';
}

/** Short type labels for discovery. The full original schema remains the validation contract. */
export function schemaType(node: JsonSchema, root: JsonSchema, seen = new Set<JsonSchema>()): string {
  const schema = deref(root, node);
  if (seen.has(schema)) return 'json';
  const next = new Set(seen).add(schema);
  const types = (branches: JsonSchema[], operator: string) =>
    [...new Set(branches.map(branch => schemaType(branch, root, next)))].join(operator);
  const alternatives = [...schemaList(schema.anyOf), ...schemaList(schema.oneOf)];
  if (alternatives.length) return types(alternatives, '|');
  const members = schemaList(schema.allOf);
  if (members.length) return types(members, '&');
  if (Array.isArray(schema.type)) return types(schema.type.map(type => ({ type })), '|');
  if (schema.type === 'array') {
    const item = schemaType(asSchema(schema.items) ?? {}, root, next);
    return /[|&]/.test(item) ? `(${item})[]` : `${item}[]`;
  }
  if (schema.type === 'integer') return 'int';
  if (schema.type === 'object') return 'json';
  if (typeof schema.type === 'string') return schema.type;
  if (schema.const === null) return 'null';
  if (schema.const !== undefined) return typeof schema.const;
  if (Array.isArray(schema.enum)) return [...new Set(schema.enum.map(v => v === null ? 'null' : typeof v))].join('|');
  return 'json';
}

/** All possible fields at a schema path, across variants. An empty step enters array items. */
export function fieldSummary(source: unknown, path: readonly string[] = [], requiredOnly = false): string {
  const root = asSchema(source);
  if (!root) return '';
  const fields = new Map<string, Set<string>>();
  const visited = new Map<JsonSchema, Set<number>>();
  const visit = (raw: unknown, depth: number): void => {
    const node = asSchema(raw);
    if (!node) return;
    const schema = deref(root, node);
    const depths = visited.get(schema) ?? new Set<number>();
    if (depths.has(depth)) return;
    visited.set(schema, depths.add(depth));
    for (const keyword of ['anyOf', 'oneOf', 'allOf'])
      for (const branch of schemaList(schema[keyword])) visit(branch, depth);
    const properties = asSchema(schema.properties);
    const key = path[depth];
    if (key !== undefined) {
      visit(key === '' ? schema.items : properties?.[key], depth + 1);
      return;
    }
    for (const [name, field] of Object.entries(properties ?? {})) {
      if (requiredOnly && !(Array.isArray(schema.required) && schema.required.includes(name))) continue;
      const types = fields.get(name) ?? new Set<string>();
      types.add(schemaType(asSchema(field) ?? {}, root));
      fields.set(name, types);
    }
  };
  visit(root, 0);
  const lines: string[] = [];
  let line = '';
  for (const [name, types] of fields) {
    const field = `${name}: ${[...types].join('|')}`;
    if (line && line.length + field.length + 4 > 88) {
      lines.push(line);
      line = '';
    }
    line += (line ? '   ' : '  ') + field;
  }
  if (line) lines.push(line);
  return lines.join('\n');
}
