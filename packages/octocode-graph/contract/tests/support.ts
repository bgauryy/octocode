import {
  DIRECT_TOOL_DEFINITIONS,
  publishedInput,
  publishedInputSchema,
  publishedJson,
  publishedRowSchema,
} from '@octocodeai/octocode-core/schema';
import { z } from 'zod';

/** A one-row bulk result envelope around a tool's row data. */
export const envelope = (data: Record<string, unknown>) => ({
  results: [{ index: 0, data }],
});

/** Emitted JSON the tests walk by literal paths; a wrong path fails the assertion. */
// oxlint-disable-next-line typescript/no-explicit-any -- the shape is what each test asserts
export type EmittedJson = Record<string, any>;

export function tool(name: string) {
  const found = DIRECT_TOOL_DEFINITIONS.find(entry => entry.name === name);
  if (!found) throw new Error(`No tool definition: ${name}`);
  return found;
}

/** The listed input schema, or `exact`: every form native enforces. */
export const published = (
  name: string,
  view: 'queries' | 'exact' = 'queries'
): EmittedJson =>
  view === 'exact'
    ? { type: 'object', ...publishedJson(publishedInput(tool(name))) }
    : publishedInputSchema(tool(name));

/** A row field's note in the exact row, which also holds unlisted fields. */
export function rowNote(name: string, field: string): string | undefined {
  const row: EmittedJson = publishedRowSchema(tool(name));
  return row.properties?.[field]?.description;
}

export const exportSchema = (
  schema: z.ZodType,
  options: { io: 'input' | 'output' }
) => z.toJSONSchema(schema, options);

/** The `operation` values one query form takes. */
export function operationValues(form: z.ZodObject): string[] {
  const { operation } = form.shape;
  if (!(operation instanceof z.ZodType)) return [];
  const schema = z.toJSONSchema(operation, { io: 'input' });
  return (schema.enum ?? [schema.const]).filter(
    value => typeof value === 'string'
  );
}
