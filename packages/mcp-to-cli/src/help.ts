import { stripVTControlCharacters as stripAnsi } from 'node:util';
import { constraints, descriptionExample, descriptionText, toolSummary } from './presentation.js';
import { objectProperties } from './json-schema-flags.js';
import {
  commandJsonSchema,
  parseCommandInput,
  type CliCommand,
  type CliSpec,
  type Flag,
  type JsonSchema,
  type ToolAnnotations,
} from './runtime-spec.js';
import { asSchema, deref, schemaList } from './json-schema.js';
import { aligned, outlineLines } from './schema-outline.js';
import { shellWord, usagePattern } from './usage.js';

export { stripAnsi };

function flagHead(flag: Flag): string {
  const name = `--${flag.name}`;
  if (flag.presence) return name;
  if (flag.kind === 'array') {
    const item = flag.itemKind === 'integer' ? 'int' : flag.itemKind === 'boolean' ? 'bool' : (flag.itemKind ?? 'json');
    return `${name} ${item === 'bool' ? 'bools' : `${item}s`}`;
  }
  const type = flag.kind === 'integer' ? 'int' : flag.kind === 'enum' ? 'string' : flag.kind;
  return `${name} ${type}`;
}

function flagTail(flag: Flag): string {
  const parts: string[] = [];
  if (flag.description) parts.push(flag.description);
  if (flag.kind === 'enum' && flag.enumValues?.length) {
    parts.push(`{${flag.enumValues.map(value => shellWord(String(value))).join('|')}}`);
  }
  if (flag.kind === 'array') parts.push('(repeat or JSON array)');
  if (flag.required) parts.push('(required)');
  if (flag.presence) parts.push('(default false)');
  else if (flag.hasDefault) parts.push(`(default ${JSON.stringify(flag.defaultValue)})`);
  return parts.join(' ');
}

function sampleJson(schema: JsonSchema, root: JsonSchema, ancestors: ReadonlySet<JsonSchema> = new Set()): unknown {
  const resolved = deref(root, schema);
  if (ancestors.has(resolved)) return {};
  const seen = new Set(ancestors).add(resolved);
  if (Array.isArray(resolved.examples) && resolved.examples.length) return resolved.examples[0];
  if (resolved.const !== undefined) return resolved.const;
  if (Object.prototype.hasOwnProperty.call(resolved, 'default') && resolved.type !== 'object' && resolved.type !== 'array') {
    return resolved.default;
  }
  if (Array.isArray(resolved.enum) && resolved.enum.length > 0) return resolved.enum[0];
  const members = schemaList(resolved.allOf);
  if (members.length > 0) {
    // Fold each member's first alternative into one object schema; the sample must satisfy every member.
    const { allOf: _allOf, ...merged } = resolved;
    for (const member of members) {
      const part = schemaList(member.anyOf)[0] ?? schemaList(member.oneOf)[0] ?? member;
      merged.properties = { ...asSchema(merged.properties), ...asSchema(part.properties) };
      merged.required = [...new Set([...(Array.isArray(merged.required) ? merged.required : []), ...(Array.isArray(part.required) ? part.required : [])])];
    }
    return sampleJson(merged, root, seen);
  }
  const alternative = schemaList(resolved.anyOf)[0] ?? schemaList(resolved.oneOf)[0];
  if (alternative) {
    if (!asSchema(resolved.properties) && !asSchema(alternative.properties)) return sampleJson(alternative, root, seen);
    const { anyOf: _anyOf, oneOf: _oneOf, ...base } = resolved;
    return sampleJson({ ...base, ...alternative,
      properties: { ...asSchema(base.properties), ...asSchema(alternative.properties) },
      required: [...new Set([...(Array.isArray(base.required) ? base.required : []), ...(Array.isArray(alternative.required) ? alternative.required : [])])],
    }, root, seen);
  }
  const type = Array.isArray(resolved.type) ? resolved.type.find(item => item !== 'null') : resolved.type;
  if (type === 'array') {
    const items = asSchema(resolved.items);
    return items ? [sampleJson(items, root, seen)] : [];
  }
  if (type === 'object' || asSchema(resolved.properties)) {
    const properties = asSchema(resolved.properties) ?? {};
    const required = Array.isArray(resolved.required) ? resolved.required.map(String) : [];
    const value: Record<string, unknown> = {};
    for (const key of required) {
      const child = asSchema(properties[key]);
      value[key] = child ? sampleJson(child, root, seen) : null;
    }
    return value;
  }
  if (type === 'integer') return Math.max(1, typeof resolved.minimum === 'number' ? Math.ceil(resolved.minimum) : 1);
  if (type === 'number') return typeof resolved.minimum === 'number' ? resolved.minimum : 1.5;
  if (type === 'boolean') return true;
  if (type === 'null') return null;
  return 'value';
}

