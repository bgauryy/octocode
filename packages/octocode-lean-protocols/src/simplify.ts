import { preserveSchema } from './preserve.js';
import type { JsonSchemaNode, SimplifyOptions } from './types.js';
import { zodBuiltinPatterns } from './zod4.js';

const SAFE_INT_MIN = -Number.MAX_SAFE_INTEGER;
const SAFE_INT_MAX = Number.MAX_SAFE_INTEGER;
const FLOAT64_MIN = -Number.MAX_VALUE;
const FLOAT64_MAX = Number.MAX_VALUE;

export function isPlainObject(value: unknown): value is JsonSchemaNode {
  return typeof value === 'object' && value !== null && !Array.isArray(value);
}

/**
 * Splits a string node's `format`, `pattern` and primitive `allOf` patterns into the formats it
 * carries and the custom regexes the model must follow. A Zod built-in regex counts as its format
 * (recovering the format Zod drops when `.regex()` moves patterns into `allOf`); any other regex is
 * custom and always kept.
 */
export function classifyStringPatterns(node: JsonSchemaNode): { formats: string[]; regexes: string[] } {
  const builtins = zodBuiltinPatterns();
  const formats: string[] = [];
  const regexes: string[] = [];
  const addFormat = (format: string): void => {
    if (!formats.includes(format)) formats.push(format);
  };
  const consider = (pattern: string): void => {
    const format = builtins.get(pattern);
    if (format) addFormat(format);
    else if (!regexes.includes(pattern)) regexes.push(pattern);
  };
  if (typeof node.format === 'string') addFormat(node.format);
  if (typeof node.pattern === 'string') consider(node.pattern);
  if (Array.isArray(node.allOf)) {
    for (const part of node.allOf) {
      if (isPlainObject(part) && typeof part.pattern === 'string') consider(part.pattern);
    }
  }
  return { formats, regexes };
}

/**
 * True when `node[key]` is the bound Zod 4 writes on its own for `z.int()` (±MAX_SAFE_INTEGER) or
 * `z.float64()` (±MAX_VALUE), not one the author set; each side is judged separately, so
 * `z.int().min(1)` keeps `1` and drops the upper default.
 */
export function isZodDefaultBound(node: JsonSchemaNode, key: 'minimum' | 'maximum'): boolean {
  const value = node[key];
  if (node.type === 'integer') return value === (key === 'minimum' ? SAFE_INT_MIN : SAFE_INT_MAX);
  if (node.type === 'number') return value === (key === 'minimum' ? FLOAT64_MIN : FLOAT64_MAX);
  return false;
}

export function extractRules(node: JsonSchemaNode): string[] {
  const rules: string[] = [];
  if (typeof node.rule === 'string' && node.rule.trim()) {
    rules.push(node.rule.trim());
  }
  if (Array.isArray(node.rules)) {
    for (const r of node.rules) {
      if (typeof r === 'string' && r.trim()) {
        rules.push(r.trim());
      }
    }
  }
  return rules;
}

export function resolveRefName(ref: string): string {
  if (ref === '#') return 'self';
  const name = /^#\/(?:\$defs|definitions)\/([^/]*)$/.exec(ref)?.[1];
  return name === undefined ? ref : name.replaceAll('~1', '/').replaceAll('~0', '~');
}

/**
 * Collects local `$defs` / `definitions` map and counts how many times each def is referenced
 * across the entire schema (including references inside other `$defs`).
 */
