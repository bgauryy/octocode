// The JSON the tool-contract generator reads and writes, and its guards.
export type Json =
  null | boolean | number | string | Json[] | { [key: string]: Json };
export type JsonObject = { [key: string]: Json };

export const isObject = (value: Json | undefined): value is JsonObject =>
  !!value && typeof value === 'object' && !Array.isArray(value);

export const pascal = (value: string): string =>
  value.charAt(0).toUpperCase() + value.slice(1);

const schemaMaps = new Set([
  '$defs',
  'definitions',
  'properties',
  'patternProperties',
  'dependentSchemas',
]);
const schemaArrays = new Set([
  'allOf',
  'anyOf',
  'oneOf',
  'prefixItems',
  'x-checks',
]);
const schemaValues = new Set([
  'additionalProperties',
  'unevaluatedProperties',
  'propertyNames',
  'items',
  'additionalItems',
  'unevaluatedItems',
  'contains',
  'not',
  'if',
  'then',
  'else',
  // Octocode's x-checks entries carry two JSON Schemas.
  'when',
  'assert',
]);

/** Transform children only at schema positions. Property names and literal JSON
 * in const/default/examples/enum must survive even when they look like keywords. */
export function mapSchemaChildren(
  schema: JsonObject,
  visit: (schema: Json, path: string, named: boolean) => Json
): JsonObject {
  return Object.fromEntries(
    Object.entries(schema).map(([key, value]) => {
      if (schemaMaps.has(key) && isObject(value))
        return [
          key,
          Object.fromEntries(
            Object.entries(value).map(([name, child]) => [
              name,
              visit(
                child,
                `${key}/${name}`,
                key === '$defs' || key === 'definitions'
              ),
            ])
          ),
        ];
      if (
        (schemaArrays.has(key) || schemaValues.has(key)) &&
        Array.isArray(value)
      )
        return [
          key,
          value.map((child, i) => visit(child, `${key}/${i}`, false)),
        ];
      return [key, schemaValues.has(key) ? visit(value, key, false) : value];
    })
  );
}

export function walkSchema(
  schema: Json,
  visit: (schema: JsonObject, named: boolean) => Json,
  named = false
): Json {
  if (!isObject(schema)) return schema;
  return visit(
    mapSchemaChildren(schema, (child, _path, isNamed) =>
      walkSchema(child, visit, isNamed)
    ),
    named
  );
}

export const canonical = (value: Json): Json =>
  Array.isArray(value)
    ? value.map(canonical)
    : isObject(value)
      ? Object.fromEntries(
          Object.entries(value)
            .sort(([left], [right]) =>
              left < right ? -1 : left > right ? 1 : 0
            )
            .map(([key, child]) => [key, canonical(child)])
        )
      : value;
