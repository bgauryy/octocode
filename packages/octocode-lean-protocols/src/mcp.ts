import { z } from 'zod';
import { simplifyJsonSchema, stripStrictNulls } from './simplify.js';
import {
  ORIGINAL_ZOD_SCHEMA,
  assertZod4Schema,
  extractZod4JsonSchema,
  isZod4RawShape,
  isZod4Schema,
  unwrapLeanZod,
} from './zod4.js';
import type {
  JsonSchemaNode,
  LeanMcpOptions,
  McpServerConstructor,
  McpServerLike,
  ZodProjectionOptions,
} from './types.js';

interface StandardJsonSchemaMethod {
  (options?: { target?: string; libraryOptions?: Record<string, unknown> }): JsonSchemaNode;
}

interface StandardSchemaProps {
  readonly version: number;
  readonly vendor: string;
  readonly validate: (value: unknown) => unknown;
  readonly jsonSchema?: {
    readonly input: StandardJsonSchemaMethod;
    readonly output: StandardJsonSchemaMethod;
  };
  readonly types?: unknown;
}

interface ProcessJsonSchemaCtx {
  io?: string;
  target?: string;
  processors?: Record<
    string,
    (schema: unknown, ctx: ProcessJsonSchemaCtx, json: JsonSchemaNode, params: unknown) => void
  >;
}

interface ProcessJsonSchemaParams {
  path?: readonly unknown[];
}

interface ZodInternalShape {
  def?: { type?: string };
  parent?: unknown;
  run?: (payload: { value: unknown; issues: unknown[] }, ctx: unknown) => unknown;
  toJSONSchema?: () => unknown;
  processJSONSchema?: (
    ctx: ProcessJsonSchemaCtx,
    json: JsonSchemaNode,
    params: ProcessJsonSchemaParams,
  ) => void;
  [key: string]: unknown;
}

interface RegisteredToolRecord {
  inputSchema?: unknown;
  outputSchema?: unknown;
  outputSchemaJson?: unknown;
  update?: (updates: Record<string, unknown>) => unknown;
}

interface RegisteredToolHandle {
  update?: (updates: Record<string, unknown>) => unknown;
}

interface McpServerInternal extends McpServerLike {
  _registeredTools?: Record<string, RegisteredToolRecord>;
  _toolInputSchemaJson?: Record<string, unknown>;
}

/** @internal */
export interface LeanHookState {
  simplifyOptions: ZodProjectionOptions;
  includeOutputSchema: boolean;
}

const ZOD_KEY = '_zod';
const REGISTERED_TOOLS_KEY = '_registeredTools';
const TOOL_INPUT_SCHEMA_CACHE_KEY = '_toolInputSchemaJson';

const HOOKED_REGISTER_TOOL = Symbol.for('@octocodeai/octocode-lean-protocols/orig-register-tool');
const HOOKED_TOOL = Symbol.for('@octocodeai/octocode-lean-protocols/orig-tool');
const HOOKED_UPDATE = Symbol.for('@octocodeai/octocode-lean-protocols/orig-update');
const LEAN_STATE = Symbol.for('@octocodeai/octocode-lean-protocols/lean-state');

function normalizeStandardTarget(target?: string): string | undefined {
  if (!target || target === 'draft-2020-12') return undefined;
  if (target === 'draft-07' || target === 'draft-7') return 'draft-7';
  if (target === 'draft-04' || target === 'draft-4') return 'draft-4';
  if (target === 'openapi-3.0') return 'openapi-3.0';
  return target;
}

/**
 * Wraps a Zod 4 schema in a non-mutating prototype delegate that emits Lean JSON Schema
 * wherever a consumer inspects its JSON Schema (`z.toJSONSchema()`, `z4mini.toJSONSchema()`,
 * `@modelcontextprotocol/sdk` v1, `@modelcontextprotocol/server` v2, or any Standard JSON Schema
 * v1 consumer), while delegating 100% of runtime validation (formats, bounds, defaults,
 * transforms, refinements) to the original unmodified Zod 4 schema.
 */
