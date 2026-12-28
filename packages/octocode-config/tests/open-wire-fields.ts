import {
  isObject,
  type Json,
  type JsonObject,
} from '../scripts/tool-contract/json.ts';

// Visit schema positions only. A default, example or x-checks predicate
// describes data or validation, not a new TypeScript/Rust wire field.
// Every local reference target is visited once under its own definition.
export function openWireFields(defs: JsonObject): string[] {
  const paths: string[] = [];
  const visit = (schema: Json, path: string, intersection = false): void => {
    if (schema === false) return;
    if (!isObject(schema)) {
      if (schema === true && !intersection) paths.push(path);
      return;
    }
    if (
      !intersection &&
      ![
        'type',
        '$ref',
        'enum',
        'const',
        'allOf',
        'anyOf',
        'oneOf',
        'not',
        'properties',
      ].some(key => key in schema)
    ) {
      paths.push(path);
    }
    for (const key of ['properties', 'patternProperties', '$defs']) {
      const fields = schema[key];
      if (isObject(fields)) {
        for (const [name, field] of Object.entries(fields)) {
          visit(
            field,
            `${path}/${key}/${name.replaceAll('~', '~0').replaceAll('/', '~1')}`
          );
        }
      }
    }
    // An allOf member can add only a pattern or bound to a typed sibling.
    // It does not introduce a separate value, but its properties still do.
    for (const key of ['anyOf', 'oneOf', 'allOf', 'prefixItems']) {
      const branches = schema[key];
      if (Array.isArray(branches))
        branches.forEach((branch, i) =>
          visit(branch, `${path}/${key}/${i}`, key === 'allOf')
        );
    }
    if (schema.type === 'array' || 'items' in schema)
      visit(schema.items ?? true, `${path}/items`);
    if (schema.type === 'object' || 'additionalProperties' in schema)
      visit(
        schema.additionalProperties ?? true,
        `${path}/additionalProperties`
      );
  };
  for (const [name, def] of Object.entries(defs)) visit(def, name);
  return paths.sort();
}