function shellJson(value: unknown): string {
  const json = JSON.stringify(value);
  if (!json.includes("'")) return `'${json}'`;
  return `"${json.replace(/(["\\$`])/g, '\\$&')}"`;
}

function invocation(spec: CliSpec): string {
  return spec.invocation?.length ? spec.invocation.map(shellWord).join(' ') : shellWord(spec.name);
}

function exampleOf(spec: CliSpec, command: CliCommand, root: JsonSchema, description: string) {
  const described = descriptionExample(description);
  const candidates: unknown[] = Array.isArray(root.examples) ? [...root.examples] : [];
  if (described) candidates.push(described.input);
  if (!Array.isArray(root.examples)) candidates.push(sampleJson(root, root));
  const wrapped = !objectProperties(root);
  for (const candidate of candidates) {
    const input: JsonSchema | undefined = wrapped ? { input: candidate } : asSchema(candidate);
    if (!input || Object.keys(input).some(key => !command.flags.some(flag => flag.property === key))) continue;
    // Validate the values the caller can actually supply. Zod may transform or
    // default them, so the parsed result must never be used to spell the flags.
    try {
      parseCommandInput(command, input);
    } catch {
      continue;
    }
    const parts = [invocation(spec), command.name];
    for (const flag of command.flags) {
      const value = input[flag.property];
      if (value === undefined) continue;
      const name = `--${flag.name}`;
      if (flag.presence) {
        if (value === true) parts.push(name);
        continue;
      }
      const json = flag.kind === 'json' || (Array.isArray(value) &&
        (!value.length || value.some(item => typeof item === 'string' && item.startsWith('['))));
      if (json) {
        parts.push(name, shellJson(value));
        continue;
      }
      for (const item of Array.isArray(value) ? value : [value]) {
        const token = item === 'value' ? '"value"' : shellWord(String(item));
        parts.push(name + (token.startsWith('-') ? '=' : ' ') + token);
      }
    }
    return { text: parts.join(' '), line: candidate === described?.input ? described?.line : undefined };
  }
  return undefined;
}

export interface CommandHelpJson {
  name: string;
  description: string;
  usage: string;
  flags: readonly Flag[];
  schema: JsonSchema;
  inputSchema: JsonSchema;
  title?: string;
  outputSchema?: JsonSchema;
  annotations?: ToolAnnotations;
}

export interface RootHelpJson {
  instructions: string;
  commands: Array<{ name: string; description: string; title?: string }>;
}

function finish(text: string): string {
  const body = text.endsWith('\n') ? text : `${text}\n`;
  return stripAnsi(body);
}

/** One aligned line per flag, each partial flag followed by its schema outline. */
function flagLines(flags: readonly Flag[], root: JsonSchema): string[] {
  if (flags.length === 0) return ['      (none)'];
  const properties = objectProperties(root);
  const rows = flags.map(flag => {
    const schema = properties ? asSchema(properties[flag.property]) ?? {} : root;
    // Conditional branches may define the same input property with different shapes.
    const nested = flag.property === 'input' && (root.oneOf || root.anyOf) ? root : schema;
    return {
      head: flagHead(flag),
      tail: [flagTail(flag), constraints(schema)].filter(Boolean).join(' '),
      children: flag.partial ? outlineLines(nested, root, '') : [],
    };
  });
  const rendered = aligned(rows, '      ');
  return rows.flatMap((row, index) => [rendered[index] ?? '', ...row.children]);
}

function hintLines(annotations: ToolAnnotations | undefined): string[] {
  if (!annotations) return [];
  const lines: string[] = [];
  if (annotations.readOnlyHint !== undefined) lines.push(annotations.readOnlyHint ? 'read-only' : 'writes');
  if (annotations.destructiveHint !== undefined) lines.push(annotations.destructiveHint ? 'destructive' : 'additive');
  if (annotations.idempotentHint !== undefined) lines.push(annotations.idempotentHint ? 'idempotent' : 'not-idempotent');
  if (annotations.openWorldHint !== undefined) lines.push(annotations.openWorldHint ? 'open-world' : 'closed-world');
  return lines;
}

