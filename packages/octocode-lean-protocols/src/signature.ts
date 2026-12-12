import {
  analyzeLocalDefs,
  classifyStringPatterns,
  detectDiscriminatedUnion,
  extractRules,
  formatCountBounds,
  formatLengthBounds,
  formatNumericBounds,
  isPlainObject,
  resolveRefName,
} from './simplify.js';
import type { JsonSchemaNode, SignatureOptions } from './types.js';

/**
 * A notation a rendered signature uses; `signatureLegend` explains only these.
 * `lineDescription` and `lineRule` are the `//` comments of `multiline` objects.
 */
export type SignatureNotation =
  | 'optional'
  | 'default'
  | 'format'
  | 'stringTags'
  | 'range'
  | 'array'
  | 'choices'
  | 'intersection'
  | 'switch'
  | 'declaration'
  | 'rule'
  | 'lineRule'
  | 'description'
  | 'lineDescription'
  | 'strict';

/** Each legend entry, in legend order, with the notations it explains. */
const LEGEND_ENTRIES: ReadonlyArray<{
  notations: readonly SignatureNotation[];
  text: (used: ReadonlySet<SignatureNotation>) => string;
}> = [
  { notations: ['optional'], text: () => 'key?: optional' },
  { notations: ['default'], text: () => '= v default' },
  { notations: ['format'], text: () => 'str<email> format' },
  { notations: ['stringTags'], text: () => 'str</re/,len:2..20> regex and length' },
  { notations: ['range'], text: () => 'int[1..50] range, (0..1) exclusive' },
  { notations: ['array'], text: () => 'T[] array, T[1..5 items] its size' },
  { notations: ['choices'], text: () => '"a" | "b" choices' },
  { notations: ['intersection'], text: () => 'A & B: meets both' },
  {
    notations: ['switch'],
    text: () => '@switch(k) | "tag" => {...}: set k to the tag and put that variant\'s fields beside it',
  },
  { notations: ['declaration'], text: () => 'type Name = ...: shared shape' },
  {
    notations: ['rule', 'lineRule'],
    text: (used) => `${commentForms(used, 'lineRule', 'rule', '@rule: ...')} cross-field rule`,
  },
  {
    notations: ['description', 'lineDescription'],
    text: (used) => `${commentForms(used, 'lineDescription', 'description', '')} description`,
  },
  { notations: ['strict'], text: () => '/* strict */ no other keys' },
];

/** The comment forms `used` holds for one kind of note: a line comment, a block comment or both. */
function commentForms(
  used: ReadonlySet<SignatureNotation>,
  line: SignatureNotation,
  block: SignatureNotation,
  body: string,
): string {
  const inner = body ? ` ${body} ` : ' ';
  const forms = [
    ...(used.has(line) ? [`//${inner.trimEnd()}`] : []),
    ...(used.has(block) ? [`/*${inner}*/`] : []),
  ];
  return forms.join(' or ');
}

/** The notations a single-line signature without `showStrict` can use. */
const SINGLE_LINE_NOTATIONS: readonly SignatureNotation[] = [
  'optional',
  'default',
  'format',
  'stringTags',
  'range',
  'array',
  'choices',
  'intersection',
  'switch',
  'declaration',
  'rule',
  'description',
];

/**
 * The legend for the notations a signature uses (`SignatureParts.notations`):
 * one entry per notation, in legend order, so a reader learns only what it reads.
 * Without `notations`, the legend of every single-line notation: `SIGNATURE_LEGEND`.
 */
export function signatureLegend(notations: Iterable<SignatureNotation> = SINGLE_LINE_NOTATIONS): string {
  const used = new Set(notations);
  return LEGEND_ENTRIES.filter((entry) => entry.notations.some((n) => used.has(n)))
    .map((entry) => entry.text(used))
    .join(' · ');
}

/**
 * Compact 1-line legend explaining the TypeScript-like `signature` notation to an LLM.
 * Include once in your system prompt or tool-discovery header when serving `signature` / `promptSignature`.
 */
export const SIGNATURE_LEGEND = signatureLegend();

function formatStringTags(node: JsonSchemaNode, used: Set<SignatureNotation>): string {
  // Formats first (Zod built-in regexes count as their format), then custom regexes.
  const { formats, regexes } = classifyStringPatterns(node);
  const tags: string[] = [...formats, ...regexes.map((regex) => `/${regex}/`)];

  const len = formatLengthBounds(node);
  if (len) tags.push(len);
  if (formats.length > 0) used.add('format');
  if (regexes.length > 0 || len) used.add('stringTags');

  return tags.length > 0 ? `<${tags.join(',')}>` : '';
}

function formatNumberSuffix(node: JsonSchemaNode, used: Set<SignatureNotation>): string {
  const range = formatNumericBounds(node);
  const divisors = new Set([node.multipleOf]);
  if (Array.isArray(node.allOf))
    for (const part of node.allOf) {
      if (isPlainObject(part)) divisors.add(part.multipleOf);
    }
  const step = [...divisors]
    .filter((n) => typeof n === 'number')
    .map((n) => `%${n}`)
    .join(',');
  if (range || step) used.add('range');
  if (range && step) {
    return `${range}(${step})`;
  }
  if (range) return range;
  if (step) return `(${step})`;
  return '';
}

