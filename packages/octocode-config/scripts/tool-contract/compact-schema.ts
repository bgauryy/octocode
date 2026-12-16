// Text presentation only. The host and --json keep the original JSON Schema.
// This renderer handles the vocabulary emitted by core, never parses a call.
type Json = Record<string, unknown>;
const object = (value: unknown): value is Json =>
  value !== null && typeof value === 'object' && !Array.isArray(value);

/** Lift one query out of the MCP envelope without losing its reference scope. */
export function queryRow(input: Json): Json {
  const queries = object(input.properties) && input.properties.queries;
  const row = object(queries) && queries.items;
  if (!object(row)) throw new Error('Expected an MCP queries.items schema');
  return input.$defs ? { ...row, $defs: input.$defs } : row;
}

const legend = {
  optional: '? optional',
  default: '= default',
  strict: 'strict forbids extras',
  choices: '| or',
  intersection: '& both',
  array: '[] list',
  range: '[a..b] inclusive',
  exclusive: '( ) exclusive',
  string: '< > format or length',
  declaration: 'type defines an alias',
};
export type SignatureNotation = keyof typeof legend;

export function signatureLegend(
  notations: Iterable<SignatureNotation>
): string {
  const used = new Set(notations);
  return (Object.keys(legend) as SignatureNotation[])
    .filter(key => used.has(key))
    .map(key => legend[key])
    .join(', ');
}

const identifier = /^[a-zA-Z_$][\w$]*$/;
// A new constraint must never silently disappear behind a different keyword
// (for example a maximum next to a $ref). Check each node in its own context.
const numericKeys = [
  'minimum',
  'maximum',
  'exclusiveMinimum',
  'exclusiveMaximum',
];
const constraints = new Map<string, string[]>([
  ['number', numericKeys],
  ['integer', numericKeys],
  [
    'object',
    [
      'properties',
      'required',
      'additionalProperties',
      'propertyNames',
      'minProperties',
      'maxProperties',
    ],
  ],
  ['array', ['items', 'minItems', 'maxItems']],
  ['string', ['format', 'pattern', 'minLength', 'maxLength']],
]);
const operators = ['$ref', 'enum', 'const', 'not', 'anyOf', 'allOf'];

function checkKeywords(node: Json, root: boolean) {
  const operator = operators.find(key => key in node);
  const allowed = new Set(['description', 'default']);
  if (root) {
    allowed.add('$schema');
    allowed.add('$defs');
  }
  if (operator) allowed.add(operator);
  else {
    allowed.add('type');
    for (const key of constraints.get(String(node.type)) ?? [])
      allowed.add(key);
  }
  for (const key of Object.keys(node))
    if (!allowed.has(key)) throw new Error(`Unsupported schema keyword ${key}`);
}

function count(lo: unknown, hi: unknown): string {
  if (typeof lo === 'number') {
    if (lo === hi) return String(lo);
    return typeof hi === 'number' ? `${lo}..${hi}` : `≥${lo}`;
  }
  return typeof hi === 'number' ? `≤${hi}` : '';
}

