// An agent reads every schema view as its lean-protocols signature (`lean`),
// never the JSON beside it. Each signature must state every fact its JSON
// row states: each key and whether it is required, each enum and const
// value, default, bound, format, pattern, note (descriptions carry the
// operation and selector rules) and strictness; and no key the row lacks.
import {
  renderSignature,
  signatureLegend,
  type SignatureNotation,
} from '@octocodeai/octocode-lean-protocols';
import { describe, expect, it } from 'vitest';
import { SIGNATURE_OPTIONS } from '../scripts/tool-contract/presentation.ts';
import { at, list, presentation, tools } from './cli-presentation-fixture.ts';
import { contractIr } from './contract-ir.ts';

type Json = Record<string, unknown>;

const isJson = (value: unknown): value is Json =>
  typeof value === 'object' && value !== null && !Array.isArray(value);

const escape = (text: string): string =>
  text.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');

/** A bound Zod writes for a bare integer: no author's limit, so no fact. */
const machineBound = (value: number): boolean =>
  Math.abs(value) >= Number.MAX_SAFE_INTEGER;

/** One fact of a JSON row and whether a signature states it. */
interface Fact {
  fact: string;
  stated: (signature: string) => boolean;
}

const has = (needle: string) => (signature: string) =>
  signature.includes(needle);
const matches = (pattern: RegExp) => (signature: string) =>
  pattern.test(signature);

/** A field line of a multiline signature, or the key a tagged union switches on. */
const field = (key: string, optional: boolean): Fact => ({
  fact: `${optional ? 'optional' : 'required'} key ${key}`,
  stated: matches(
    new RegExp(
      `^\\s*${escape(key)}${optional ? '\\?' : ''}: |@switch\\(${escape(key)}[ )]`,
      'm'
    )
  ),
});

/** Every fact `schema` states, its local `$defs` read once each, and every property key it names. */
function factsOf(schema: Json): { facts: Fact[]; keys: Set<string> } {
  const defs = isJson(schema.$defs) ? schema.$defs : {};
  const facts: Fact[] = [];
  const keys = new Set<string>();
  const seen = new Set<string>();
  const visit = (node: unknown): void => {
    if (Array.isArray(node)) return node.forEach(visit);
    if (!isJson(node)) return;
    if (typeof node.$ref === 'string') {
      const name = node.$ref.slice(node.$ref.lastIndexOf('/') + 1);
      if (!seen.has(name)) {
        seen.add(name);
        visit(defs[name]);
      }
    }
    if (typeof node.description === 'string' && node.description.trim())
      facts.push({
        fact: `note "${node.description.trim()}"`,
        stated: has(node.description.trim()),
      });
    for (const value of Array.isArray(node.enum) ? node.enum : [])
      facts.push({
        fact: `value ${JSON.stringify(value)}`,
        stated: has(JSON.stringify(value)),
      });
    if (node.const !== undefined)
      facts.push({
        fact: `value ${JSON.stringify(node.const)}`,
        stated: has(JSON.stringify(node.const)),
      });
    if (isJson(node.not) && Object.keys(node.not).length === 0)
      facts.push({ fact: 'a forbidden field', stated: has('never') });
    numberFacts(node, facts);
    if (typeof node.format === 'string') {
      const format = escape(node.format);
      facts.push({
        fact: `format ${node.format}`,
        stated: matches(new RegExp(`[<,]${format}[,>]`)),
      });
    }
    if (typeof node.pattern === 'string')
      facts.push({
        fact: `pattern ${node.pattern}`,
        stated: has(`/${node.pattern}/`),
      });
    for (const bound of ['minProperties', 'maxProperties'] as const) {
      const count = node[bound];
      if (typeof count === 'number' && count > 0)
        facts.push({
          fact: `${bound} ${count}`,
          stated: matches(new RegExp(`@rule: [^\\n]*\\b${count}\\b[^\\n]*key`)),
        });
    }
    if (isJson(node.properties)) {
      const required = new Set(
        Array.isArray(node.required) ? node.required : []
      );
      for (const [key, value] of Object.entries(node.properties)) {
        keys.add(key);
        const optional =
          !required.has(key) || (isJson(value) && value.default !== undefined);
        facts.push(field(key, optional));
        if (isJson(value) && value.default !== undefined)
          facts.push({
            fact: `${key} default ${JSON.stringify(value.default)}`,
            stated: has(` = ${JSON.stringify(value.default)}`),
          });
      }
      if (node.additionalProperties === false)
        facts.push({ fact: 'a strict object', stated: has('/* strict */') });
    }
    for (const [key, value] of Object.entries(node))
      if (key !== '$defs' && key !== 'properties' && key !== 'default')
        visit(value);
    if (isJson(node.properties)) Object.values(node.properties).forEach(visit);
  };
  visit(schema);
  return { facts, keys };
}

