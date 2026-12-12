import type { JsonSchemaNode, SimplifyOptions } from './types.js';
import { zodBuiltinPatterns, zodPatternFormats } from './zod4.js';

const SAFE_INT_MIN = -Number.MAX_SAFE_INTEGER;
const SAFE_INT_MAX = Number.MAX_SAFE_INTEGER;
const FLOAT64_MIN = -Number.MAX_VALUE;
const FLOAT64_MAX = Number.MAX_VALUE;

export function isPlainObject(value: unknown): value is JsonSchemaNode {
  return typeof value === 'object' && value !== null && !Array.isArray(value);
}

/** True if `format` is one Zod 4 writes its own regex for, so a top-level `pattern` beside it is Zod's. */
export function hasZodPatternFormat(node: JsonSchemaNode): boolean {
  return typeof node.format === 'string' && zodPatternFormats().has(node.format);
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
  if (typeof node.pattern === 'string' && !hasZodPatternFormat(node)) consider(node.pattern);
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
  const idx = ref.lastIndexOf('/');
  return idx >= 0 ? ref.slice(idx + 1) : ref;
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
  const defs: Record<string, JsonSchemaNode> = {};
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
    const excludes =
      typeof open === 'number' && (typeof closed !== 'number' || open * sign >= closed * sign);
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

function mergeCollidingFlatProperty(
  existing: JsonSchemaNode,
  incoming: JsonSchemaNode,
): JsonSchemaNode {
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
 * (or CFG-safe OpenAI Structured Outputs schema when `mode: 'strict'`).
 *
 * Uses cost-aware `$ref` inlining: single-use or tiny non-cyclic `$defs` are inlined, while
 * multi-referenced shared `$defs` are simplified in place and retained in `$defs` so schemas
 * never expand on DAGs.
 */
export function simplifyJsonSchema(
  root: JsonSchemaNode,
  options: SimplifyOptions = {},
): JsonSchemaNode {
  const mode = options.mode ?? 'lean';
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

      const refName = resolveRefName(ref);
      const target = defs[refName];
      if (!target) return besideRef({ $ref: ref }); // not defined here: keep it as is
      if (seenRefs.has(refName) && !hoistedDefs.has(refName)) {
        hoistedDefs.add(refName); // re-entered while inlining: keep the cycle as a $ref
        defRenameMap.set(refName, shortenDefNames ? `d${shortIdx++}` : refName);
      }
      if (hoistedDefs.has(refName)) {
        usedHoistedDefs.add(refName);
        return besideRef({ $ref: `#/${defsKey}/${defRenameMap.get(refName) ?? refName}` });
      }
      const nextSeen = new Set(seenRefs);
      nextSeen.add(refName);
      return walk({ ...target, ...siblings }, nextSeen);
    }

    // 2. Smart allOf handling: primitive allOf vs object intersection allOf
    if (Array.isArray(node.allOf)) {
      const rawParts = node.allOf.filter(isPlainObject);
      const isPrimitiveAllOf = typeof node.type === 'string' && node.type !== 'object';

      // Primitive allOf (Zod 4 `.regex()` on a format or a second `.regex()`): when bounds fold,
      // the general walk below reads the parts through collectBoundHints.
      if (isPrimitiveAllOf && !foldBounds) {
        const { formats, regexes } = classifyStringPatterns(node);
        const stripped: JsonSchemaNode = { ...node };
        delete stripped.allOf;
        const base = walk(stripped, seenRefs);
        if (base.format === undefined && formats.length > 0) base.format = formats[0];
        const extras: JsonSchemaNode[] = regexes
          .filter((regex) => regex !== base.pattern)
          .map((regex) => ({ pattern: regex }));
        for (const { pattern: _pattern, ...rest } of rawParts) {
          if (Object.keys(rest).length > 0) extras.push(walk(rest, seenRefs));
        }
        const [only] = extras;
        const onlyPattern =
          extras.length === 1 && only && Object.keys(only).length === 1 ? only.pattern : undefined;
        if (typeof onlyPattern === 'string' && base.pattern === undefined) {
          base.pattern = onlyPattern;
        } else if (extras.length > 0) {
          base.allOf = extras;
        }
        return base;
      }

      if (!isPrimitiveAllOf) {
        // Object intersection allOf
        const mergedProps: Record<string, JsonSchemaNode> = {};
        const mergedRequired = new Set<string>();
        const mergedRules: string[] = [...extractRules(node)];
        let strictFlag = node.additionalProperties === false;

        for (const part of rawParts) {
          const walkedPart = walk(part, seenRefs);
          if (isPlainObject(walkedPart.properties)) {
            for (const [pk, pv] of Object.entries(walkedPart.properties)) {
              if (isPlainObject(pv)) mergedProps[pk] = pv;
            }
          }
          if (Array.isArray(walkedPart.required)) {
            for (const reqKey of walkedPart.required) {
              if (typeof reqKey === 'string') mergedRequired.add(reqKey);
            }
          }
          if (walkedPart.additionalProperties === false) strictFlag = true;
        }

        const mergedObj: JsonSchemaNode = {
          type: 'object',
          properties: mergedProps,
        };
        if (mergedRequired.size > 0) {
          mergedObj.required = [...mergedRequired];
        }
        if (preserveStrict && (isStrict || strictFlag)) {
          mergedObj.additionalProperties = false;
        }
        const descParts: string[] = [];
        if (typeof node.description === 'string' && node.description.trim()) {
          descParts.push(node.description.trim());
        }
        for (const r of mergedRules) descParts.push(`rule:${r}`);
        if (descParts.length > 0) {
          mergedObj.description = descParts.join(' ');
        }
        return applyStrictObjectRules(mergedObj, isStrict);
      }
    }

    // 3. Collapse 2-branch nullable anyOf / oneOf
    const unionKey = Array.isArray(node.anyOf) ? 'anyOf' : Array.isArray(node.oneOf) ? 'oneOf' : null;
    if (unionKey) {
      const branches = node[unionKey] as unknown[];
      if (branches.length === 2) {
        const nullBranch = branches.find((b) => isPlainObject(b) && b.type === 'null');
        const mainBranch = branches.find((b) => isPlainObject(b) && b.type !== 'null');
        if (nullBranch && isPlainObject(mainBranch)) {
          const cleaned = walk(mainBranch, seenRefs);
          if (typeof cleaned.type === 'string') {
            cleaned.type = [cleaned.type, 'null'];
            if (Array.isArray(cleaned.enum) && !cleaned.enum.includes(null)) {
              cleaned.enum = [...cleaned.enum, null];
            }
            const outerHints = foldBounds ? collectBoundHints(node) : [];
            const baseDesc =
              typeof node.description === 'string' && node.description.trim()
                ? node.description.trim()
                : typeof cleaned.description === 'string'
                  ? cleaned.description
                  : '';
            if (outerHints.length > 0 || baseDesc) {
              cleaned.description = joinDescriptionWithHints(baseDesc, outerHints);
            }
            return cleaned;
          }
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
                flatProps[pk] =
                  pk in flatProps ? mergeCollidingFlatProperty(flatProps[pk]!, pv) : pv;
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
    const hints = foldBounds ? collectBoundHints(node) : [];
    const hasBuiltinFormat = hasZodPatternFormat(node);
    const isPrimitiveAllOf =
      Array.isArray(node.allOf) && typeof node.type === 'string' && node.type !== 'object';

    const out: JsonSchemaNode = {};

    for (const [k, v] of Object.entries(node)) {
      if (ALWAYS_STRIP_KEYS.has(k)) continue;
      if (foldBounds && FOLDED_BOUND_KEYS.has(k)) continue;
      if ((k === 'minimum' || k === 'maximum') && isZodDefaultBound(node, k)) continue;
      if (hasBuiltinFormat && k === 'pattern') continue;
      if (isPrimitiveAllOf && k === 'allOf') continue; // folded into description by collectBoundHints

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

      if (k === 'properties' && isPlainObject(v)) {
        const nextProps: Record<string, JsonSchemaNode> = {};
        for (const [pk, pv] of Object.entries(v)) {
          nextProps[pk] = isPlainObject(pv) ? walk(pv, seenRefs) : (pv as JsonSchemaNode);
        }
        out.properties = nextProps;
      } else if (k === 'items') {
        if (isPlainObject(v)) {
          out.items = walk(v, seenRefs);
        } else if (Array.isArray(v)) {
          out.items = v.map((item) => (isPlainObject(item) ? walk(item, seenRefs) : item));
        } else {
          out.items = v;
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
      } else if ((k === 'anyOf' || k === 'oneOf') && Array.isArray(v)) {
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
    const outDefs: Record<string, JsonSchemaNode> = {};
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
    Array.isArray(node.required)
      ? node.required.filter((x): x is string => typeof x === 'string')
      : [],
  );

  const nextProps: Record<string, JsonSchemaNode> = {};
  const allKeys = Object.keys(props);

  for (const key of allKeys) {
    const prop = props[key]!;
    nextProps[key] = reqSet.has(key) ? prop : widenToNullable(prop);
  }

  return {
    ...node,
    properties: nextProps,
    required: allKeys,
    additionalProperties: false,
  };
}

function schemaAdmitsNull(node: JsonSchemaNode, defs: Record<string, JsonSchemaNode>): boolean {
  const resolved = resolveRefTarget(node, defs);
  if (resolved.type === 'null') return true;
  if (Array.isArray(resolved.type) && resolved.type.includes('null')) return true;
  if (Array.isArray(resolved.enum) && resolved.enum.includes(null)) return true;
  for (const key of ['anyOf', 'oneOf'] as const) {
    const branches = resolved[key];
    if (
      Array.isArray(branches) &&
      branches.some((b) => isPlainObject(b) && schemaAdmitsNull(b, defs))
    ) {
      return true;
    }
  }
  return false;
}

function resolveRefTarget(
  node: JsonSchemaNode,
  defs: Record<string, JsonSchemaNode>,
  seen = new Set<string>(),
): JsonSchemaNode {
  if (typeof node.$ref === 'string') {
    const refName = resolveRefName(node.$ref);
    if (refName && !seen.has(refName) && isPlainObject(defs[refName])) {
      seen.add(refName);
      return resolveRefTarget(defs[refName], defs, seen);
    }
  }
  return node;
}

/**
 * Normalizes a payload produced under OpenAI Structured Outputs (`mode: 'strict'`), where
 * every optional/defaulted property was widened to `T | null` and added to `required`.
 * Omits `null` on optional properties whose original Zod schema does not accept `null`,
 * so `.optional()` and `.default(...)` work seamlessly at runtime.
 */
export function stripStrictNulls(rawRoot: JsonSchemaNode, payload: unknown): unknown {
  const defs: Record<string, JsonSchemaNode> = isPlainObject(rawRoot.$defs)
    ? (rawRoot.$defs as Record<string, JsonSchemaNode>)
    : isPlainObject(rawRoot.definitions)
      ? (rawRoot.definitions as Record<string, JsonSchemaNode>)
      : {};

  function clean(schemaNode: JsonSchemaNode, value: unknown): unknown {
    const node = resolveRefTarget(schemaNode, defs);
    if (Array.isArray(value)) {
      const itemSchema = isPlainObject(node.items) ? node.items : null;
      return itemSchema ? value.map((item) => clean(itemSchema, item)) : value;
    }
    if (!isPlainObject(value)) return value;

    const props = isPlainObject(node.properties)
      ? (node.properties as Record<string, JsonSchemaNode>)
      : null;
    if (!props) return value;

    const reqSet = new Set<string>(
      Array.isArray(node.required)
        ? node.required.filter((x): x is string => typeof x === 'string')
        : [],
    );

    const out: Record<string, unknown> = {};
    for (const [k, v] of Object.entries(value)) {
      const propSchema = props[k];
      if (v === null && propSchema && !reqSet.has(k) && !schemaAdmitsNull(propSchema, defs)) {
        continue;
      }
      out[k] = propSchema ? clean(propSchema, v) : v;
    }
    return out;
  }

  return clean(rawRoot, payload);
}