export function renderSignature(row: Json) {
  const notations = new Set<SignatureNotation>();
  const defs = object(row.$defs) ? row.$defs : {};
  const declarations = new Map<string, string>();
  let nextLabel = 0;
  const labels = new Map<string, string>();
  const shapes = new Map<string, string>();
  for (const [name, schema] of Object.entries(defs)) {
    if (
      object(schema) &&
      (schema.properties ||
        schema.enum ||
        schema.anyOf ||
        (object(schema.items) && schema.items.properties))
    ) {
      shapes.set(JSON.stringify(schema), name);
    }
  }

  // Register the name before descending so self and mutual references terminate.
  // Inline copies of the same definition also use its name.
  function alias(name: string, schema: Json): string {
    const known = labels.get(name);
    if (known) return known;
    let label = name;
    if (!identifier.test(name)) {
      do {
        label = `T${nextLabel++}`;
      } while (Object.hasOwn(defs, label));
    }
    labels.set(name, label);
    notations.add('declaration');
    declarations.set(name, '');
    declarations.set(name, `type ${label} = ${render(schema, 0, true)}`);
    return label;
  }

  function numeric(node: Json): string {
    if (
      ('minimum' in node && 'exclusiveMinimum' in node) ||
      ('maximum' in node && 'exclusiveMaximum' in node)
    )
      throw new Error('Ambiguous numeric bounds in compact help');
    const lo = node.exclusiveMinimum ?? node.minimum;
    const hi = node.exclusiveMaximum ?? node.maximum;
    const left = node.exclusiveMinimum !== undefined;
    const right = node.exclusiveMaximum !== undefined;
    if (typeof lo === 'number' && typeof hi === 'number') {
      notations.add('range');
      if (left || right) notations.add('exclusive');
      return `${left ? '(' : '['}${lo}..${hi}${right ? ')' : ']'}`;
    }
    if (typeof lo === 'number') return (left ? '>' : '≥') + lo;
    if (typeof hi === 'number') return (right ? '<' : '≤') + hi;
    return '';
  }

  function objectType(node: Json, depth: number): string {
    if (object(node.properties) && node.propertyNames !== undefined)
      throw new Error('Unsupported propertyNames alongside named fields');
    const limit = count(node.minProperties, node.maxProperties);
    const rule = limit ? `@rule: ${limit} keys` : '';
    if (!object(node.properties)) {
      // JSON keys are strings even when core publishes only their length.
      const names = node.propertyNames;
      const key = object(names)
        ? render(
            operators.some(k => k in names)
              ? names
              : { type: 'string', ...names },
            depth
          )
        : 'str';
      const value = render(node.additionalProperties ?? true, depth);
      return `Record<${key}, ${value}>${rule ? ` /* ${rule} */` : ''}`;
    }
    const required = new Set(Array.isArray(node.required) ? node.required : []);
    const fields = Object.entries(node.properties).map(([key, field]) => {
      const optional = !required.has(key);
      if (optional) notations.add('optional');
      const name = identifier.test(key) ? key : JSON.stringify(key);
      return `${name}${optional ? '?' : ''}: ${render(field, depth + 1, false, true)}`;
    });
    if (
      object(node.additionalProperties) &&
      Object.keys(node.additionalProperties).length
    )
      fields.push(
        `[other: str]: ${render(node.additionalProperties, depth + 1)}`
      );
    if (rule) fields.push(`// ${rule}`);
    const closed = node.additionalProperties === false;
    if (closed) notations.add('strict');
    const pad = '  '.repeat(depth);
    return [
      closed ? '{ /* strict */' : '{',
      ...fields.map(f => `${pad}  ${f}`),
      `${pad}}`,
    ].join('\n');
  }

  const expanding = new Set<string>();
  function type(node: Json, depth: number): string {
    if (typeof node.$ref === 'string') {
      const match = /^#\/\$defs\/([^/]+)$/.exec(node.$ref);
      const name = match?.[1]?.replaceAll('~1', '/').replaceAll('~0', '~');
      const target = name && Object.hasOwn(defs, name) && defs[name];
      if (!name || !object(target) || expanding.has(name))
        throw new Error(`Unsupported schema reference ${node.$ref}`);
      const shape = shapes.get(JSON.stringify(target));
      if (shape) return alias(shape, target);
      expanding.add(name);
      const text = render(target, depth);
      expanding.delete(name);
      return text;
    }
    if ('const' in node) return JSON.stringify(node.const);
    if (Array.isArray(node.enum)) {
      if (node.enum.length > 1) notations.add('choices');
      return node.enum.map(v => JSON.stringify(v)).join('|');
    }
    if (object(node.not) && !Object.keys(node.not).length) return 'never';
    if ('not' in node) throw new Error('Unsupported schema negation');
    if (Array.isArray(node.anyOf) || Array.isArray(node.allOf)) {
      const union = Array.isArray(node.anyOf);
      const parts = (union ? node.anyOf : node.allOf) as unknown[];
      notations.add(union ? 'choices' : 'intersection');
      return parts
        .map(part => {
          const text = render(part, depth);
          return !union && text.includes('|') ? `(${text})` : text;
        })
        .join(union ? ' | ' : ' & ');
    }
    switch (node.type) {
      case 'object':
        return objectType(node, depth);
      case 'array': {
        notations.add('array');
        const item = render(node.items ?? true, depth);
        const size = count(node.minItems, node.maxItems);
        const suffix = size ? `[${size} item${size === '1' ? '' : 's'}]` : '[]';
        return (/[|&]/.test(item) ? `(${item})` : item) + suffix;
      }
      case 'integer':
      case 'number':
        return (node.type === 'integer' ? 'int' : 'num') + numeric(node);
      case 'string': {
        const length = count(node.minLength, node.maxLength);
        const tags = [
          node.format,
          typeof node.pattern === 'string' && `/${node.pattern}/`,
          length && `len:${length}`,
        ].filter(Boolean);
        if (!tags.length) return 'str';
        notations.add('string');
        return `str<${tags.join(',')}>`;
      }
      case 'boolean':
        return 'bool';
      case 'null':
        return 'null';
      case undefined:
        return 'any';
      default:
        throw new Error(`Unsupported schema type ${JSON.stringify(node.type)}`);
    }
  }

  function render(
    value: unknown,
    depth: number,
    declaration = false,
    field = false
  ): string {
    if (typeof value === 'boolean') return value ? 'any' : 'never';
    if (!object(value)) throw new Error('Invalid query schema');
    checkKeywords(value, value === row);
    const shape = !declaration && shapes.get(JSON.stringify(value));
    if (shape) return alias(shape, value);
    let text = type(value, depth);
    if ('default' in value) {
      notations.add('default');
      text += ` = ${JSON.stringify(value.default)}`;
    }
    const note =
      typeof value.description === 'string' && value.description.trim();
    if (note) text += field ? ` // ${note}` : ` /* ${note} */`;
    return text;
  }

  const body = render(row, 0);
  return { signature: [...declarations.values(), body].join('\n'), notations };
}