export function toLeanZod<TSchema extends z.ZodType>(
  schema: TSchema,
  options: ZodProjectionOptions = {},
): TSchema {
  assertZod4Schema(schema);
  const original = unwrapLeanZod(schema);
  const isStrict = options.mode === 'strict';
  const rawForStrict = isStrict ? extractZod4JsonSchema(original, 'input', undefined, options) : undefined;
  const normalizeInput = (value: unknown): unknown =>
    rawForStrict ? stripStrictNulls(rawForStrict, value) : value;

  const cache = new Map<string, JsonSchemaNode>();
  const getLean = (io: 'input' | 'output', rawTarget?: string): JsonSchemaNode => {
    const target = normalizeStandardTarget(rawTarget);
    const key = `${io}:${target ?? 'draft-2020-12'}`;
    let cached = cache.get(key);
    if (!cached) {
      cached = simplifyJsonSchema(
        io === 'input' && !target && rawForStrict
          ? rawForStrict
          : extractZod4JsonSchema(original, io, target, options),
        options,
      );
      cache.set(key, cached);
    }
    return structuredClone(cached);
  };

  // Eagerly compute the default input view so invalid options or schemas fail fast.
  getLean('input');

  // Pure JS prototype delegation: preserves `instanceof`, every method, and never mutates `original`.
  const wrapped = Object.create(original) as TSchema;

  Object.defineProperty(wrapped, ORIGINAL_ZOD_SCHEMA, {
    value: original,
    enumerable: false,
    writable: false,
    configurable: false,
  });

  // Zod 4 classic pre-binds `parse` / `safeParse` / `parseAsync` / `safeParseAsync` as own
  // properties bound to `original`, so in `mode: 'strict'` we rebind them on `wrapped` to normalize
  // OpenAI `null` values on optional/defaulted keys before delegating to `original`.
  if (isStrict) {
    Object.assign(wrapped, {
      parse: (data: unknown, params?: never) => original.parse(normalizeInput(data), params),
      safeParse: (data: unknown, params?: never) => original.safeParse(normalizeInput(data), params),
      parseAsync: (data: unknown, params?: never) => original.parseAsync(normalizeInput(data), params),
      safeParseAsync: (data: unknown, params?: never) =>
        original.safeParseAsync(normalizeInput(data), params),
    });
  }

  // Override `_zod` on the child object so `z.toJSONSchema` and `z4mini.toJSONSchema` (MCP SDK v1)
  // emit our lean schema for both `io: 'input'` and `io: 'output'`, honoring `ctx.target`.
  // Clearing `parent` prevents Zod's `flattenRef` from looking up an unvisited `.refine()` parent.
  const origZod = (original as unknown as Record<string, ZodInternalShape>)[ZOD_KEY];
  if (origZod) {
    const origRun = origZod.run;
    const wrappedZod = Object.create(origZod) as ZodInternalShape;
    Object.assign(wrappedZod, origZod, {
      parent: undefined,
      toJSONSchema: undefined,
      ...(isStrict && typeof origRun === 'function'
        ? {
            run(payload: { value: unknown; issues: unknown[] }, ctx: unknown) {
              return origRun({ ...payload, value: normalizeInput(payload.value) }, ctx);
            },
          }
        : {}),
      processJSONSchema(ctx: ProcessJsonSchemaCtx, json: JsonSchemaNode, params: ProcessJsonSchemaParams) {
        const io = ctx?.io === 'output' ? 'output' : 'input';
        const lean = getLean(io, ctx?.target);
        const isNested = Array.isArray(params?.path) && params.path.length > 0;
        const hasLocalDefs =
          '$defs' in lean ||
          'definitions' in lean ||
          (isNested && JSON.stringify(lean).includes('"$ref":"#"'));

        // If nested inside another z.object() and this sub-schema relies on root-relative $defs,
        // delegate to Zod's default processor so `#/$defs/...` pointers are never orphaned.
        if (isNested && hasLocalDefs) {
          const defType = origZod.def?.type;
          const fallback = defType ? ctx?.processors?.[defType] : undefined;
          if (fallback) {
            fallback(wrapped, ctx, json, params);
            return;
          }
        }

        for (const key of Object.keys(json)) {
          delete json[key];
        }
        Object.assign(json, lean);
      },
    });
    Object.defineProperty(wrapped, ZOD_KEY, {
      value: wrappedZod,
      enumerable: false,
      writable: false,
      configurable: false,
    });
  }

  // Override Standard Schema `~standard.jsonSchema` (MCP SDK v2 & Standard Schema v1 consumers)
  // while keeping `validate` delegated straight to the original unmodified schema.
  const origStandard = (original as unknown as { '~standard'?: StandardSchemaProps })['~standard'];
  if (origStandard) {
    const wrappedStandard: StandardSchemaProps = {
      ...origStandard,
      ...(isStrict
        ? {
            validate: (value: unknown) => origStandard.validate(normalizeInput(value)),
          }
        : {}),
      jsonSchema: {
        input: (opts) => getLean('input', opts?.target),
        output: (opts) => getLean('output', opts?.target),
      },
    };
    Object.defineProperty(wrapped, '~standard', {
      value: wrappedStandard,
      enumerable: false,
      writable: false,
      configurable: false,
    });
  }

  return wrapped;
}

