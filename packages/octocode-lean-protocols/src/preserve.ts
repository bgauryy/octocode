import type { JsonSchemaNode } from './types.js';

// Only remove assertions implied by JSON itself. A pointer can name *any*
// keyword, so preserve the complete document when a reference is present.
export function preserveSchema(root: JsonSchemaNode): JsonSchemaNode {
  const copy = structuredClone(root);
  if (/"\$(?:ref|dynamicRef|recursiveRef)"\s*:/.test(JSON.stringify(root))) return copy;
  function visit(value: unknown): void {
    if (!value || typeof value !== 'object' || Array.isArray(value)) return;
    const node = value as JsonSchemaNode;
    for (const [key, child] of Object.entries(node)) {
      if (
        ['properties', 'patternProperties', 'dependentSchemas', '$defs', 'definitions'].includes(key) &&
        child &&
        typeof child === 'object'
      )
        Object.values(child).forEach(visit);
      if (
        [
          'items',
          'prefixItems',
          'allOf',
          'oneOf',
          'anyOf',
          'additionalItems',
          'additionalProperties',
          'contains',
          'not',
          'if',
          'then',
          'else',
        ].includes(key)
      ) {
        if (Array.isArray(child)) child.forEach(visit);
        else visit(child);
      }
    }
    const names = node.propertyNames as JsonSchemaNode | undefined;
    if (names?.type === 'string' && Object.keys(names).length === 1) delete node.propertyNames;
    // A bare primitive union has no branch annotations or constraints to lose.
    if (
      node.type === undefined &&
      Array.isArray(node.anyOf) &&
      node.anyOf.length &&
      node.anyOf.every((b) => b && typeof b.type === 'string' && Object.keys(b).length === 1)
    ) {
      node.type = [...new Set(node.anyOf.map((b) => b.type))];
      delete node.anyOf;
    }
  }
  visit(copy);
  return copy;
}