/** An object's key-count bounds (`minProperties` / `maxProperties`) as one rule. */
function keyCountRules(node: JsonSchemaNode): string[] {
  const min =
    typeof node.minProperties === 'number' && node.minProperties > 0 ? node.minProperties : undefined;
  const max = typeof node.maxProperties === 'number' ? node.maxProperties : undefined;
  const keys = (count: number) => `${count} key${count === 1 ? '' : 's'}`;
  if (min !== undefined && max !== undefined) {
    return [min === max ? `exactly ${keys(min)}` : `${min}..${keys(max)}`];
  }
  if (min !== undefined) return [`at least ${keys(min)}`];
  if (max !== undefined) return [`at most ${keys(max)}`];
  return [];
}

/** A variant's key-count bounds without its discriminator, which the signature writes as the tag. */
function besideKey(node: JsonSchemaNode): JsonSchemaNode {
  const less = (count: unknown) => (typeof count === 'number' ? Math.max(0, count - 1) : undefined);
  return { minProperties: less(node.minProperties), maxProperties: less(node.maxProperties) };
}

/** A schema's canonical text, its references as written. */
const statedText = (node: JsonSchemaNode): string => canonical(node, (ref) => ref);

/** What a schema says beside its type. */
function notesOf({ description, default: value }: JsonSchemaNode): JsonSchemaNode {
  return {
    ...(description !== undefined ? { description } : {}),
    ...(value !== undefined ? { default: value } : {}),
  };
}

/** Whether an `allOf` part contributes fields or rules to one merged object. */
function holdsFields(node: JsonSchemaNode): boolean {
  return (
    node.type === 'object' ||
    ['properties', 'required', 'rule', 'rules', 'minProperties', 'maxProperties'].some((key) => key in node)
  );
}

/** A type name a reader takes for a name: `$defs` keys such as `0` would read as literals. */
const IDENTIFIER = /^[A-Za-z_$][\w$]*$/;

/**
 * A `propertyNames` schema as a key type: a property name is a string, so one that states only
 * string constraints (`maxLength`) is a constrained `str`, never `any`.
 */
function asKey(node: JsonSchemaNode): JsonSchemaNode {
  const typed = ['type', '$ref', 'enum', 'const', 'anyOf', 'oneOf', 'allOf', 'not'].some(
    (key) => node[key] !== undefined,
  );
  return typed ? node : { type: 'string', ...node };
}

/**
 * The rule a union of bare `required` lists states (`{path, content}` with
 * `oneOf: [{required: ["path"]}, {required: ["content"]}]`), or none for any other union.
 */
function requiredRule(branches: readonly unknown[], exactlyOne: boolean): string | undefined {
  const sets: string[] = [];
  for (const branch of branches) {
    if (!isPlainObject(branch) || !Array.isArray(branch.required)) return undefined;
    const others = Object.keys(branch).filter((key) => !['required', 'description', 'title'].includes(key));
    if (others.some((key) => key !== 'type' || branch.type !== 'object')) return undefined;
    sets.push(branch.required.join(' + '));
  }
  return `needs ${exactlyOne ? 'exactly one' : 'at least one'} of: ${sets.join(' | ')}`;
}

/** Keywords whose strictest value holds when several schemas constrain one value. */
const LOWER_BOUNDS = ['minimum', 'exclusiveMinimum', 'minLength', 'minItems'];
const UPPER_BOUNDS = ['maximum', 'exclusiveMaximum', 'maxLength', 'maxItems'];

/**
 * `allOf` parts that all constrain one scalar (`{type: "string", minLength: 1}` and
 * `{pattern: ...}`) as that scalar, or none when a part holds fields or names a shape.
 * The patterns stay in `allOf`, where `classifyStringPatterns` reads them.
 */
function mergedScalar(node: JsonSchemaNode, parts: readonly JsonSchemaNode[]): JsonSchemaNode | undefined {
  const all = [node, ...parts];
  const type = all.find((part) => part.type !== undefined)?.type;
  const composed = ['properties', '$ref', 'anyOf', 'oneOf', 'additionalProperties', 'propertyNames'];
  if (
    type === undefined ||
    type === 'object' ||
    type === 'array' ||
    all.some((part) => part.type !== undefined && part.type !== type) ||
    parts.filter((part) => 'enum' in part || 'const' in part).length > 1
  )
    return undefined;
  if (all.some((part) => composed.some((key) => key in part))) return undefined;
  if (parts.some((part) => Array.isArray(part.allOf))) return undefined;
  const merged: JsonSchemaNode = Object.assign({}, ...[...parts].reverse(), node, { type });
  const numbers = (key: string) => all.map((part) => part[key]).filter((value) => typeof value === 'number');
  for (const key of LOWER_BOUNDS) if (numbers(key).length > 0) merged[key] = Math.max(...numbers(key));
  for (const key of UPPER_BOUNDS) if (numbers(key).length > 0) merged[key] = Math.min(...numbers(key));
  merged.allOf = parts;
  return merged;
}

