// Bundles every tool's query/input/output JSON Schema into one document whose
// `$defs` names are the generated type names in both TypeScript and Rust.
//
// Naming comes only from core: a schema core names — a `.meta({ id })` `$def`
// or a `.meta({ title })` — is one global type; everything else is named by its
// position (`<Tool>Query` + property path), so a contract change never renames
// an unrelated type. Two different shapes under one core name fail generation.
import {
  buildEnforcementContractIr,
  type EnforcementContractIr,
} from '../../src/contracts/schema.ts';
import {
  canonical,
  mapSchemaChildren,
  walkSchema,
  isObject,
  pascal,
  type Json,
  type JsonObject,
} from './json.ts';
import { nameVariants, typeName } from './variant-names.ts';

type ToolRecord = {
  name: string;
  querySchema: JsonObject;
  inputSchema: JsonObject;
  outputSchema: JsonObject;
};

/** Whether `value` is JSON all the way down, as the generated contract is. */
const isJsonValue = (value: unknown): value is Json =>
  value === null ||
  ['boolean', 'number', 'string'].includes(typeof value) ||
  (Array.isArray(value) && value.every(isJsonValue)) ||
  (typeof value === 'object' && Object.values(value).every(isJsonValue));

/** A contract value that must be a JSON object; anything else is a core defect. */
function jsonObject(value: unknown, what: string): JsonObject {
  if (isJsonValue(value) && isObject(value)) return value;
  throw new TypeError(`${what} is not a JSON object`);
}

/** Ignore schema documentation when comparing types, never user fields or literals. */
function withoutNotes({
  title: _title,
  description: _description,
  ...shape
}: JsonObject): JsonObject {
  return shape;
}
const shapeKey = (schema: Json): string =>
  JSON.stringify(canonical(walkSchema(schema, withoutNotes)));

class Definitions {
  readonly defs: Record<string, Json> = {};

  add(name: string, schema: Json): void {
    const existing = this.defs[name];
    if (existing !== undefined && shapeKey(existing) !== shapeKey(schema)) {
      throw new Error(`Conflicting tool-type definition: ${name}`);
    }
    this.defs[name] ??= schema;
  }

  /**
   * Replaces every titled subschema with a `$ref` to one global definition
   * named by the title; use-site annotations stay at the use site.
   */
  hoistTitles(value: Json, root = true): Json {
    if (!isObject(value)) return value;
    const walked = mapSchemaChildren(value, child =>
      this.hoistTitles(child, false)
    );
    if (root || typeof walked.title !== 'string') return walked;
    const name = typeName(walked.title);
    const { title: _title, description, default: fallback, ...shape } = walked;
    this.add(name, { title: name, ...shape });
    return {
      $ref: `#/$defs/${name}`,
      ...(description === undefined ? {} : { description }),
      ...(fallback === undefined ? {} : { default: fallback }),
    };
  }

  reuseQuery(inputName: string, queryName: string): void {
    const target = `#/$defs/${queryName}`;
    const resolve = (reference: string): Json | undefined =>
      reference.startsWith('#/$defs/')
        ? this.defs[reference.slice('#/$defs/'.length)]
        : undefined;
    const expand = (schema: Json, active = new Set<string>()): Json => {
      if (!isObject(schema)) return schema;
      const clean = withoutNotes(schema);
      const reference = clean.$ref;
      if (
        typeof reference === 'string' &&
        Object.keys(clean).length === 1 &&
        !active.has(reference)
      ) {
        const resolved = resolve(reference);
        if (resolved !== undefined)
          return expand(resolved, new Set([...active, reference]));
      }
      return mapSchemaChildren(clean, child => expand(child, active));
    };
    const query = this.defs[queryName];
    if (query === undefined)
      throw new Error(`Missing query definition: ${queryName}`);
    const expandedKey = (value: Json) =>
      JSON.stringify(canonical(expand(value)));
    const expected = expandedKey(query);
    const visited = new Set<JsonObject>();
    const visit = (schema: Json | undefined): void => {
      if (!isObject(schema) || visited.has(schema)) return;
      visited.add(schema);
      if (typeof schema.$ref === 'string') visit(resolve(schema.$ref));
      const queries = isObject(schema.properties)
        ? schema.properties.queries
        : undefined;
      const seenArrays = new Set<JsonObject>();
      const visitArray = (array: Json | undefined): void => {
        if (!isObject(array) || seenArrays.has(array)) return;
        seenArrays.add(array);
        if (typeof array.$ref === 'string') visitArray(resolve(array.$ref));
        if (array.items && expandedKey(array.items) === expected)
          array.items = { $ref: target };
      };
      visitArray(queries);
      for (const key of ['anyOf', 'oneOf', 'allOf']) {
        const branches = schema[key];
        if (Array.isArray(branches)) branches.forEach(visit);
      }
    };
    visit(this.defs[inputName]);
  }
}

function rejectInlineCopy(schema: JsonObject, where: string): void {
  const reference = schema.$ref;
  const title = schema.title;
  if (typeof reference === 'string' && typeof title === 'string') {
    throw new Error(
      `${where}: registered schema ${reference} is copied inline beside its $ref (title ${title}): .describe() on a .meta({ id }) schema clones it. In core, add the note with describedUse(schema, note) from toolContract/useSite.ts, or describe a wrapper such as .optional().`
    );
  }
}