/** @internal */
export function wrapMaybeZod(schema: unknown, options: ZodProjectionOptions): unknown {
  if (isZod4Schema(schema)) return toLeanZod(schema, options);
  if (isZod4RawShape(schema)) return toLeanZod(z.object(schema), options);
  return schema;
}

/** @internal */
export function patchToolConfig(config: unknown, state: LeanHookState): unknown {
  if (typeof config !== 'object' || config === null) return config;
  const cfg = config as Record<string, unknown>;
  const patched: Record<string, unknown> = { ...cfg };
  if ('inputSchema' in cfg && cfg.inputSchema !== undefined) {
    patched.inputSchema = wrapMaybeZod(cfg.inputSchema, state.simplifyOptions);
  }
  if (state.includeOutputSchema && 'outputSchema' in cfg && cfg.outputSchema !== undefined) {
    patched.outputSchema = wrapMaybeZod(cfg.outputSchema, state.simplifyOptions);
  }
  return patched;
}

/** @internal */
export function wrapToolHandle(handle: unknown, state: LeanHookState): unknown {
  if (typeof handle !== 'object' || handle === null) return handle;
  const record = handle as RegisteredToolHandle & Record<symbol, unknown>;
  if (typeof record.update !== 'function') return handle;

  const origUpdate =
    (record[HOOKED_UPDATE] as ((updates: Record<string, unknown>) => unknown) | undefined) ?? record.update;
  record[HOOKED_UPDATE] = origUpdate;

  Object.defineProperty(record, 'update', {
    configurable: true,
    writable: true,
    enumerable: true,
    value(this: unknown, updates: Record<string, unknown>) {
      if (typeof updates === 'object' && updates !== null) {
        const nextUpdates: Record<string, unknown> = { ...updates };
        if ('paramsSchema' in nextUpdates && nextUpdates.paramsSchema !== undefined) {
          nextUpdates.paramsSchema = wrapMaybeZod(nextUpdates.paramsSchema, state.simplifyOptions);
        }
        if ('inputSchema' in nextUpdates && nextUpdates.inputSchema !== undefined) {
          nextUpdates.inputSchema = wrapMaybeZod(nextUpdates.inputSchema, state.simplifyOptions);
        }
        if (
          state.includeOutputSchema &&
          'outputSchema' in nextUpdates &&
          nextUpdates.outputSchema !== undefined
        ) {
          nextUpdates.outputSchema = wrapMaybeZod(nextUpdates.outputSchema, state.simplifyOptions);
        }
        return origUpdate.call(this, nextUpdates);
      }
      return origUpdate.call(this, updates);
    },
  });

  return handle;
}

function upgradeToolRecord(
  server: McpServerInternal,
  name: string,
  tool: RegisteredToolRecord,
  state: LeanHookState,
): void {
  const inputCache = server[TOOL_INPUT_SCHEMA_CACHE_KEY];
  if (tool.inputSchema !== undefined) {
    tool.inputSchema = wrapMaybeZod(tool.inputSchema, state.simplifyOptions);
    if (inputCache && name in inputCache) {
      delete inputCache[name];
    }
  }
  if (state.includeOutputSchema && tool.outputSchema !== undefined) {
    tool.outputSchema = wrapMaybeZod(tool.outputSchema, state.simplifyOptions);
    if ('outputSchemaJson' in tool) {
      tool.outputSchemaJson = undefined;
    }
  }
  wrapToolHandle(tool, state);
}

function upgradeExistingTools(server: McpServerInternal, state: LeanHookState): void {
  const registered = server[REGISTERED_TOOLS_KEY];
  if (typeof registered !== 'object' || registered === null) return;

  for (const [name, tool] of Object.entries(registered)) {
    if (typeof tool !== 'object' || tool === null) continue;
    upgradeToolRecord(server, name, tool, state);
  }
}

function toHookState(options: LeanMcpOptions): LeanHookState {
  const { includeOutputSchema = true, ...simplifyOptions } = options;
  return { simplifyOptions, includeOutputSchema };
}