export function analyzeLocalDefs(root: JsonSchemaNode): {
  defs: Record<string, JsonSchemaNode>;
  refCounts: Map<string, number>;
  cyclicDefs: Set<string>;
} {
  const defs: Record<string, JsonSchemaNode> = Object.create(null);
  const rawDefs = isPlainObject(root.$defs)
    ? root.$defs
    : isPlainObject(root.definitions)
      ? root.definitions
      : {};
  for (const [k, v] of Object.entries(rawDefs)) {
    if (isPlainObject(v)) defs[k] = v;
  }

  const refCounts = new Map<string, number>();

  function countRefs(node: unknown): void {
    if (!node || typeof node !== 'object') return;
    if (Array.isArray(node)) {
      for (const item of node) countRefs(item);
      return;
    }
    const obj = node as JsonSchemaNode;
    if (typeof obj.$ref === 'string') {
      const name = resolveRefName(obj.$ref);
      if (name in defs) {
        refCounts.set(name, (refCounts.get(name) ?? 0) + 1);
      }
    }
    for (const [k, v] of Object.entries(obj)) {
      if (k === '$defs' || k === 'definitions') continue;
      countRefs(v);
    }
  }

  countRefs(root);
  for (const defNode of Object.values(defs)) {
    countRefs(defNode);
  }

  // Detect cyclic defs via DFS over def-to-def edges
  const edges = new Map<string, Set<string>>();
  for (const [defName, defNode] of Object.entries(defs)) {
    const targets = new Set<string>();
    const collectEdges = (n: unknown): void => {
      if (!n || typeof n !== 'object') return;
      if (Array.isArray(n)) {
        for (const item of n) collectEdges(item);
        return;
      }
      const o = n as JsonSchemaNode;
      if (typeof o.$ref === 'string') {
        const t = resolveRefName(o.$ref);
        if (t in defs) targets.add(t);
      }
      for (const v of Object.values(o)) collectEdges(v);
    };
    collectEdges(defNode);
    edges.set(defName, targets);
  }

  const cyclicDefs = new Set<string>();
  for (const start of Object.keys(defs)) {
    const visited = new Set<string>();
    const stack = [...(edges.get(start) ?? [])];
    while (stack.length > 0) {
      const cur = stack.pop()!;
      if (cur === start) {
        cyclicDefs.add(start);
        break;
      }
      if (visited.has(cur)) continue;
      visited.add(cur);
      for (const next of edges.get(cur) ?? []) {
        stack.push(next);
      }
    }
  }

  return { defs, refCounts, cyclicDefs };
}

export interface DiscriminatedUnionInfo {
  discriminator: string;
  branches: Array<{
    tag: string | number | boolean;
    schema: JsonSchemaNode;
  }>;
}

/**
 * Detects a discriminated union in `oneOf` or `anyOf` where every branch is an object
 * sharing a single property with a `const` (or 1-element `enum`) discriminator value.
 */
export function detectDiscriminatedUnion(branches: unknown[]): DiscriminatedUnionInfo | null {
  if (branches.length < 2) return null;
  if (!branches.every((b) => isPlainObject(b) && isPlainObject(b.properties))) {
    return null;
  }

  const typedBranches = branches as JsonSchemaNode[];
  const firstProps = typedBranches[0]!.properties as Record<string, unknown>;
  const candidateKeys = Object.keys(firstProps);

  for (const key of candidateKeys) {
    const extracted: Array<{ tag: string | number | boolean; schema: JsonSchemaNode }> = [];
    const seenTags = new Set<string>();
    let valid = true;

    for (const branch of typedBranches) {
      const props = branch.properties as Record<string, unknown>;
      const propSchema = props[key];
      if (!isPlainObject(propSchema)) {
        valid = false;
        break;
      }

      let tag: unknown;
      if (propSchema.const !== undefined) {
        tag = propSchema.const;
      } else if (Array.isArray(propSchema.enum) && propSchema.enum.length === 1) {
        tag = propSchema.enum[0];
      } else {
        valid = false;
        break;
      }

      if (typeof tag !== 'string' && typeof tag !== 'number' && typeof tag !== 'boolean') {
        valid = false;
        break;
      }

      const tagKey = `${typeof tag}:${String(tag)}`;
      if (seenTags.has(tagKey)) {
        valid = false;
        break;
      }
      seenTags.add(tagKey);
      extracted.push({ tag, schema: branch });
    }

    if (valid && extracted.length === typedBranches.length) {
      return { discriminator: key, branches: extracted };
    }
  }

  return null;
}

/**
 * A number's stated bounds: `[1..50]` (or `(0..1)` exclusive) when both sides are stated, and
 * `≥1`, `>0`, `≤100` or `<5` when one is. A side the schema leaves out is no claim, so it is
 * never written as `-inf`, `inf` or `0`: a published schema may omit a bound its validator keeps.
 */