/**
 * An array's size after its item type: `[]`, `[2 items]`, `[1..5 items]`, `[≥1 items]` or
 * `[≤50 items]` (a side left out is no claim). The unit is stated: `str[≤50]` reads as a string
 * of up to 50 characters, and `int[1..5]` is a range.
 */
function formatArrayBounds(node: JsonSchemaNode): string {
  const count = formatCountBounds(
    typeof node.minItems === 'number' ? node.minItems : undefined,
    typeof node.maxItems === 'number' ? node.maxItems : undefined,
  );
  return count === null ? '[]' : `[${count} ${count === '1' ? 'item' : 'items'}]`;
}

/**
 * Compiles a Draft-07 or Draft 2020-12 JSON Schema (raw or simplified) into an
 * ultra-dense TypeScript-like signature DSL (`TS-Compact`) for agent prompts and CLIs.
 *
 * Cyclic `$defs`, and shared ones a name makes the text shorter for, are hoisted as
 * `type Name = ...` declarations instead of repeated inline.
 */
export function toAgentSignature(root: JsonSchemaNode, options: SignatureOptions = {}): string {
  const { declarations, body } = renderSignature(root, options);
  return [...declarations, body].join('\n');
}

/**
 * A signature split into its hoisted `type Name = ...` lines and the body that uses them,
 * with the notations both use (for `signatureLegend`), in legend order.
 */
export interface SignatureParts {
  declarations: string[];
  body: string;
  notations: SignatureNotation[];
}

/** Keys whose values are data (compared as written), and keys whose values map names to schemas. */
const DATA_KEYS = new Set(['default', 'const', 'enum', 'examples']);
const SCHEMA_MAP_KEYS = new Set(['properties', 'patternProperties', 'dependentSchemas']);

type Reading = 'schema' | 'map' | 'data';

/**
 * A schema's canonical text: keys sorted, nested `$defs` left out, each `$ref` written as `nameOf`
 * names it. Two schemas with one text state one shape, notes included.
 */
function canonical(node: unknown, nameOf: (ref: string) => string, reading: Reading = 'schema'): string {
  if (Array.isArray(node)) return `[${node.map((item) => canonical(item, nameOf, reading)).join(',')}]`;
  if (!isPlainObject(node)) return JSON.stringify(node) ?? 'null';
  const parts: string[] = [];
  for (const key of Object.keys(node).sort()) {
    if (reading === 'schema' && (key === '$defs' || key === 'definitions')) continue;
    const value = node[key];
    const next: Reading =
      reading === 'data'
        ? 'data'
        : reading === 'map'
          ? 'schema'
          : DATA_KEYS.has(key)
            ? 'data'
            : SCHEMA_MAP_KEYS.has(key)
              ? 'map'
              : 'schema';
    const text =
      reading === 'schema' && key === '$ref' && typeof value === 'string'
        ? JSON.stringify(nameOf(value))
        : canonical(value, nameOf, next);
    parts.push(`${JSON.stringify(key)}:${text}`);
  }
  return `{${parts.join(',')}}`;
}

/** Every schema directly under `node` (not `node` itself, not nested `$defs`), with the field it types. */
function childSchemas(node: JsonSchemaNode): Array<{ child: JsonSchemaNode; field?: string }> {
  const children: Array<{ child: JsonSchemaNode; field?: string }> = [];
  for (const [key, value] of Object.entries(node)) {
    if (key === '$defs' || key === 'definitions' || DATA_KEYS.has(key)) continue;
    if (SCHEMA_MAP_KEYS.has(key) && isPlainObject(value)) {
      for (const [field, child] of Object.entries(value))
        if (isPlainObject(child)) children.push({ child, field });
    } else if (Array.isArray(value)) {
      for (const child of value) if (isPlainObject(child)) children.push({ child });
    } else if (isPlainObject(value)) {
      children.push({ child: value });
    }
  }
  return children;
}

/** A bare scalar, or a list of them, without a note: its type is as short to read as any name for it. */
function isPlainType(node: JsonSchemaNode): boolean {
  if (node.enum !== undefined || node.const !== undefined || node.description) return false;
  if (node.type === 'array') return isPlainObject(node.items) && isPlainType(node.items);
  return ['string', 'integer', 'number', 'boolean'].includes(node.type as string);
}

const capitalized = (text: string) => text.charAt(0).toUpperCase() + text.slice(1);

/**
 * The shapes a signature can declare once: `$defs` entries that state one shape (recursive ones
 * included) count as one, and an inline copy of a shape is a use of it. `recursive` shapes need a
 * declaration; `repeated` ones map to how often they are used. `fields` holds the field each shape
 * is first used for.
 */
