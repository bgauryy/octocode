import Ajv2020 from 'ajv/dist/2020.js';
import type { ZodType } from 'zod';
import { isCliView } from './run.js';
import type { CliSpec, JsonSchema, ToolAnnotations } from './spec.js';

export interface ToolRegistrar {
  registerTool(
    name: string,
    config: {
      description?: string;
      inputSchema?: unknown;
      title?: string;
      outputSchema?: unknown;
      annotations?: ToolAnnotations;
    },
    callback: (
      args: Record<string, unknown>,
      context?: { signal?: AbortSignal; mcpReq?: { signal?: AbortSignal } }
    ) => Promise<{
      content: Array<{ type: 'text'; text: string }>;
      structuredContent?: Record<string, unknown>;
      isError?: boolean;
    }>
  ): unknown;
}

export function jsonSchemaStandard(schema: JsonSchema): {
  '~standard': Record<string, unknown>;
} {
  const ajv = new Ajv2020({
    allErrors: true,
    strict: false,
    validateSchema: false,
  });
  const validate = ajv.compile(schema);
  return {
    '~standard': {
      version: 1,
      vendor: '@octocodeai/mcp-to-cli',
      validate: (value: unknown) => {
        if (validate(value)) return { value };
        const issues = (validate.errors ?? []).map(error => ({
          message: error.message ?? 'invalid',
          ...(error.instancePath
            ? { path: error.instancePath.split('/').filter(Boolean) }
            : {}),
        }));
        return { issues };
      },
      jsonSchema: {
        input: () => schema,
        output: () => schema,
      },
    },
  };
}

export function mcpServerOptions(spec: CliSpec): { instructions: string } {
  return { instructions: spec.instructions };
}

function toolText(result: unknown): string {
  if (isCliView(result)) return result.text;
  if (typeof result === 'string') return result;
  if (result === undefined) return '';
  return JSON.stringify(result);
}

function plainObject(value: unknown): Record<string, unknown> | undefined {
  return value && typeof value === 'object' && !Array.isArray(value)
    ? (value as Record<string, unknown>)
    : undefined;
}

function toolMessage(result: unknown, hasOutputSchema: boolean): {
  content: Array<{ type: 'text'; text: string }>;
  structuredContent?: Record<string, unknown>;
  isError?: boolean;
} {
  if (isCliView(result)) {
    const json = plainObject(result.json);
    if (json) {
      const structured = plainObject(json.structuredContent);
      const isError = json.isError === true ? true : undefined;
      if (structured || isError) {
        return {
          content: [{ type: 'text', text: result.text }],
          ...(structured ? { structuredContent: structured } : {}),
          ...(isError ? { isError: true } : {}),
        };
      }
    }
  }
  const structured = hasOutputSchema && !isCliView(result) ? plainObject(result) : undefined;
  return {
    content: [{ type: 'text', text: toolText(result) }],
    ...(structured ? { structuredContent: structured } : {}),
  };
}

export function registerOn(server: ToolRegistrar, spec: CliSpec): void {
  for (const command of spec.commands) {
    const inputSchema: ZodType | ReturnType<typeof jsonSchemaStandard> =
      command.source === 'zod'
        ? (command.schema as ZodType)
        : jsonSchemaStandard(
            command.inputSchema ?? { type: 'object', properties: {} }
          );
    const outputSchema = command.outputSchema
      ? jsonSchemaStandard(command.outputSchema)
      : undefined;
    server.registerTool(
      command.mcpName ?? command.name,
      {
        description: command.description,
        inputSchema,
        ...(command.title ? { title: command.title } : {}),
        ...(outputSchema ? { outputSchema } : {}),
        ...(command.annotations ? { annotations: command.annotations } : {}),
      },
      async (args, context) => {
        try {
          return toolMessage(
            await command.run(args ?? {}, {
              signal: context?.signal ?? context?.mcpReq?.signal,
            }),
            Boolean(outputSchema)
          );
        } catch (error) {
          const structured =
            error && typeof error === 'object'
              ? plainObject(
                  (error as { structuredContent?: unknown }).structuredContent
                )
              : undefined;
          if (structured) {
            return {
              content: [
                {
                  type: 'text',
                  text: error instanceof Error ? error.message : String(error),
                },
              ],
              structuredContent: structured,
              isError: true,
            };
          }
          throw error;
        }
      }
    );
  }
}