/**
 * Numeric, item-count and length bounds, as the signature writes them: both
 * sides as `[a..b]` (`(a..b)` exclusive), one side as `≥a`, `>a`, `≤b`, `<b`.
 */
function numberFacts(node: Json, facts: Fact[]): void {
  const either =
    (...forms: string[]) =>
    (signature: string) =>
      forms.some(form => signature.includes(form));
  const bound = (key: string, forms: (value: number) => string[]): void => {
    const value = node[key];
    if (typeof value === 'number' && !machineBound(value))
      facts.push({ fact: `${key} ${value}`, stated: either(...forms(value)) });
  };
  bound('minimum', value => [`[${value}..`, `≥${value}`]);
  bound('exclusiveMinimum', value => [`(${value}..`, `>${value}`]);
  bound('maximum', value => [`..${value}]`, `≤${value}`]);
  bound('exclusiveMaximum', value => [`..${value})`, `<${value}`]);
  const pair = (
    min: string,
    max: string,
    exact: (value: number) => string,
    low: (value: number) => string[],
    high: (value: number) => string[]
  ): void => {
    const lo = node[min];
    const hi = node[max];
    if (typeof lo === 'number' && lo === hi) {
      facts.push({ fact: `${min} = ${max} ${lo}`, stated: has(exact(lo)) });
      return;
    }
    if (typeof lo === 'number')
      facts.push({ fact: `${min} ${lo}`, stated: either(...low(lo)) });
    if (typeof hi === 'number')
      facts.push({ fact: `${max} ${hi}`, stated: either(...high(hi)) });
  };
  pair(
    'minItems',
    'maxItems',
    value => `[${value} item${value === 1 ? '' : 's'}]`,
    value => [`[${value}..`, `[≥${value} items]`],
    value => [`..${value} items]`, `[≤${value} items]`]
  );
  pair(
    'minLength',
    'maxLength',
    value => `len:${value}`,
    value => [`len:${value}..`, `len:≥${value}`],
    value => [`..${value}`, `len:≤${value}`]
  );
}

/** The keys a signature declares: its field lines and the keys its unions switch on. */
function signatureKeys(signature: string): Set<string> {
  return new Set([
    ...[...signature.matchAll(/^\s*([A-Za-z_$][\w$]*)\??: /gm)].map(
      match => match[1]!
    ),
    ...[...signature.matchAll(/@switch\(([^\s)]+)/g)].map(match => match[1]!),
  ]);
}

interface Row {
  label: string;
  schema: Json;
  lean: Json;
  /** Printed by the several-tool output (`schema --view full`): a query or gated row. */
  full: boolean;
}

/** Every row a tool presents beside its lean form: the query row, each gated row and each selection. */
function rows(tool: Json): Row[] {
  const name = String(tool.name);
  const query = at(tool, 'views', 'query');
  const lean = at(tool, 'lean');
  const gated = isJson(query.gatedViews) ? query.gatedViews : {};
  return [
    {
      label: `${name} query`,
      schema: at(query, 'querySchema'),
      lean: at(lean, 'query'),
      full: true,
    },
    ...Object.entries(gated).map(([key, view]) => ({
      label: `${name} gated ${key}`,
      schema: at(view, 'querySchema'),
      lean: at(lean, 'gated', key),
      full: true,
    })),
    ...Object.entries(at(tool, 'selections')).map(([key, view]) => ({
      label: `${name} ${key}`,
      schema: at(view, 'querySchema'),
      lean: at(lean, 'selections', key),
      full: false,
    })),
  ];
}

const allRows = tools.flatMap(rows);
const signatureOf = (row: Row): string => String(row.lean.signature);

/** What a bound limits: a number's value, a string's length or an array's item count. */
type BoundKind = 'value' | 'length' | 'items';

/** One side of an interval; `open` excludes the value itself. */
interface Side {
  value: number;
  open: boolean;
}

/** The sides a signature writes for one value (`undefined`: no claim), or the enforcement interval. */
interface Bounds {
  kind: BoundKind;
  lo?: Side;
  hi?: Side;
}