export function formatNumericBounds(node: JsonSchemaNode): string | null {
  // With both an inclusive and an exclusive bound on one side, the stricter one holds.
  const side = (inclusive: 'minimum' | 'maximum', exclusive: string, sign: 1 | -1) => {
    const closed = isZodDefaultBound(node, inclusive) ? undefined : node[inclusive];
    const open = node[exclusive];
    const excludes = typeof open === 'number' && (typeof closed !== 'number' || open * sign >= closed * sign);
    if (excludes) return { value: open, open: true };
    return typeof closed === 'number' ? { value: closed, open: false } : null;
  };
  const lo = side('minimum', 'exclusiveMinimum', 1);
  const hi = side('maximum', 'exclusiveMaximum', -1);

  if (lo && hi) return `${lo.open ? '(' : '['}${lo.value}..${hi.value}${hi.open ? ')' : ']'}`;
  if (lo) return `${lo.open ? '>' : '≥'}${lo.value}`;
  if (hi) return `${hi.open ? '<' : '≤'}${hi.value}`;
  return null;
}

/** A count's stated bounds: `a..b`, `a` when equal, and `≥a` or `≤b` when one side is stated. */
export function formatCountBounds(min: number | undefined, max: number | undefined): string | null {
  if (min !== undefined && max !== undefined) return min === max ? `${min}` : `${min}..${max}`;
  if (min !== undefined) return `≥${min}`;
  if (max !== undefined) return `≤${max}`;
  return null;
}

export function formatLengthBounds(node: JsonSchemaNode): string | null {
  const count = formatCountBounds(
    typeof node.minLength === 'number' ? node.minLength : undefined,
    typeof node.maxLength === 'number' ? node.maxLength : undefined,
  );
  return count === null ? null : `len:${count}`;
}

export function formatItemsBounds(node: JsonSchemaNode): string | null {
  const count = formatCountBounds(
    typeof node.minItems === 'number' ? node.minItems : undefined,
    typeof node.maxItems === 'number' ? node.maxItems : undefined,
  );
  return count === null ? null : `items:${count}`;
}

function collectBoundHints(node: JsonSchemaNode): string[] {
  const hints: string[] = [];
  const { formats, regexes } = classifyStringPatterns(node);
  for (const format of formats) hints.push(`fmt:${format}`);
  for (const regex of regexes) hints.push(`regex:/${regex}/`);

  const len = formatLengthBounds(node);
  if (len) hints.push(len);

  const range = formatNumericBounds(node);
  if (range) hints.push(range);

  if (typeof node.multipleOf === 'number') {
    hints.push(`step:${node.multipleOf}`);
  }

  const items = formatItemsBounds(node);
  if (items) hints.push(items);

  if (node.default !== undefined) {
    hints.push(`default:${JSON.stringify(node.default)}`);
  }

  for (const rule of extractRules(node)) {
    hints.push(`rule:${rule}`);
  }

  if (Array.isArray(node.allOf) && typeof node.type === 'string' && node.type !== 'object') {
    for (const part of node.allOf) {
      if (!isPlainObject(part)) continue;
      const { pattern: _pattern, ...rest } = part; // patterns were classified above
      hints.push(...collectBoundHints(rest));
    }
  }

  return hints;
}

const FOLDED_BOUND_KEYS = new Set([
  'format',
  'pattern',
  'minLength',
  'maxLength',
  'minimum',
  'maximum',
  'exclusiveMinimum',
  'exclusiveMaximum',
  'multipleOf',
  'minItems',
  'maxItems',
  'default',
  'rule',
  'rules',
]);

const ALWAYS_STRIP_KEYS = new Set(['$schema', '$id', 'title', '$defs', 'definitions']);