function sharedShapes(root: JsonSchemaNode, defs: Record<string, JsonSchemaNode>) {
  const names = Object.keys(defs);
  // Coarsest partition where every member states the same shape over the same partition:
  // start from one class and split by canonical text until no class splits.
  let classOf = new Map(names.map((name) => [name, '0']));
  const textOf = (node: unknown, classes: Map<string, string>) =>
    canonical(node, (ref) => {
      const target = classes.get(resolveRefName(ref));
      return target === undefined ? ref : `#${target}`;
    });
  for (;;) {
    const ids = new Map<string, string>();
    const next = new Map<string, string>();
    for (const name of names) {
      const text = textOf(defs[name], classOf);
      if (!ids.has(text)) ids.set(text, String(ids.size));
      next.set(name, ids.get(text)!);
    }
    const stable = ids.size === new Set(classOf.values()).size;
    classOf = next;
    if (stable || names.length === 0) break;
  }

  // Each class is named by its first entry.
  const firstOf = new Map<string, string>();
  for (const name of names) if (!firstOf.has(classOf.get(name)!)) firstOf.set(classOf.get(name)!, name);
  const repOf = (name: string): string => firstOf.get(classOf.get(name) ?? '') ?? name;
  const shapes = new Map<string, string>();
  for (const name of new Set(names.map(repOf))) shapes.set(textOf(defs[name], classOf), name);

  // The declared shape a non-`$ref` node restates, if any.
  const matches = new WeakMap<JsonSchemaNode, string | null>();
  const matchOf = (node: JsonSchemaNode): string | undefined => {
    if (typeof node.$ref === 'string' || shapes.size === 0) return undefined;
    let found = matches.get(node);
    if (found === undefined) {
      found = shapes.get(textOf(node, classOf)) ?? null;
      matches.set(node, found);
    }
    return found ?? undefined;
  };
  // The declared shape a node refers to or restates.
  const shapeOf = (node: JsonSchemaNode): string | undefined => {
    if (typeof node.$ref === 'string') {
      const name = resolveRefName(node.$ref);
      return name in defs ? repOf(name) : undefined;
    }
    return matchOf(node);
  };

  // Uses of each shape and the shapes each one uses, read where the signature renders them:
  // the root and each shape's own body, never inside a use that names a shape.
  const uses = new Map<string, number>();
  const fields = new Map<string, string>();
  const edges = new Map<string, Set<string>>();
  const walk = (node: JsonSchemaNode, from?: string, field?: string, isTop = false): void => {
    const shape = isTop ? undefined : shapeOf(node);
    if (shape !== undefined) {
      uses.set(shape, (uses.get(shape) ?? 0) + 1);
      if (field !== undefined && !fields.has(shape)) fields.set(shape, field);
      if (from !== undefined) edges.get(from)!.add(shape);
      return;
    }
    for (const next of childSchemas(node)) walk(next.child, from, next.field ?? field);
  };
  walk(root, undefined, undefined, true);
  for (const name of shapes.values()) {
    edges.set(name, new Set());
    walk(defs[name]!, name, undefined, true);
  }
  const cyclic = (start: string): boolean => {
    const seen = new Set<string>();
    const stack = [...(edges.get(start) ?? [])];
    while (stack.length > 0) {
      const at = stack.pop()!;
      if (at === start) return true;
      if (seen.has(at)) continue;
      seen.add(at);
      stack.push(...(edges.get(at) ?? []));
    }
    return false;
  };
  const recursive = new Set([...shapes.values()].filter(cyclic));
  const repeated = new Map(
    [...uses].filter(([name, count]) => count >= 2 && !recursive.has(name) && !isPlainType(defs[name]!)),
  );
  return { repOf, shapeOf, recursive, repeated, fields };
}