const sideOf = (text: string, open: boolean): Side => ({
  value:
    text === 'inf' || text === '*'
      ? Infinity
      : text === '-inf'
        ? -Infinity
        : Number(text),
  open,
});

const NUMBER = String.raw`-?(?:inf|\d+(?:\.\d+)?(?:e[+-]?\d+)?)`;
const COUNT = String.raw`(?:(\d+)\.\.(\d+|\*)|(\d+)|([≥≤])(\d+))`;

/** A count's written sides: `a..b`, `a..*`, `a` exactly, or one side `≥a` / `≤b`. */
function countBounds(kind: BoundKind, match: RegExpMatchArray): Bounds {
  const [, lo, hi, exact, sign, one] = match;
  if (exact !== undefined)
    return { kind, lo: sideOf(exact, false), hi: sideOf(exact, false) };
  if (sign !== undefined)
    return sign === '≥'
      ? { kind, lo: sideOf(one!, false) }
      : { kind, hi: sideOf(one!, false) };
  return { kind, lo: sideOf(lo!, false), hi: sideOf(hi!, false) };
}

/** Every bound a field's written type states: value ranges after int/num, `len:` tags, array sizes. */
function writtenBounds(type: string): Bounds[] {
  const bounds: Bounds[] = [];
  const range = new RegExp(
    String.raw`\b(?:int|num)(?:([[(])(${NUMBER})\.\.(${NUMBER})([\])])|([≥>≤<])(${NUMBER}))`,
    'g'
  );
  for (const match of type.matchAll(range)) {
    const [, left, lo, hi, right, sign, one] = match;
    if (sign === undefined)
      bounds.push({
        kind: 'value',
        lo: sideOf(lo!, left === '('),
        hi: sideOf(hi!, right === ')'),
      });
    else if (sign === '≥' || sign === '>')
      bounds.push({ kind: 'value', lo: sideOf(one!, sign === '>') });
    else bounds.push({ kind: 'value', hi: sideOf(one!, sign === '<') });
  }
  for (const match of type.matchAll(new RegExp(`len:${COUNT}`, 'g')))
    bounds.push(countBounds('length', match));
  // An array's size names its unit; a bracket without one is a number's range.
  for (const match of type.matchAll(
    new RegExp(String.raw`\[${COUNT} items?\]`, 'g')
  ))
    bounds.push(countBounds('items', match));
  return bounds;
}

/**
 * Each field a signature writes, with the bounds its type states: comments and
 * quoted values set aside, and a one-line `type Name = ...` read where it is used.
 */