function widenToNullable(node: JsonSchemaNode): JsonSchemaNode {
  const copy = { ...node };
  if (copy.const !== undefined && copy.const !== null) {
    copy.enum = [copy.const, null];
    delete copy.const;
  }
  if (typeof copy.type === 'string') {
    if (copy.type !== 'null') {
      copy.type = [copy.type, 'null'];
      if (Array.isArray(copy.enum) && !copy.enum.includes(null)) {
        copy.enum = [...copy.enum, null];
      }
    }
    return copy;
  }
  if (Array.isArray(copy.type)) {
    if (!copy.type.includes('null')) {
      copy.type = [...copy.type, 'null'];
      if (Array.isArray(copy.enum) && !copy.enum.includes(null)) {
        copy.enum = [...copy.enum, null];
      }
    }
    return copy;
  }
  if (Array.isArray(copy.anyOf)) {
    const hasNull = copy.anyOf.some((b) => isPlainObject(b) && b.type === 'null');
    if (!hasNull) copy.anyOf = [...copy.anyOf, { type: 'null' }];
    return copy;
  }
  if (Array.isArray(copy.oneOf)) {
    const hasNull = copy.oneOf.some((b) => isPlainObject(b) && b.type === 'null');
    if (!hasNull) copy.oneOf = [...copy.oneOf, { type: 'null' }];
    return copy;
  }
  return { anyOf: [copy, { type: 'null' }] };
}

function mergeCollidingFlatProperty(existing: JsonSchemaNode, incoming: JsonSchemaNode): JsonSchemaNode {
  const toTypes = (n: JsonSchemaNode): string[] | null =>
    typeof n.type === 'string'
      ? [n.type]
      : Array.isArray(n.type) && n.type.every((t): t is string => typeof t === 'string')
        ? n.type
        : null;

  const existingTypes = toTypes(existing);
  const incomingTypes = toTypes(incoming);
  if (!existingTypes || !incomingTypes) {
    return JSON.stringify(existing) === JSON.stringify(incoming) ? existing : {};
  }

  const merged = [...new Set([...existingTypes, ...incomingTypes])];
  if (merged.length === 1 && merged[0] === existing.type) {
    return existing;
  }
  const next: JsonSchemaNode = { type: merged.length === 1 ? merged[0] : merged };
  if (typeof existing.description === 'string') {
    next.description = existing.description;
  }
  return next;
}

function joinDescriptionWithHints(baseDesc: string, hints: string[]): string {
  if (hints.length === 0) return baseDesc;
  const first = hints[0]!;
  const formatted =
    baseDesc && hints.length === 1 && first.startsWith('(') && first.endsWith(')')
      ? `range:${first}`
      : hints.join(', ');
  return baseDesc ? `${baseDesc} (${formatted})` : hints.join(', ');
}

function summarizeBranchFields(branch: JsonSchemaNode, discKey: string): string {
  const props = isPlainObject(branch.properties) ? branch.properties : {};
  const req = new Set<string>(
    Array.isArray(branch.required) ? branch.required.filter((x): x is string => typeof x === 'string') : [],
  );
  const parts: string[] = [];
  for (const [k, v] of Object.entries(props)) {
    if (k === discKey) continue;
    const opt = req.has(k) ? '' : '?';
    const typeLabel = isPlainObject(v) && typeof v.type === 'string' ? v.type : 'any';
    parts.push(`${k}${opt}:${typeLabel}`);
  }
  return `{${parts.join(', ')}}`;
}

/**
 * Simplifies a Draft-07 or Draft 2020-12 JSON Schema into a protocol-valid Lean JSON Schema
 * (or a closed, all-required projection for fixed objects in strict mode).
 *
 * Uses cost-aware `$ref` inlining: single-use or tiny non-cyclic `$defs` are inlined, while
 * multi-referenced shared `$defs` are simplified in place and retained in `$defs` so schemas
 * never expand on DAGs.
 */