/** Restore the pre-compaction schema view so generated type names stay stable. */
function inlineGenerated(
  schema: Json,
  definitions: Readonly<Record<string, unknown>>,
  active = new Set<string>(),
  where = 'contract'
): Json {
  if (!isObject(schema)) return schema;
  rejectInlineCopy(schema, where);
  const reference = schema.$ref;
  const children = (body: JsonObject) =>
    mapSchemaChildren(body, (child, path) =>
      inlineGenerated(child, definitions, active, `${where}/${path}`)
    );
  if (typeof reference === 'string') {
    const name = reference.startsWith('#/$defs/_h')
      ? reference.slice(8)
      : undefined;
    if (name && /^_h\d+$/.test(name)) {
      if (active.has(name)) throw new Error(`Cyclic generated schema: ${name}`);
      const target = definitions[name];
      if (target === undefined)
        throw new Error(`Missing generated schema: ${name}`);
      const resolved = inlineGenerated(
        jsonObject(target, name),
        definitions,
        new Set([...active, name]),
        name
      );
      const { $ref: _ref, ...siblings } = schema;
      return { ...jsonObject(resolved, name), ...children(siblings) };
    }
  }
  return children(schema);
}

/**
 * typify drops a string `const` (emitting a free `String`); a one-value
 * `enum` means the same and is enforced. Union keywords are left as authored:
 * closed objects can overlap, so `anyOf` is not `oneOf` (see `rustBundle`).
 * The compact IR omits implied primitive types; restore them for stable
 * generated names and typed fields instead of typify's generic Value fallback.
 */
function stringConstsAsEnums(value: Json): Json {
  if (!isObject(value)) return value;
  const walked = mapSchemaChildren(value, stringConstsAsEnums);
  if (walked.type === undefined) {
    const literals = Object.hasOwn(walked, 'const')
      ? [walked.const]
      : walked.enum;
    if (Array.isArray(literals) && literals.length) {
      const first = literals[0];
      if (first === null && literals.every(item => item === null))
        walked.type = 'null';
      else if (
        ['string', 'number', 'boolean'].includes(typeof first) &&
        literals.every(item => typeof item === typeof first)
      )
        walked.type = typeof first;
    }
  }
  if (typeof walked.const === 'string' && walked.enum === undefined) {
    const { const: constant, ...rest } = walked;
    return { ...rest, enum: [constant] };
  }
  return walked;
}

/** One IR tool record's name and schemas, checked as JSON. */
function toolRecord(record: Readonly<Record<string, unknown>>): ToolRecord {
  const { name } = record;
  if (typeof name !== 'string')
    throw new TypeError('A contract tool has no name');
  return {
    name,
    querySchema: jsonObject(record.querySchema, `${name}.querySchema`),
    inputSchema: jsonObject(record.inputSchema, `${name}.inputSchema`),
    outputSchema: jsonObject(record.outputSchema, `${name}.outputSchema`),
  };
}

/**
 * Add one root schema (a tool's query, input or output) and its local `$defs`;
 * a root that only points at its own definition adds nothing more.
 */
function registerRoot(
  definitions: Definitions,
  normalize: (schema: Json, owner?: string) => Json,
  name: string,
  source: JsonObject
): void {
  rejectInlineCopy(source, name);
  const {
    $schema: _schema,
    $defs: inner = {},
    title: _title,
    ...body
  } = source;
  for (const [local, schema] of Object.entries(isObject(inner) ? inner : {})) {
    // Zod emits `__schemaN` for a cyclic schema core left unnamed; a
    // generated type needs a stable, core-owned name.
    if (/^__schema\d+$/.test(local)) {
      throw new Error(
        `${name} has an unnamed recursive schema (${local}); name it in core with .meta({ id })`
      );
    }
    definitions.add(local, {
      ...jsonObject(normalize(schema), local),
      title: local,
    });
  }
  if (body.$ref === `#/$defs/${name}` && Object.keys(body).length === 1) {
    if (definitions.defs[name] === undefined) {
      throw new Error(`${name} references a missing root definition`);
    }
    return;
  }
  definitions.add(name, {
    ...jsonObject(normalize(body, name), name),
    title: name,
  });
}

export function buildToolTypesBundle(
  ir: EnforcementContractIr = buildEnforcementContractIr()
): {
  fingerprint: string;
  bundle: JsonObject;
} {
  const definitions = new Definitions();
  const normalize = (schema: Json, owner?: string): Json => {
    const exclusive = stringConstsAsEnums(inlineGenerated(schema, ir.$defs));
    return definitions.hoistTitles(
      owner && isObject(exclusive) ? nameVariants(exclusive, owner) : exclusive
    );
  };
  const register = (name: string, source: JsonObject): void =>
    registerRoot(definitions, normalize, name, source);
  for (const [name, schema] of Object.entries(ir.$defs)) {
    if (/^_h\d+$/.test(name)) continue;
    const definition = jsonObject(schema, name);
    definitions.add(name, {
      ...jsonObject(
        normalize(definition, name.endsWith('Data') ? name : undefined),
        name
      ),
      title: name,
    });
  }
  register(
    'AnalysisCapabilities',
    jsonObject(ir.analysisCapabilitiesSchema, 'analysisCapabilitiesSchema')
  );
  for (const tool of ir.tools.map(toolRecord)) {
    const base = pascal(tool.name);
    register(`${base}Query`, tool.querySchema);
    register(`${base}Input`, tool.inputSchema);
    register(`${base}Output`, tool.outputSchema);
    // The bulk envelope repeats the row schema; reference the Query type so
    // both languages expose one row type, not two.
    definitions.reuseQuery(`${base}Input`, `${base}Query`);
  }
  return {
    fingerprint: ir.fingerprint,
    bundle: {
      $schema: 'https://json-schema.org/draft/2020-12/schema',
      $comment: `@generated by @octocodeai/config scripts/generate-tool-contract.ts from contract ${ir.fingerprint}; do not edit.`,
      title: 'OctocodeToolTypes',
      $defs: Object.fromEntries(
        Object.entries(definitions.defs).sort(([a], [b]) =>
          a < b ? -1 : a > b ? 1 : 0
        )
      ),
    },
  };
}