function fieldBounds(signature: string): Array<{ key: string; bounds: Bounds[] }> {
  const lines = signature
    .replace(/"(?:[^"\\\n]|\\.)*"/g, '""')
    .split('\n')
    .map(line => line.replace(/\s\/\/.*$/, ''))
    .join('\n')
    .replace(/\/\*[\s\S]*?\*\//g, '')
    .split('\n');
  const aliases = new Map<string, string>();
  for (const line of lines) {
    const alias = /^type ([A-Za-z_$][\w$]*) = (.*[^{\s])\s*$/.exec(line);
    if (alias) aliases.set(alias[1]!, alias[2]!);
  }
  const expand = (type: string): string => {
    let text = type;
    for (let depth = 0; depth < aliases.size; depth += 1) {
      const next = text.replace(
        /[A-Za-z_$][\w$]*/g,
        name => aliases.get(name) ?? name
      );
      if (next === text) break;
      text = next;
    }
    return text;
  };
  return lines.flatMap(line => {
    const fieldLine = /^\s*([A-Za-z_$][\w$]*)\??: (.+)$/.exec(line);
    if (!fieldLine) return [];
    const bounds = writtenBounds(expand(fieldLine[2]!));
    return bounds.length ? [{ key: fieldLine[1]!, bounds }] : [];
  });
}

/** The interval one enforcement node admits for `kind`, or none when it is not that kind of value. */
function enforcedBounds(node: Json, kind: BoundKind): Bounds | undefined {
  const number = (key: string): number | undefined => {
    const value = node[key];
    return typeof value === 'number' && !machineBound(value) ? value : undefined;
  };
  const types = Array.isArray(node.type) ? node.type : [node.type];
  if (kind === 'value') {
    const numeric =
      types.includes('integer') ||
      types.includes('number') ||
      ['minimum', 'maximum', 'exclusiveMinimum', 'exclusiveMaximum'].some(
        key => key in node
      );
    if (!numeric) return undefined;
    const lo = number('minimum') ?? number('exclusiveMinimum');
    const hi = number('maximum') ?? number('exclusiveMaximum');
    return {
      kind,
      lo: { value: lo ?? -Infinity, open: number('minimum') === undefined },
      hi: { value: hi ?? Infinity, open: number('maximum') === undefined },
    };
  }
  const [min, max, type] =
    kind === 'length'
      ? ['minLength', 'maxLength', 'string']
      : ['minItems', 'maxItems', 'array'];
  if (!types.includes(type) && !(min in node) && !(max in node))
    return undefined;
  return {
    kind,
    lo: { value: number(min) ?? 0, open: false },
    hi: { value: number(max) ?? Infinity, open: false },
  };
}

/** An interval as a reader sees it: `[0..100]`, `[1..)`, `..5]`. */
const show = ({ lo, hi }: Bounds): string =>
  `${lo ? `${lo.open ? '(' : '['}${lo.value}` : ''}..${hi ? `${hi.value}${hi.open ? ')' : ']'}` : ''}`;

/** Whether every side `written` states lies inside `enforced`. */
function within(written: Bounds, enforced: Bounds): boolean {
  const { lo, hi } = written;
  const floor = enforced.lo!;
  const ceiling = enforced.hi!;
  const loInside =
    !lo ||
    lo.value > floor.value ||
    (lo.value === floor.value && (lo.open || !floor.open));
  const hiInside =
    !hi ||
    hi.value < ceiling.value ||
    (hi.value === ceiling.value && (hi.open || !ceiling.open));
  return loInside && hiInside;
}

/**
 * Every enforcement interval of `kind` that a field named `key` admits anywhere in a
 * tool's enforcement query schema: the field's own value, its items and its key names.
 */
function enforcedFor(
  root: Json,
  defs: Json,
  key: string,
  kind: BoundKind
): Bounds[] {
  const found: Bounds[] = [];
  const resolve = (node: unknown, seen: Set<string>): Json | undefined => {
    let current = node;
    while (isJson(current) && typeof current.$ref === 'string') {
      const name = current.$ref.slice(current.$ref.lastIndexOf('/') + 1);
      if (seen.has(name)) return undefined;
      seen.add(name);
      current = defs[name];
    }
    return isJson(current) ? current : undefined;
  };
  // The field's own subtree, never another field's: its unions, items and key names.
  const collect = (node: unknown, seen: Set<string>): void => {
    if (Array.isArray(node)) return node.forEach(item => collect(item, seen));
    const resolved = resolve(node, seen);
    if (!resolved) return;
    const bounds = enforcedBounds(resolved, kind);
    if (bounds) found.push(bounds);
    for (const [name, value] of Object.entries(resolved))
      if (name !== 'properties' && name !== '$defs') collect(value, seen);
  };
  const seenFields = new Set<string>();
  const visit = (node: unknown): void => {
    if (Array.isArray(node)) return node.forEach(visit);
    const resolved = resolve(node, seenFields);
    if (!resolved) return;
    if (isJson(resolved.properties) && key in resolved.properties)
      collect(resolved.properties[key], new Set());
    for (const [name, value] of Object.entries(resolved))
      if (name === 'properties' && isJson(value))
        Object.values(value).forEach(visit);
      else if (name !== '$defs') visit(value);
  };
  visit(root);
  return found;
}

describe('lean schema views', () => {
  it('give every query row, gated row and selection its own signature', () => {
    for (const tool of tools) {
      const lean = at(tool, 'lean');
      const query = at(tool, 'views', 'query');
      expect(Object.keys(at(lean, 'selections')), String(tool.name)).toEqual(
        Object.keys(at(tool, 'selections'))
      );
      expect(
        Object.keys(isJson(lean.gated) ? lean.gated : {}),
        String(tool.name)
      ).toEqual(
        Object.keys(isJson(query.gatedViews) ? query.gatedViews : {})
      );
    }
    expect(allRows.length).toBeGreaterThan(tools.length);
    for (const row of allRows)
      expect(signatureOf(row).length, row.label).toBeGreaterThan(0);
  });

  it('state every fact of the JSON row: keys, requiredness, values, defaults, bounds, notes', () => {
    let checked = 0;
    const missing: string[] = [];
    for (const row of allRows) {
      const signature = signatureOf(row);
      const { facts } = factsOf(row.schema);
      for (const fact of facts)
        if (!fact.stated(signature)) missing.push(`${row.label}: ${fact.fact}`);
      checked += facts.length;
    }
    expect([...new Set(missing)]).toEqual([]);
    // Every row states facts; the count grows with the contract, never to zero.
    expect(checked).toBeGreaterThan(allRows.length);
  });

  it('declare no key the JSON row lacks', () => {
    const extra = allRows.flatMap(row => {
      const { keys } = factsOf(row.schema);
      return [...signatureKeys(signatureOf(row))]
        .filter(key => !keys.has(key))
        .map(key => `${row.label}: ${key}`);
    });
    expect(extra).toEqual([]);
  });

  it('state no bound wider than the enforcement contract admits', () => {
    // The published row leaves out bounds no agent needs (a count's floor of
    // zero, a string's or list's minimum of one); a signature must then state
    // nothing for that side, never an open one (-inf, inf, 0) native refuses.
    const ir = contractIr() as unknown as Json;
    const defs = isJson(ir.$defs) ? ir.$defs : {};
    const enforcement = new Map(
      list(ir.tools).map(tool => [String(tool.name), at(tool, 'querySchema')])
    );
    const wider: string[] = [];
    const checked = new Set<BoundKind>();
    for (const tool of tools) {
      const name = String(tool.name);
      const root = enforcement.get(name);
      expect(root, name).toBeDefined();
      for (const row of rows(tool))
        for (const { key, bounds } of fieldBounds(signatureOf(row)))
          for (const written of bounds) {
            checked.add(written.kind);
            const enforced = enforcedFor(root!, defs, key, written.kind);
            if (!enforced.some(interval => within(written, interval)))
              wider.push(
                `${row.label}: ${key} ${written.kind} ${show(written)} beyond ${enforced.map(show).join(' | ') || 'none'}`
              );
          }
    }
    expect([...new Set(wider)]).toEqual([]);
    // Every kind of bound is written somewhere, so none passes unread.
    expect([...checked].sort()).toEqual(['items', 'length', 'value']);
  });

  it('spell each shape once: one declaration per shape, never restated inline', () => {
    // Every multi-line `{...}` block, indentation dropped: a shape as written.
    const blocks = (text: string): string[] => {
      const found: string[] = [];
      const open: number[] = [];
      for (let index = 0; index < text.length; index += 1) {
        if (text[index] === '{') open.push(index);
        else if (text[index] === '}' && open.length) {
          const block = text.slice(open.pop(), index + 1);
          if (block.includes('\n'))
            found.push(
              block
                .split('\n')
                .map(line => line.trim())
                .join('\n')
            );
        }
      }
      return found;
    };
    const repeated: string[] = [];
    for (const row of allRows) {
      const signature = signatureOf(row);
      // A one-line declaration's shape, and every multi-line block (a declared one included).
      const shapes = [
        ...[...signature.matchAll(/^type \S+ = (.*[^{])$/gm)].map(
          match => match[1]!
        ),
        ...blocks(signature).filter(block => block.split('\n').length >= 4),
      ];
      const seen = new Set<string>();
      for (const shape of shapes) {
        if (seen.has(shape))
          repeated.push(`${row.label}: ${shape.slice(0, 60)}`);
        seen.add(shape);
      }
    }
    expect([...new Set(repeated)]).toEqual([]);
  });

  it('are smaller than the JSON rows they replace', () => {
    for (const row of allRows)
      expect(signatureOf(row).length, row.label).toBeLessThan(
        JSON.stringify(row.schema).length
      );
  });

  it('explain each notation a row uses, and the legend a several-tool output states once explains just its rows', () => {
    const shared = String(presentation.signatureLegend);
    const printed = new Set<SignatureNotation>();
    const every = new Set<SignatureNotation>();
    for (const row of allRows) {
      const { notations } = renderSignature(row.schema, SIGNATURE_OPTIONS);
      notations.forEach(notation => every.add(notation));
      if (row.full) notations.forEach(notation => printed.add(notation));
      // The row's own legend: its notations, no other.
      expect(String(row.lean.legend), row.label).toBe(
        signatureLegend(notations)
      );
    }
    // The full view's one legend: what its query and gated rows use, no
    // notation only a selection prints.
    expect(shared).toBe(signatureLegend(printed));
    expect(every.size).toBeGreaterThanOrEqual(printed.size);
    // A row with no hoisted shape carries no entry for one.
    const plain = allRows.find(row => !/^type /m.test(signatureOf(row)));
    expect(plain).toBeDefined();
    expect(String(plain!.lean.legend).length).toBeLessThan(shared.length);
    expect(list(presentation.tools).length).toBe(tools.length);
  });
});