export function simplifyJsonSchema(root: JsonSchemaNode, options: SimplifyOptions = {}): JsonSchemaNode {
  const mode = options.mode ?? 'lean';
  if (mode === 'preserve') return preserveSchema(root);
  const isStrict = mode === 'strict';
  const preserveStrict = isStrict || (options.preserveStrict ?? false);
  const flattenDiscriminated = !isStrict && (options.flattenDiscriminatedUnions ?? false);
  const foldBounds = options.foldBoundsIntoDescription ?? true;
  const shortenDefNames = !isStrict && (options.shortenDefNames ?? false);
  const defsKey = !isPlainObject(root.$defs) && isPlainObject(root.definitions) ? 'definitions' : '$defs';

  const { defs, refCounts, cyclicDefs } = analyzeLocalDefs(root);

  // Decide which defs should stay hoisted vs be inlined (cost-aware: never multiply large shared defs)
  const hoistedDefs = new Set<string>();
  const defRenameMap = new Map<string, string>();
  let shortIdx = 0;

  for (const [name, defNode] of Object.entries(defs)) {
    const count = refCounts.get(name) ?? 0;
    const rawSize = JSON.stringify(defNode).length;
    const refOverhead = 18 + (shortenDefNames ? 2 : name.length);
    const shouldHoist =
      cyclicDefs.has(name) || (count >= 2 && count * rawSize > rawSize + count * refOverhead);
    if (shouldHoist) {
      hoistedDefs.add(name);
      defRenameMap.set(name, shortenDefNames ? `d${shortIdx++}` : name);
    }
  }

  const usedHoistedDefs = new Set<string>();

  function walk(node: JsonSchemaNode, seenRefs: Set<string>): JsonSchemaNode {
    // 1. Cost-aware local $ref handling: inline single-use defs, keep shared and recursive ones as $ref
    if (typeof node.$ref === 'string') {
      // Keywords beside a `$ref` (description, default, rules) apply with it: a kept `$ref`
      // carries them as the general walk renders them, an inlined one merges them over its target.
      const { $ref: ref, ...siblings } = node;
      const besideRef = (out: JsonSchemaNode): JsonSchemaNode =>
        Object.keys(siblings).length > 0 ? { ...out, ...walk(siblings, seenRefs) } : out;
      if (ref === '#') return besideRef({ $ref: '#' });

      if (!ref.startsWith(`#/${defsKey}/`)) return besideRef({ $ref: ref });
      const refName = resolveRefName(ref);
      const target = defs[refName];
      if (!target) return besideRef({ $ref: ref }); // not defined here: keep it as is
      if (seenRefs.has(refName) && !hoistedDefs.has(refName)) {
        hoistedDefs.add(refName); // re-entered while inlining: keep the cycle as a $ref
        defRenameMap.set(refName, shortenDefNames ? `d${shortIdx++}` : refName);
      }
      if (hoistedDefs.has(refName)) {
        usedHoistedDefs.add(refName);
        return besideRef({ $ref: shortenDefNames ? `#/${defsKey}/${defRenameMap.get(refName)}` : ref });
      }
      const nextSeen = new Set(seenRefs);
      nextSeen.add(refName);
      // Sibling assertions are conjunctive. A shallow merge would overwrite the target.
      if (
        Object.keys(siblings).some(
          (key) => Object.hasOwn(target, key) && !['description', 'title', 'default'].includes(key),
        )
      ) {
        return { allOf: [walk(target, nextSeen), walk(siblings, seenRefs)] };
      }
      return walk({ ...target, ...siblings }, nextSeen);
    }

    // Only absorb pure constraint groups. Other intersections must keep every operand.
    const primitiveHints =
      Array.isArray(node.allOf) &&
      typeof node.type === 'string' &&
      node.type !== 'object' &&
      node.allOf.every(
        (part) => isPlainObject(part) && Object.keys(part).every((key) => FOLDED_BOUND_KEYS.has(key)),
      );
    if (Array.isArray(node.allOf) && primitiveHints && !foldBounds) {
      const { formats, regexes } = classifyStringPatterns(node);
      const { allOf: parts, ...rest } = node;
      const base = walk(rest, seenRefs);
      if (formats.length > 0) base.format = formats[0];
      const extras: JsonSchemaNode[] = [
        ...formats.slice(1).map((format) => ({ format })),
        ...regexes.filter((regex) => regex !== base.pattern).map((pattern) => ({ pattern })),
      ];
      for (const { pattern: _pattern, ...other } of parts as JsonSchemaNode[]) {
        if (Object.keys(other).length > 0) extras.push(walk(other, seenRefs));
      }
      if (extras.length === 1 && typeof extras[0]?.pattern === 'string' && base.pattern === undefined) {
        base.pattern = extras[0].pattern;
      } else if (extras.length > 0) base.allOf = extras;
      return base;
    }

    if (Array.isArray(node.allOf) && node.allOf.length > 0) {
      const { allOf, ...outer } = node;
      const required = new Set<string>();
      const properties: JsonSchemaNode = Object.create(null);
      const mergeable =
        Object.keys(outer).every((k) =>
          ['type', 'description', 'rule', 'rules', '$schema', '$defs', 'definitions', 'title'].includes(k),
        ) &&
        (outer.type === undefined || outer.type === 'object') &&
        allOf.every((part) => {
          if (
            !isPlainObject(part) ||
            part.type !== 'object' ||
            !isPlainObject(part.properties) ||
            Object.keys(part).some(
              (k) => !['type', 'properties', 'required', 'additionalProperties'].includes(k),
            ) ||
            (part.additionalProperties !== undefined &&
              part.additionalProperties !== true &&
              (part.additionalProperties !== false || preserveStrict))
          )
            return false;
          for (const [key, prop] of Object.entries(part.properties)) {
            if (Object.hasOwn(properties, key)) return false;
            properties[key] = prop;
          }
          if (Array.isArray(part.required)) for (const key of part.required) required.add(key);
          return true;
        });
      if (mergeable)
        return walk(
          { ...outer, type: 'object', properties, ...(required.size ? { required: [...required] } : {}) },
          seenRefs,
        );
    }

    // 3. Collapse 2-branch nullable anyOf / oneOf
    const unionKey = Array.isArray(node.anyOf) ? 'anyOf' : Array.isArray(node.oneOf) ? 'oneOf' : null;
    if (unionKey) {
      const branches = node[unionKey] as unknown[];
      if (
        branches.length === 2 &&
        Object.keys(node).every((k) =>
          [
            unionKey,
            '$schema',
            '$defs',
            'definitions',
            'title',
            'description',
            'default',
            'rule',
            'rules',
          ].includes(k),
        )
      ) {
        const bareNull = branches.find(
          (b) => isPlainObject(b) && b.type === 'null' && Object.keys(b).length === 1,
        );
        const main = branches.find((b) => isPlainObject(b) && b.type !== 'null');
        if (
          bareNull &&
          isPlainObject(main) &&
          typeof main.type === 'string' &&
          !['allOf', 'anyOf', 'oneOf', 'not', '$ref', 'if'].some((k) => k in main)
        ) {
          const { [unionKey]: _union, ...annotations } = node;
          const inner = widenToNullable(walk(main, seenRefs));
          const outer = walk(annotations, seenRefs);
          const descriptions = [outer.description, inner.description].filter(Boolean);
          return {
            ...inner,
            ...outer,
            ...(descriptions.length > 1 ? { description: descriptions.join(' — ') } : {}),
          };
        }
      }

      // 4. Optional discriminated union flattening (lean mode opt-in only)
      if (flattenDiscriminated) {
        const discInfo = detectDiscriminatedUnion(branches);
        if (discInfo) {
          const flatProps: Record<string, JsonSchemaNode> = {
            [discInfo.discriminator]: {
              type: typeof discInfo.branches[0]!.tag,
              enum: discInfo.branches.map((b) => b.tag),
            },
          };
          const branchSummaries: string[] = [];

          for (const { tag, schema: branchSchema } of discInfo.branches) {
            const walkedBranch = walk(branchSchema, seenRefs);
            branchSummaries.push(
              `${JSON.stringify(tag)} => ${summarizeBranchFields(walkedBranch, discInfo.discriminator)}`,
            );
            if (isPlainObject(walkedBranch.properties)) {
              for (const [pk, pv] of Object.entries(walkedBranch.properties)) {
                if (pk === discInfo.discriminator || !isPlainObject(pv)) continue;
                flatProps[pk] = Object.hasOwn(flatProps, pk)
                  ? mergeCollidingFlatProperty(flatProps[pk]!, pv)
                  : pv;
              }
            }
          }

          const dispatchDesc = `Tagged union on '${discInfo.discriminator}': ${branchSummaries.join('; ')}`;
          const baseDesc =
            typeof node.description === 'string' && node.description.trim()
              ? `${node.description.trim()} — ${dispatchDesc}`
              : dispatchDesc;

          return {
            type: 'object',
            description: baseDesc,
            properties: flatProps,
            required: [discInfo.discriminator],
          };
        }
      }
    }

    // 5. General node walk + bound folding + noise stripping
    const hints = foldBounds
      ? collectBoundHints(!primitiveHints && node.allOf ? { ...node, allOf: undefined } : node)
      : [];
    const hasBuiltinFormat =
      typeof node.pattern === 'string' &&
      typeof node.format === 'string' &&
      zodBuiltinPatterns().get(node.pattern) === node.format;

    const out: JsonSchemaNode = Object.create(null);

    for (const [k, v] of Object.entries(node)) {
      if (ALWAYS_STRIP_KEYS.has(k)) continue;
      if (foldBounds && FOLDED_BOUND_KEYS.has(k)) continue;
      if ((k === 'minimum' || k === 'maximum') && isZodDefaultBound(node, k)) continue;
      if (hasBuiltinFormat && k === 'pattern') continue;
      if (primitiveHints && k === 'allOf') continue; // folded into description by collectBoundHints

      if (k === 'additionalProperties') {
        if (v === false) {
          if (preserveStrict) out.additionalProperties = false;
        } else if (isPlainObject(v)) {
          if (Object.keys(v).length > 0) {
            out.additionalProperties = walk(v, seenRefs);
          }
        }
        continue;
      }

      if (['properties', 'patternProperties', 'dependentSchemas'].includes(k) && isPlainObject(v)) {
        const nextProps: Record<string, JsonSchemaNode> = Object.create(null);
        for (const [pk, pv] of Object.entries(v)) {
          nextProps[pk] = isPlainObject(pv) ? walk(pv, seenRefs) : (pv as JsonSchemaNode);
        }
        out[k] = nextProps;
      } else if (
        [
          'items',
          'additionalItems',
          'contains',
          'not',
          'if',
          'then',
          'else',
          'unevaluatedProperties',
          'unevaluatedItems',
          'contentSchema',
        ].includes(k)
      ) {
        if (isPlainObject(v)) {
          out[k] = walk(v, seenRefs);
        } else if (Array.isArray(v)) {
          out[k] = v.map((item) => (isPlainObject(item) ? walk(item, seenRefs) : item));
        } else {
          out[k] = v;
        }
      } else if (k === 'prefixItems' && Array.isArray(v)) {
        out.prefixItems = v.map((item) => (isPlainObject(item) ? walk(item, seenRefs) : item));
      } else if (k === 'propertyNames' && isPlainObject(v)) {
        const walkedNames = walk(v, seenRefs);
        // JSON object keys are always strings, so a bare `{ type: 'string' }` is pure noise.
        const nameKeys = Object.keys(walkedNames);
        if (!(nameKeys.length === 1 && walkedNames.type === 'string')) {
          out.propertyNames = walkedNames;
        }
      } else if ((k === 'anyOf' || k === 'oneOf' || k === 'allOf') && Array.isArray(v)) {
        out[k] = v.map((item) => (isPlainObject(item) ? walk(item, seenRefs) : item));
      } else if (k === 'description') {
        continue;
      } else {
        out[k] = v;
      }
    }

    const baseDesc = typeof node.description === 'string' ? node.description.trim() : '';
    if (hints.length > 0 || baseDesc) {
      out.description = joinDescriptionWithHints(baseDesc, hints);
    }

    return applyStrictObjectRules(out, isStrict);
  }

  const result = walk(root, new Set());

  // Emit simplified retained $defs (iterating to fixed point in case a hoisted def references another)
  if (usedHoistedDefs.size > 0) {
    const outDefs: Record<string, JsonSchemaNode> = Object.create(null);
    const processed = new Set<string>();
    for (const name of usedHoistedDefs) {
      if (processed.has(name)) continue;
      processed.add(name);
      const defNode = defs[name];
      if (!defNode) continue;
      const outName = defRenameMap.get(name) ?? name;
      outDefs[outName] = walk(defNode, new Set([name]));
    }
    result[defsKey] = outDefs;
  }

  return result;
}

