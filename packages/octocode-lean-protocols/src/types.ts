import type { z } from 'zod';

/** Plain JSON Schema object node (Draft-07 / Draft 2020-12). */
export type JsonSchemaNode = Record<string, unknown>;

/** Output mode for Lean JSON Schema normalization. */
export type SimplifyMode = 'lean' | 'strict' | 'preserve';

export interface SimplifyOptions {
  /**
   * - `'lean'` (default): Maximum boilerplate reduction for standard MCP / tool APIs.
   * - `'preserve'`: retain validation keywords and annotations. Ignore lossy presentation flags.
   * - `'strict'`: provider-oriented object rewriting (`additionalProperties: false`,
   *   every property in `required`, optional fields widened to nullable, unions kept intact).
   */
  mode?: SimplifyMode;
  /**
   * Keep `additionalProperties: false` from `z.strictObject()` in `'lean'` mode.
   * Always true in `'strict'` mode. Default: `false`.
   */
  preserveStrict?: boolean;
  /**
   * Opt-in flattening of discriminated unions (`oneOf`/`anyOf` sharing a `const` discriminator)
   * into a single flat object with a dispatch description. Ignored in `'strict'` mode.
   * Default: `false`.
   */
  flattenDiscriminatedUnions?: boolean;
  /**
   * Fold constraint keywords (`format`, `pattern`, `minLength`, `minimum`, `default`, etc.)
   * into compact description micro-tags. Default: `true`.
   */
  foldBoundsIntoDescription?: boolean;
  /**
   * Shorten multi-referenced `$defs` keys (e.g. `GraphScopeincludeProvenance` -> `d0`)
   * when keeping shared `$defs` in `'lean'` mode. Default: `false`.
   */
  shortenDefNames?: boolean;
}

export interface SignatureOptions {
  /** Emit indented multi-line layout for objects and `@switch` unions. Default: `false`. */
  multiline?: boolean;
  /** Include field `/* description *\/` comments. Default: `true`. */
  includeDescriptions?: boolean;
  /** Include `@rule(...)` annotations from `.meta({ rule / rules })`. Default: `true`. */
  includeRules?: boolean;
  /** Annotate `additionalProperties: false` objects with `/* strict *\/`. Default: `false`. */
  showStrict?: boolean;
}

export interface ZodProjectionOptions extends SimplifyOptions {
  /** Zod export fallback. Defaults to 'throw' in preserve mode and 'any' otherwise. */
  unrepresentable?: 'any' | 'throw';
}

export interface LeanSchemaOptions {
  /** Options for the lean JSON Schema (`json`). */
  json?: ZodProjectionOptions;
  /** Options for the TypeScript-like signature (`signature`). */
  signature?: SignatureOptions;
}

export interface LeanSchemaStats {
  /** UTF-8 byte length of compact JSON.stringify(rawJsonSchema). */
  rawBytes: number;
  /** UTF-8 byte length of compact JSON.stringify(leanJsonSchema). */
  jsonBytes: number;
  /** UTF-8 byte length of the signature string. */
  signatureBytes: number;
  /** Percentage byte reduction from raw JSON Schema to Lean JSON Schema. */
  jsonReductionPct: number;
  /** Percentage byte reduction from raw JSON Schema to the signature. */
  signatureReductionPct: number;
}

export interface LeanSchemaResult<TSchema extends z.ZodType = z.ZodType> {
  /** Local only. Recover the original validator and a fresh copy of its unsimplified input export. */
  source(): { schema: TSchema; json: JsonSchemaNode };
  /** Protocol-valid Lean (or Strict) JSON Schema. */
  json: JsonSchemaNode;
  /** Token-dense TypeScript-like signature string for prompts, CLI help and code mode. */
  signature: string;
  /** Byte-level reduction measurements against raw Zod 4 `z.toJSONSchema` output. */
  stats: LeanSchemaStats;
}

export interface ValidationIssue {
  /** Dot-separated field path (`"<root>"` when empty). */
  path: string;
  /** Zod 4 issue code (e.g. `"too_big"`, `"invalid_type"`). */
  code: string;
  /** Human-readable Zod 4 issue message. */
  message: string;
}

export type ValidationResult<T> =
  { ok: true; data: T } | { ok: false; issues: ValidationIssue[]; feedback: string };

export interface ValidateOptions {
  /**
   * When `'strict'`, normalizes `null` back to omitted (`undefined`) on optional/defaulted
   * fields that OpenAI Structured Outputs (`mode: 'strict'`) widened to nullable.
   */
  mode?: SimplifyMode;
}

export interface LeanToolConfig<TSchema extends z.ZodType, TOutput = unknown> {
  name: string;
  description: string;
  schema: TSchema;
  handler: (args: z.output<TSchema>) => Promise<TOutput> | TOutput;
  options?: LeanSchemaOptions;
}

export type LeanToolCallResult<TOutput = unknown> =
  { isError: false; content: TOutput } | { isError: true; content: string; issues: ValidationIssue[] };

export interface LeanTool<TSchema extends z.ZodType, TOutput = unknown> {
  name: string;
  description: string;
  /** Protocol-valid Lean (or Strict) JSON Schema for MCP / Provider tool APIs. */
  inputSchema: JsonSchemaNode;
  /** `name(signature) // description` line for system prompts and code mode. */
  promptSignature: string;
  /** Byte reduction stats relative to raw Zod 4 JSON Schema. */
  stats: LeanSchemaStats;
  /** Original unmodified Zod 4 schema retained for boundary validation. */
  schema: TSchema;
  /** Validate `rawInput` against the original Zod 4 schema and invoke `handler`. */
  call: (rawInput: unknown) => Promise<LeanToolCallResult<TOutput>>;
}

/** Options for `withLeanProtocols(server, options?)`. */
export interface LeanMcpOptions extends ZodProjectionOptions {
  /**
   * Also convert `outputSchema` to Lean JSON Schema when registered on the MCP server.
   * Default: `true`.
   */
  includeOutputSchema?: boolean;
}

/**
 * Minimal structural interface matching both `@modelcontextprotocol/sdk` (v1) and
 * `@modelcontextprotocol/server` (v2) `McpServer` instances without taking a dependency on either.
 */
export interface McpServerLike {
  // eslint-disable-next-line @typescript-eslint/no-explicit-any
  registerTool(...args: any[]): any;
  // eslint-disable-next-line @typescript-eslint/no-explicit-any
  tool?(...args: any[]): any;
}

/** Constructor type for any `McpServer`-compatible class (SDK v1 or v2). */
// eslint-disable-next-line @typescript-eslint/no-explicit-any
export type McpServerConstructor<TServer extends McpServerLike = McpServerLike> = new (...args: any[]) => TServer;