/**
 * Attaches Lean Protocols as a zero-dependency plugin on either:
 * - an MCP `McpServer` **instance** (`withLeanProtocols(new McpServer(...))`), or
 * - an `McpServer` **class constructor** (`const LeanServer = withLeanProtocols(McpServer)`),
 *   returning a clean ES subclass with prototype-level overrides and zero global mutation.
 *
 * Works with both `@modelcontextprotocol/server` (v2) and `@modelcontextprotocol/sdk` (v1),
 * whether applied before or after `registerTool()` / `tool()`, while keeping full Zod 4
 * runtime validation and TypeScript types.
 */
export function withLeanProtocols<TServer extends McpServerLike>(
  server: TServer,
  options?: LeanMcpOptions,
): TServer;
export function withLeanProtocols<TClass extends McpServerConstructor>(
  ServerClass: TClass,
  options?: LeanMcpOptions,
): TClass;
export function withLeanProtocols(
  target: McpServerLike | McpServerConstructor,
  options: LeanMcpOptions = {},
): McpServerLike | McpServerConstructor {
  if (typeof target === 'function') {
    const state = toHookState(options);
    const LeanMcpServerMixin = class extends target {
      override registerTool(name: unknown, config: unknown, ...rest: unknown[]) {
        const handle = super.registerTool(name, patchToolConfig(config, state), ...rest);
        return wrapToolHandle(handle, state);
      }
    };

    if (typeof target.prototype?.tool === 'function') {
      const baseTool = target.prototype.tool as (...args: unknown[]) => unknown;
      Object.defineProperty(LeanMcpServerMixin.prototype, 'tool', {
        configurable: true,
        writable: true,
        enumerable: false,
        value(this: McpServerInternal, name: unknown, ...rest: unknown[]) {
          const handle = baseTool.call(this, name, ...rest);
          const entry = typeof name === 'string' ? this[REGISTERED_TOOLS_KEY]?.[name] : undefined;
          if (entry) upgradeToolRecord(this, name as string, entry, state);
          return wrapToolHandle(handle, state);
        },
      });
    }

    return LeanMcpServerMixin;
  }

  if (typeof target !== 'object' || target === null || typeof target.registerTool !== 'function') {
    throw new TypeError(
      'withLeanProtocols() expects an MCP server instance (with `registerTool`) or an McpServer class constructor.',
    );
  }

  const server = target;
  const internal = server as unknown as McpServerInternal & Record<symbol, unknown>;
  const nextState = toHookState(options);

  // Reuse a single mutable state box per server so re-calling `withLeanProtocols(server, opts)`
  // updates previously returned tool handles without stacking wrappers.
  const existingState = internal[LEAN_STATE] as LeanHookState | undefined;
  const state: LeanHookState = existingState ? Object.assign(existingState, nextState) : nextState;
  internal[LEAN_STATE] = state;

  // 1. Upgrade any tools that were already registered before `withLeanProtocols(server)` was called.
  upgradeExistingTools(internal, state);

  // 2. Hook `registerTool(name, config, cb)` on the server instance (idempotent on repeated calls).
  const origRegisterTool =
    (internal[HOOKED_REGISTER_TOOL] as ((...args: unknown[]) => unknown) | undefined) ??
    internal.registerTool;
  internal[HOOKED_REGISTER_TOOL] = origRegisterTool;

  Object.defineProperty(internal, 'registerTool', {
    configurable: true,
    writable: true,
    enumerable: false,
    value(this: unknown, name: unknown, config: unknown, ...rest: unknown[]) {
      const handle = origRegisterTool.call(this, name, patchToolConfig(config, state), ...rest);
      return wrapToolHandle(handle, state);
    },
  });

  // 3. Hook legacy v1 `tool(name, ...args)` if present so all v1 overloads stay supported.
  if (typeof internal.tool === 'function') {
    const origTool =
      (internal[HOOKED_TOOL] as ((...args: unknown[]) => unknown) | undefined) ?? internal.tool;
    internal[HOOKED_TOOL] = origTool;

    Object.defineProperty(internal, 'tool', {
      configurable: true,
      writable: true,
      enumerable: false,
      value(this: McpServerInternal, name: unknown, ...rest: unknown[]) {
        const handle = origTool.call(this, name, ...rest);
        const entry = typeof name === 'string' ? this[REGISTERED_TOOLS_KEY]?.[name] : undefined;
        if (entry) upgradeToolRecord(this, name as string, entry, state);
        return wrapToolHandle(handle, state);
      },
    });
  }

  return server;
}