function applyStrictObjectRules(node: JsonSchemaNode, isStrict: boolean): JsonSchemaNode {
  if (!isStrict || !isPlainObject(node.properties)) return node;

  const props = node.properties as Record<string, JsonSchemaNode>;
  const reqSet = new Set<string>(
    Array.isArray(node.required) ? node.required.filter((x): x is string => typeof x === 'string') : [],
  );

  const nextProps: Record<string, JsonSchemaNode> = Object.create(null);
  const allKeys = Object.keys(props);

  for (const key of allKeys) {
    const prop = props[key]!;
    nextProps[key] = reqSet.has(key)
      ? prop
      : isPlainObject(prop)
        ? widenToNullable(prop)
        : prop
          ? prop
          : { type: 'null' };
  }

  return {
    ...node,
    properties: nextProps,
    required: allKeys,
    additionalProperties: false,
  };
}

/**
 * Remove only optional null placeholders. Choose a union branch only when the
 * wire type or tag identifies it uniquely. Never probe a Zod predicate here:
 * a refinement, transform or default factory can have side effects.
 */
export function stripStrictNulls(rawRoot: JsonSchemaNode, payload: unknown): unknown {
  const defs = isPlainObject(rawRoot.$defs) ? rawRoot.$defs : rawRoot.definitions;

  function resolve(node: JsonSchemaNode): JsonSchemaNode {
    const seen = new Set<JsonSchemaNode>();
    while (typeof node.$ref === 'string' && !seen.has(node)) {
      seen.add(node);
      const name = resolveRefName(node.$ref);
      const target =
        node.$ref === '#'
          ? rawRoot
          : isPlainObject(defs) && Object.hasOwn(defs, name)
            ? defs[name]
            : undefined;
      if (!isPlainObject(target)) break;
      node = target;
    }
    return node;
  }

  function admitsNull(schema: JsonSchemaNode, seen = new Set<JsonSchemaNode>()): boolean {
    const node = resolve(schema);
    if (seen.has(node)) return true;
    seen.add(node);
    if (node.const !== undefined) return node.const === null;
    if (Array.isArray(node.enum)) return node.enum.includes(null);
    if (typeof node.type === 'string') return node.type === 'null';
    if (Array.isArray(node.type)) return node.type.includes('null');
    const branches = node.anyOf ?? node.oneOf;
    if (Array.isArray(branches))
      return branches.some((b) => isPlainObject(b) && admitsNull(b, new Set(seen)));
    if (Array.isArray(node.allOf))
      return node.allOf.every((b) => isPlainObject(b) && admitsNull(b, new Set(seen)));
    // Unconstrained schemas (unknown, any, runtime-only checks) may accept null.
    return !isPlainObject(node.not);
  }

  function clean(schema: JsonSchemaNode, value: unknown): unknown {
    if (value === null || typeof value !== 'object') return value;
    let node = resolve(schema);
    const seen = new Set<JsonSchemaNode>();
    while (Array.isArray(node.anyOf ?? node.oneOf)) {
      if (seen.has(node)) return value;
      seen.add(node);
      const branches = (node.anyOf ?? node.oneOf) as unknown[];
      const type = Array.isArray(value) ? 'array' : 'object';
      const candidates = branches
        .filter(isPlainObject)
        .map(resolve)
        .filter(
          (b) => b.type === undefined || b.type === type || (Array.isArray(b.type) && b.type.includes(type)),
        );
      const disc = detectDiscriminatedUnion(candidates);
      const selected =
        disc && isPlainObject(value)
          ? disc.branches.find((b) => b.tag === value[disc.discriminator])?.schema
          : candidates.length === 1
            ? candidates[0]
            : undefined;
      if (!selected) return value;
      node = selected;
    }
    if (Array.isArray(value)) {
      const prefix = Array.isArray(node.prefixItems)
        ? node.prefixItems
        : Array.isArray(node.items)
          ? node.items
          : [];
      const rest = Array.isArray(node.items) ? node.additionalItems : node.items;
      return value.map((item, i) => {
        const child = prefix[i] ?? rest;
        return isPlainObject(child) ? clean(child, item) : item;
      });
    }
    const props = isPlainObject(node.properties) ? node.properties : {};
    if (!node.properties && !isPlainObject(node.additionalProperties)) return value;
    const required = new Set(Array.isArray(node.required) ? node.required : []);
    const entries: [string, unknown][] = [];
    for (const [key, item] of Object.entries(value)) {
      const declared = Object.hasOwn(props, key);
      const child = declared ? props[key] : node.additionalProperties;
      if (declared && item === null && !required.has(key) && isPlainObject(child) && !admitsNull(child))
        continue;
      entries.push([key, isPlainObject(child) ? clean(child, item) : item]);
    }
    return Object.fromEntries(entries);
  }
  return clean(rawRoot, payload);
}