export function renderSignature(root: JsonSchemaNode, options: SignatureOptions = {}): SignatureParts {
  const multiline = options.multiline ?? false;
  const includeDescriptions = options.includeDescriptions ?? true;
  const includeRules = options.includeRules ?? true;
  const showStrict = options.showStrict ?? false;

  const { defs } = analyzeLocalDefs(root);
  const { repOf, shapeOf, recursive, repeated, fields: firstField } = sharedShapes(root, defs);
  // The shapes declared once: recursive ones, and repeated ones a name makes shorter (below).
  const hoistedDefs = new Set(recursive);
  // The declared shape a node renders as by name, if it is one.
  const hoistedOf = (node: JsonSchemaNode): string | undefined => {
    const shape = shapeOf(node);
    return shape !== undefined && hoistedDefs.has(shape) ? shape : undefined;
  };
  // A use of a declared shape whose note its declaration already states.
  const restated = (node: JsonSchemaNode): boolean => {
    const shape = hoistedOf(node);
    const note = (value: unknown) => (typeof value === 'string' ? value.trim() : '');
    return (
      shape !== undefined &&
      note(node.description) !== '' &&
      note(node.description) === note(defs[shape]!.description)
    );
  };

  // A declared shape's name: its `$defs` key, or, where that is no identifier (`0`), what the
  // shape holds (`MinMax` for `{min, max}`), else the field it is first used for.
  const taken = new Set(Object.keys(defs).filter((name) => IDENTIFIER.test(name)));
  const labels = new Map<string, string>();
  const label = (name: string): string => {
    let made = labels.get(name);
    if (made !== undefined) return made;
    if (IDENTIFIER.test(name)) made = name;
    else {
      const keys = isPlainObject(defs[name]!.properties) ? Object.keys(defs[name]!.properties) : [];
      const field = firstField.get(name);
      const names = [
        ...(keys.length >= 1 && keys.length <= 3 ? [keys.map(capitalized).join('')] : []),
        ...(field === undefined ? [] : [capitalized(field)]),
        `T${name.replace(/[^\w$]/g, '_')}`,
      ].filter((candidate) => IDENTIFIER.test(candidate));
      made = names.find((candidate) => !taken.has(candidate)) ?? `${names.at(-1)}_`;
      while (taken.has(made)) made = `${made}_`;
      taken.add(made);
    }
    labels.set(name, made);
    return made;
  };

  // Scalars merged from `allOf` parts: their `allOf` holds only patterns by then.
  const scalars = new WeakSet<JsonSchemaNode>();
  const usedHoistedDefs = new Set<string>();
  const used = new Set<SignatureNotation>();

  // What a node says beside its type: its own value, else that of the shape it refers to, unless
  // (a note) that shape's declaration states it.
  const stated = (node: JsonSchemaNode, key: 'description' | 'default'): unknown => {
    const seen = new Set<JsonSchemaNode>();
    let at: JsonSchemaNode | undefined = node;
    while (at !== undefined && !seen.has(at)) {
      if (at[key] !== undefined) return at[key];
      seen.add(at);
      if (typeof at.$ref !== 'string') return undefined;
      if (key === 'description' && hoistedOf(at) !== undefined) return undefined;
      at = defs[resolveRefName(at.$ref)];
    }
    return undefined;
  };
  const noteText = (node: JsonSchemaNode): string => {
    const note = includeDescriptions ? stated(node, 'description') : undefined;
    return typeof note === 'string' ? note.trim() : '';
  };

  // A schema's own note where no field carries it: the root, a declaration, a union member.
  const noteOf = (node: JsonSchemaNode): string => {
    const note = noteText(node);
    if (!note) return '';
    used.add('description');
    return ` /* ${note} */`;
  };
  // A field's note: `/* */` on one line, `//` at the end of a multiline field.
  const fieldNote = (node: JsonSchemaNode): string => {
    const note = noteText(node);
    if (!note || restated(node)) return '';
    used.add(multiline ? 'lineDescription' : 'description');
    return multiline ? ` // ${note}` : ` /* ${note} */`;
  };
  const defaultOf = (node: JsonSchemaNode): string => {
    const value = stated(node, 'default');
    if (value === undefined) return '';
    used.add('default');
    return ` = ${JSON.stringify(value)}`;
  };
  // The types written as `A | B` or `A & B` at their own level, so that `[]` and `&` take them in
  // parentheses: the text alone does not say (a pattern, a note or a literal may hold a `|`).
  const joined = new Set<string>();
  const join = (types: readonly string[], by: ' | ' | ' & '): string => {
    const type = types.join(by);
    if (types.length > 1) joined.add(type);
    return type;
  };
  const operand = (type: string): string => (joined.has(type) ? `(${type})` : type);

  // A subschema may be `true` (any value) or `false` (none).
  const renderAny = (schema: unknown, indent: number, seenRefs: Set<string>): string =>
    isPlainObject(schema) ? render(schema, indent, seenRefs) : schema === false ? 'never' : 'any';

  const optionalMark = (required: boolean): string => {
    if (required) return '';
    used.add('optional');
    return '?';
  };

  function render(node: JsonSchemaNode, indent: number, seenRefs: Set<string>, asItself = false): string {
    // 1. Local $ref with cost-aware hoisting and cycle detection
    if (typeof node.$ref === 'string') {
      const name = resolveRefName(node.$ref);
      const refName = name in defs ? repOf(name) : name;
      const target = defs[refName];
      if (target) {
        if (hoistedDefs.has(refName)) {
          usedHoistedDefs.add(refName);
          return label(refName);
        }
        if (!seenRefs.has(refName)) {
          const nextSeen = new Set(seenRefs);
          nextSeen.add(refName);
          return render(target, indent, nextSeen);
        }
      }
      return refName;
    }

    // An inline copy of a declared shape: its name.
    const restates = asItself ? undefined : hoistedOf(node);
    if (restates !== undefined) {
      usedHoistedDefs.add(restates);
      return label(restates);
    }

    // 2. Forbidden / never (`{ "not": {} }`, emitted by Zod 4 `z.never()`)
    if (isPlainObject(node.not) && Object.keys(node.not).length === 0) {
      return 'never';
    }

    // 3. Const literal
    if (node.const !== undefined) {
      return JSON.stringify(node.const);
    }

    // 3. Enum literals
    if (Array.isArray(node.enum)) {
      if (node.enum.length > 1) used.add('choices');
      return join(
        node.enum.map((v) => JSON.stringify(v)),
        ' | ',
      );
    }

    // 4. allOf (object intersection vs primitive constraints): a declared shape by its name
    // (`Name & {...}`), every other part's fields merged into one object.
    if (Array.isArray(node.allOf) && !scalars.has(node)) {
      const parts = node.allOf.filter(isPlainObject);
      const scalar = mergedScalar(node, parts);
      if (scalar !== undefined) {
        scalars.add(scalar);
        return render(scalar, indent, seenRefs, true);
      }
      const named: string[] = [];
      const mergedProps: Record<string, unknown> = Object.create(null);
      const mergedReq = new Set<string>();
      let closed = node.additionalProperties === false;
      const rules: string[] = [];
      // The node's own fields hold beside its parts' fields.
      const { allOf: _parts, ...own } = node;
      for (const part of [...parts, own]) {
        if (part !== own && hoistedOf(part) !== undefined) {
          named.push(render(part, indent, seenRefs));
          continue;
        }
        const resolved =
          typeof part.$ref === 'string' && defs[resolveRefName(part.$ref)]
            ? defs[repOf(resolveRefName(part.$ref))]!
            : part;
        // A part that is a union, or no object at all, is an operand of its own.
        if (Array.isArray(resolved.oneOf) || Array.isArray(resolved.anyOf) || !holdsFields(resolved)) {
          if (part !== own) named.push(operand(render(resolved, indent, seenRefs)));
          continue;
        }
        closed ||= resolved.additionalProperties === false;
        if (part !== own) rules.push(...extractRules(resolved), ...keyCountRules(resolved));
        if (isPlainObject(resolved.properties)) {
          for (const [pk, pv] of Object.entries(resolved.properties)) {
            const before = mergedProps[pk];
            // One field in two parts keeps what each says of it.
            mergedProps[pk] =
              isPlainObject(before) && isPlainObject(pv) && statedText(before) !== statedText(pv)
                ? { ...notesOf(before), ...notesOf(pv), allOf: [before, pv] }
                : pv;
          }
        }
        if (Array.isArray(resolved.required)) {
          for (const rk of resolved.required) {
            if (typeof rk === 'string') mergedReq.add(rk);
          }
        }
      }
      const merged: JsonSchemaNode = {
        type: 'object',
        properties: mergedProps,
        required: [...mergedReq],
        rules: [...extractRules(node), ...rules],
        ...(node.minProperties !== undefined ? { minProperties: node.minProperties } : {}),
        ...(node.maxProperties !== undefined ? { maxProperties: node.maxProperties } : {}),
        ...(closed ? { additionalProperties: false } : {}),
      };
      if (named.length === 0) return renderObject(merged, indent, seenRefs);
      used.add('intersection');
      const adds =
        Object.keys(mergedProps).length > 0 ||
        mergedReq.size > 0 ||
        extractRules(merged).length + keyCountRules(merged).length > 0;
      return join([...named, ...(adds ? [renderObject(merged, indent, seenRefs)] : [])], ' & ');
    }

    // 5. anyOf / oneOf (nullable collapse + discriminated @switch + general union)
    const unionBranches = Array.isArray(node.oneOf)
      ? node.oneOf
      : Array.isArray(node.anyOf)
        ? node.anyOf
        : null;
    if (unionBranches && isPlainObject(node.properties) && Object.keys(node.properties).length > 0) {
      // The node's own fields hold whichever branch does.
      const { oneOf, anyOf: _anyOf, ...own } = node;
      const rule = requiredRule(unionBranches, Array.isArray(oneOf));
      if (rule !== undefined)
        return renderObject(
          { ...own, rules: [...extractRules(node), rule], rule: undefined },
          indent,
          seenRefs,
        );
      used.add('intersection');
      const union: JsonSchemaNode = Array.isArray(oneOf) ? { oneOf } : { anyOf: unionBranches };
      return join(
        [renderObject(own, indent, seenRefs), operand(render(union, indent, seenRefs, true))],
        ' & ',
      );
    }
    if (unionBranches) {
      if (unionBranches.length === 2) {
        const nullBranch = unionBranches.find((b) => isPlainObject(b) && b.type === 'null');
        const mainBranch = unionBranches.find((b) => isPlainObject(b) && b.type !== 'null');
        if (nullBranch && isPlainObject(mainBranch)) {
          used.add('choices');
          return join([render(mainBranch, indent, seenRefs), 'null'], ' | ');
        }
      }

      const disc = detectDiscriminatedUnion(unionBranches);
      if (disc) {
        used.add('switch');
        return renderDiscriminatedUnion(disc, indent, seenRefs);
      }

      if (unionBranches.length > 1) used.add('choices');
      return join(
        unionBranches.map((b) => {
          const note = isPlainObject(b) && !restated(b) ? noteOf(b) : '';
          const type = renderAny(b, indent, seenRefs);
          return note === '' ? type : `${operand(type)}${note}`;
        }),
        ' | ',
      );
    }

    // 6. Type-based rendering
    const rawTypes = Array.isArray(node.type)
      ? node.type.filter((x): x is string => typeof x === 'string')
      : typeof node.type === 'string'
        ? [node.type]
        : [];

    if (rawTypes.length === 0) {
      if (isPlainObject(node.properties)) return renderObject(node, indent, seenRefs);
      if (Array.isArray(node.prefixItems)) return renderTuple(node, indent, seenRefs);
      return 'any';
    }

    const isNullable = rawTypes.includes('null');
    const nonNullTypes = rawTypes.filter((t) => t !== 'null');

    if (nonNullTypes.length === 0) {
      return 'null';
    }

    const renderedParts = nonNullTypes.map((primary) => renderPrimaryType(primary, node, indent, seenRefs));
    if (renderedParts.length > 1 || isNullable) used.add('choices');
    return join(isNullable ? [...renderedParts, 'null'] : renderedParts, ' | ');
  }

  function renderPrimaryType(
    primary: string,
    node: JsonSchemaNode,
    indent: number,
    seenRefs: Set<string>,
  ): string {
    switch (primary) {
      case 'string':
        return `str${formatStringTags(node, used)}`;
      case 'integer':
        return `int${formatNumberSuffix(node, used)}`;
      case 'number':
        return `num${formatNumberSuffix(node, used)}`;
      case 'boolean':
        return 'bool';
      case 'array':
        // Draft-07 writes a tuple as a list of `items` and its rest as `additionalItems`.
        if (Array.isArray(node.items)) {
          return renderTuple(
            { ...node, prefixItems: node.items, items: node.additionalItems },
            indent,
            seenRefs,
          );
        }
        if (Array.isArray(node.prefixItems) || node.items === false) {
          return renderTuple(node, indent, seenRefs);
        }
        return renderArray(node, indent, seenRefs);
      case 'object':
        return renderObject(node, indent, seenRefs);
      default:
        return 'any';
    }
  }

  function renderArray(node: JsonSchemaNode, indent: number, seenRefs: Set<string>): string {
    used.add('array');
    const itemType = renderAny(node.items, indent, seenRefs);
    const bounds = formatArrayBounds(node);
    return `${operand(itemType)}${bounds}`;
  }

  function renderTuple(node: JsonSchemaNode, indent: number, seenRefs: Set<string>): string {
    used.add('array');
    const prefix = Array.isArray(node.prefixItems) ? node.prefixItems : [];
    const parts = prefix.map((item, i) => {
      const rendered = renderAny(item, indent, seenRefs);
      return typeof node.minItems === 'number' && i >= node.minItems ? `${operand(rendered)}?` : rendered;
    });
    if (isPlainObject(node.items)) {
      const restType = render(node.items, indent, seenRefs);
      parts.push(`...${operand(restType)}[]`);
    }
    return `[${parts.join(', ')}]`;
  }

  function renderObject(node: JsonSchemaNode, indent: number, seenRefs: Set<string>): string {
    const rules = includeRules ? [...extractRules(node), ...keyCountRules(node)] : [];
    if (rules.length > 0) used.add(multiline && isPlainObject(node.properties) ? 'lineRule' : 'rule');
    const extraFields: string[] = [];
    if (isPlainObject(node.patternProperties)) {
      for (const [pattern, child] of Object.entries(node.patternProperties))
        extraFields.push(`[key: /${pattern}/]: ${renderAny(child, indent + 1, seenRefs)}`);
    }
    if (extraFields.length > 0 || isPlainObject(node.properties)) {
      if (isPlainObject(node.additionalProperties)) {
        extraFields.push(`[other: str]: ${render(node.additionalProperties, indent + 1, seenRefs)}`);
      }
    }
    if (extraFields.length && !isPlainObject(node.properties)) node = { ...node, properties: {} };
    if (!isPlainObject(node.properties) && node.additionalProperties === false && rules.length === 0)
      return '{}';
    if (!isPlainObject(node.properties)) {
      const keyType = isPlainObject(node.propertyNames)
        ? render(asKey(node.propertyNames), indent, seenRefs)
        : 'str';
      const valType =
        isPlainObject(node.additionalProperties) && Object.keys(node.additionalProperties).length > 0
          ? render(node.additionalProperties, indent, seenRefs)
          : 'any';
      const notes = rules.map((r) => ` /* @rule: ${r} */`).join('');
      return `Record<${keyType}, ${valType}>${notes}`;
    }

    const props = node.properties as Record<string, unknown>;
    const req = new Set<string>(
      Array.isArray(node.required) ? node.required.filter((x): x is string => typeof x === 'string') : [],
    );
    // A required key with no schema of its own takes any value.
    const untyped = [...req].filter((key) => !(key in props)).map((key) => [key, true] as const);
    const entries: Array<readonly [string, unknown]> = [...Object.entries(props), ...untyped];
    if (entries.length === 0 && !extraFields.length && rules.length === 0) return '{}';

    const strictTag = showStrict && node.additionalProperties === false ? ' /* strict */' : '';
    if (strictTag) used.add('strict');

    if (!multiline) {
      const fields = entries.map(([key, val]) => {
        const fieldNode = isPlainObject(val) ? val : {};
        const opt = optionalMark(req.has(key));
        const typeStr = renderAny(val, indent + 1, seenRefs);
        return `${key}${opt}: ${typeStr}${defaultOf(fieldNode)}${fieldNote(fieldNode)}`;
      });
      fields.push(...extraFields);
      for (const r of rules) {
        fields.push(`/* @rule: ${r} */`);
      }
      return `{ ${fields.join(', ')} }${strictTag}`;
    }

    const pad = '  '.repeat(indent);
    const childPad = '  '.repeat(indent + 1);
    const lines = entries.map(([key, val]) => {
      const fieldNode = isPlainObject(val) ? val : {};
      const opt = optionalMark(req.has(key));
      const typeStr = renderAny(val, indent + 1, seenRefs);
      return `${childPad}${key}${opt}: ${typeStr}${defaultOf(fieldNode)}${fieldNote(fieldNode)}`;
    });
    lines.push(...extraFields.map((field) => childPad + field));
    for (const r of rules) {
      lines.push(`${childPad}// @rule: ${r}`);
    }
    return `{${strictTag}\n${lines.join('\n')}\n${pad}}`;
  }

  function renderDiscriminatedUnion(
    disc: NonNullable<ReturnType<typeof detectDiscriminatedUnion>>,
    indent: number,
    seenRefs: Set<string>,
  ): string {
    const branchParts = disc.branches.map(({ tag, schema }) => {
      const rawProps = isPlainObject(schema.properties) ? schema.properties : {};
      const restProps: Record<string, unknown> = Object.create(null);
      for (const [k, v] of Object.entries(rawProps)) {
        if (k !== disc.discriminator) restProps[k] = v;
      }
      const restReq = Array.isArray(schema.required)
        ? schema.required.filter((k): k is string => typeof k === 'string' && k !== disc.discriminator)
        : [];
      const subObj: JsonSchemaNode = {
        type: 'object',
        properties: restProps,
        required: restReq,
        rules: [...extractRules(schema), ...keyCountRules(besideKey(schema))],
        ...(schema.additionalProperties === false ? { additionalProperties: false } : {}),
      };
      // The key's own note says what its tag means; the variant's note follows the variant.
      const key = rawProps[disc.discriminator];
      const tagNote = isPlainObject(key) ? noteOf(key) : '';
      return `${JSON.stringify(tag)}${tagNote} => ${renderObject(subObj, indent + 1, seenRefs)}${noteOf(schema)}`;
    });

    // The variant an omitted key selects: the one whose key has a default, else the only one
    // that does not require it.
    const keyOf = ({ schema }: (typeof disc.branches)[number]) => {
      const key = isPlainObject(schema.properties) ? schema.properties[disc.discriminator] : undefined;
      const required = Array.isArray(schema.required) && schema.required.includes(disc.discriminator);
      return { node: isPlainObject(key) ? key : {}, required };
    };
    const defaulted = disc.branches.find(
      (branch) => !keyOf(branch).required && keyOf(branch).node.default !== undefined,
    );
    const optional = disc.branches.filter((branch) => !keyOf(branch).required);
    const omitted = defaulted
      ? keyOf(defaulted).node.default
      : optional.length === 1
        ? optional[0]!.tag
        : undefined;
    if (omitted !== undefined) used.add('default');
    const head = `@switch(${disc.discriminator}${omitted === undefined ? '' : ` = ${JSON.stringify(omitted)}`})`;

    if (!multiline) {
      return `${head} | ${branchParts.join(' | ')}`;
    }

    const childPad = '  '.repeat(indent + 1);
    const lines = branchParts.map((bp) => `${childPad}| ${bp}`);
    return `${head}\n${lines.join('\n')}`;
  }

  // A repeated shape is declared once only where that makes the signature shorter: otherwise the
  // reader pays a lookup for nothing.
  const declarationOf = (name: string) =>
    `${render(defs[name]!, 0, new Set([name]), true)}${noteOf(defs[name]!)}`;
  const shorter = [...repeated].filter(([name, count]) => {
    const shape = declarationOf(name).length;
    const named = label(name).length;
    return 'type  = \n'.length + named + shape + count * named < count * shape;
  });
  for (const [name] of shorter) hoistedDefs.add(name);
  usedHoistedDefs.clear();
  used.clear();

  const body = `${render(root, 0, new Set(), true)}${noteOf(root)}`;

  // Rendering a declaration can use further hoisted defs; the Set iterator visits those too.
  const declarations: string[] = [];
  for (const name of usedHoistedDefs) {
    if (defs[name]) {
      declarations.push(`type ${label(name)} = ${declarationOf(name)}`);
    }
  }
  if (declarations.length > 0) used.add('declaration');

  const notations = LEGEND_ENTRIES.flatMap((entry) => entry.notations).filter((n) => used.has(n));
  return { declarations, body, notations };
}