function commandDescription(command: CliCommand): string {
  if (command.description.trim()) return command.description;
  const schema = commandJsonSchema(command);
  return typeof schema.description === 'string' ? schema.description : '';
}

function commandIndexLine(command: CliCommand, width = command.name.length + 1): string {
  const blurb = toolSummary(commandDescription(command));
  const label = command.title && command.title !== command.name ? command.title : '';
  const detail = label && blurb && label !== blurb ? `${label} — ${blurb}` : (blurb || label);
  const name = `${command.name}:`.padEnd(width);
  return detail ? `  ${name}  ${detail}` : `  ${name}`;
}

function commandLines(commands: readonly CliCommand[]): string[] {
  const width = Math.max(1, ...commands.map(command => command.name.length + 1));
  return commands.map(command => commandIndexLine(command, width));
}

export function commandHelp(spec: CliSpec, command: CliCommand): string {
  const root = commandJsonSchema(command);
  const usage = usagePattern(invocation(spec), command.name, command.flags, 88);
  const prose = descriptionText(commandDescription(command));
  const example = exampleOf(spec, command, root, prose);
  const lead = example?.line ? prose.split('\n').filter(line => line !== example.line).join('\n').trim() : prose;
  const lines = lead ? [lead] : [];
  if (command.title && command.title !== lead) lines.push(command.title);
  lines.push('', 'USAGE', `  ${usage}`);
  if (example) lines.push('', 'EXAMPLES', `  $ ${example.text}`);
  lines.push('', 'FLAGS', ...flagLines(command.flags, root));
  if (command.outputSchema) {
    const output = command.outputSchema;
    lines.push('', 'OUTPUT');
    if (typeof output.description === 'string' && output.properties) lines.push(`  ${output.description}`);
    lines.push(...outlineLines(output, output, '', { depth: 6, ancestors: new Set() }));
  }
  const hints = hintLines(command.annotations);
  if (hints.length > 0) lines.push('', 'HINTS', ...hints.map(hint => `  ${hint}`));
  return finish(lines.join('\n'));
}

export function commandHelpJson(spec: CliSpec, command: CliCommand): CommandHelpJson {
  const schema = commandJsonSchema(command);
  return {
    name: command.mcpName ?? command.name,
    description: command.description,
    usage: usagePattern(invocation(spec), command.name, command.flags),
    flags: command.flags,
    schema,
    inputSchema: schema,
    ...(command.title ? { title: command.title } : {}),
    ...(command.outputSchema ? { outputSchema: command.outputSchema } : {}),
    ...(command.annotations ? { annotations: command.annotations } : {}),
  };
}

function overviewLines(spec: CliSpec): string[] {
  return [
    spec.instructions,
    '',
    'USAGE',
    `  ${invocation(spec)} <command> [flags]`,
    '',
    'COMMANDS',
    ...commandLines(spec.commands),
  ];
}

export function defaultOutput(spec: CliSpec): string {
  return finish(overviewLines(spec).join('\n'));
}

export function rootHelp(spec: CliSpec): string {
  const lines = [
    ...overviewLines(spec),
    '',
    'FLAGS',
    ...aligned([
      { head: '-h, --help', tail: 'Show help for command' },
      { head: '--version', tail: 'Show version' },
      { head: '--json', tail: 'Print JSON' },
      { head: '--no-input', tail: 'Do not read stdin' },
      { head: '--no-color', tail: 'Strip color' },
    ], '      '),
    ...(spec.commands[0]
      ? ['', 'EXAMPLES', `  $ ${invocation(spec)} ${spec.commands[0].name} --help`]
      : []),
    '',
    'LEARN MORE',
    `  Use '${invocation(spec)} <command> --help' for more information about a command.`,
  ];
  return finish(lines.join('\n'));
}

export function rootHelpJson(spec: CliSpec): RootHelpJson {
  return {
    instructions: spec.instructions,
    commands: spec.commands.map(command => ({
      name: command.name,
      description: command.description,
      ...(command.title ? { title: command.title } : {}),
    })),
  };
}
