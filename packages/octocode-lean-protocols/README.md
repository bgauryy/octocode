# @octocodeai/octocode-lean-protocols

Use the compact signature for prompts and the JSON projection for discovery. Keep the original Zod validator or Rust deserializer at the call boundary. The compact forms cannot reconstruct arbitrary runtime code.

```bash
npm install @octocodeai/octocode-lean-protocols zod
```

| Measured Surface | Baseline | Measured projection | Savings | First-Try Valid Calls |
|---|---:|---:|---:|---|
| **MCP `tools/list`** ([6-tool example server](./examples/mcp-server.mjs), `/mcp`) | 8,270 B (`inputSchema`: 6,832 B) | **4,750 B** (`inputSchema`: **3,680 B**) | **−42.6%** (up to −61.7%) | **8/8 (100%)** cold small-model replay |
| **MCP `tools/list`** (13 tools, historical core flattening + Lean) | 122,353 B `inputSchema` | **35,531 B** `inputSchema` | **−71.0%** | **93.8%** vs 95.4% plain ([first-call check](#first-call-check)) |
| **Prompt `signature`** (same 13 tools) | 122,353 B | **24,167 B** | **−80.2%** | 90.4% vs 95.4% plain ([first-call check](#first-call-check)) |
| **Rust `rmcp` + `schemars`** ([`rust/`](./rust/), `LeanServer`) | 644 B | **476 B** | **−26.1%** | Live duplex `serde` verified (see parity tests below) |
| **169 Zod 4.6.7 cases** (individual default projections) | 23,230 B | **8,168 B · 2,245 B** | **−64.8% · −90.3%** | Size only |

## Choose the fidelity guarantee

| Mode | What the caller receives | Runtime responsibility |
|---|---|---|
| `lean` (default) | Compact hints replace checks such as bounds. Machine limits, built-in patterns and closed-object markers can disappear. Flattening tagged unions is optional and lossy. | Always parse with the original schema. |
| `preserve` / `SimplifyMode::Preserve` | Keep JSON Schema assertions, annotations, dialect and names. Only simplify bare type unions and redundant string key types. Documents with references stay intact. Other simplification flags are ignored. | Zod throws on types its exporter identifies as unrepresentable. Rust receives the already exported JSON. Both still need their native validators. |
| `strict` | Close fixed objects and make optional keys required and nullable. Dynamic keys and unsupported provider keywords can still need provider-specific handling. | Remove synthetic nulls before validation. Ambiguous branches pass through unchanged. |

```ts
import { z } from 'zod';
import { toLeanSchema, validateProtocolAsync } from '@octocodeai/octocode-lean-protocols';

const input = z.strictObject({
  code: z.string().regex(/^team-/),
  limit: z.int().min(1).default(10),
});
const projection = toLeanSchema(input, { json: { mode: 'preserve' } });
const { schema, json: originalInput } = projection.source();
const parsed = await validateProtocolAsync(schema, { code: 'team-east' });
```

`source()` returns the original Zod instance and a fresh copy of the input JSON captured at compilation. It stays local and is omitted from serialized results. For a byte-exact exported document, retain the original bytes. Rust borrows its input, so the caller already holds the original. Keep any schema containing application code on the server.

Zod has no JSON Schema equivalent for every runtime value. See [Zod's conversion limits](https://zod.dev/json-schema). Set `unrepresentable: 'throw'` to reject those types in lean mode, or explicitly allow `'any'` in preserve mode for a best-effort export. Zod can omit refinements, regex flags and transforms even when export succeeds. A signature is a reading aid. It cannot represent every constraint.

`createLeanTool.call()` awaits Zod once, including async refinements and transforms. Use `validateProtocol` for synchronous schemas and `validateProtocolAsync` for either kind. Rust applications can use `strip_strict_nulls(&raw, args)` before serde. In strict mode `LeanServer` looks up the original tool only for calls containing null. It uses `get_tool` first, then the caller's paginated `list_tools` when needed. Listing errors propagate. A handler that implements `get_tool` avoids that extra work.

---

## Why: The Agent Context Tax

Tool schemas are not paid once — MCP clients and provider tool APIs resend **every registered tool's schema on every turn** of an agent loop:

1. **Validator regexes shatter into junk tokens & dilute attention:** `z.email()`, `z.uuid()` and `z.iso.datetime()` each emit 102–256 character PCRE strings right beside `"format"`. Those regexes fragment into dozens of non-semantic subword tokens that bury actual field descriptions, defaults and enum choices.
2. **Machine-integer & wrapper noise:** `z.int()` injects `±9007199254740991`; Rust `schemars` injects `"$schema"`, `"title"`, `"format": "uint32"`, `"minimum": 0`, and `"anyOf": [T, { "type": "null" }]` on every `Option<T>`.
3. **The same calls for a third of the prompt:** on Octocode's 13 tools, a session's first model call took 70,075 prompt tokens with plain Zod schemas and 24,890 with lean ones, and the model's first tool call was right about as often ([first-call check](#first-call-check)).
4. **The model's view does not have to be the validator:** Models need clear types, required keys, choices, ranges, defaults and cross-field rules. Your server still parses every incoming call with the **unmodified Zod 4 or Rust `serde` schema** (including `.refine()`, `.transform()`, and custom regexes).

> **How much will you save?** Format- and bound-heavy MCP tools save **40–62%** on `tools/list` immediately. Prose-heavy tools (where most bytes are human descriptions) save **8–16%** on JSON Schema `tools/list` (up to **−51%** on discriminated unions with `flattenDiscriminatedUnions: true`), and about **80%** when rendered as `signature`s in CLI help, code-mode or on-demand tool discovery. Publishing flat rows instead of nested unions saves more than any keyword: Octocode's tools do both (**−71%**).

---

## Workflows: Pick Your Integration

```mermaid
flowchart LR
  Z["Zod 4 / Rust schemars"] --> W{"Where does the agent read it?"}
  W -- "@modelcontextprotocol/server (v2)" --> M2["import { McpServer } from '.../mcp'"]
  W -- "Existing McpServer / SDK v1" --> M1["withLeanProtocols(serverOrClass, opts)"]
  W -- "Rust rmcp ServerHandler" --> RS["LeanServer::new(handler)"]
  W -- "AI SDK / OpenAI / Anthropic" --> LZ["toLeanZod(schema, opts) or createLeanTool(...)"]
  W -- "System prompt / CLI / discovery" --> SG["toLeanSchema(schema).signature + SIGNATURE_LEGEND"]
```

| Your Stack / Workflow | Entrypoint | Options Shape | Runtime Behavior |
|---|---|---|---|
| **1. TS MCP Server v2** (`@modelcontextprotocol/server`) | `import { McpServer } from '@octocodeai/octocode-lean-protocols/mcp'` | `{ lean?: LeanMcpOptions }` (flat) | 1-line import swap; `tools/list` serves Lean JSON Schema, `tools/call` runs full Zod 4 |
| **2. Existing `McpServer` or MCP SDK v1** (`@modelcontextprotocol/sdk` + Zod 4) | `withLeanProtocols(serverOrClass, opts?)` | `LeanMcpOptions` (flat) | Zero MCP SDK dependency; hooks instance (before/after `registerTool`/`tool`) or returns subclass |
| **3. Rust MCP Server** (`rmcp` + `schemars`) | `LeanServer::new(handler)` / `LeanServer::with_options(h, opts)` / `lean_tool(t, &opts)` | `LeanRmcpOptions` | Wraps any `rmcp::ServerHandler`; `list_tools` serves Lean JSON Schema, `call_tool` runs `serde` |
| **4. Vercel AI SDK / Standard Schema v1 / Single Tool** | `toLeanZod(schema, opts?)` | `SimplifyOptions` (flat) | Non-mutating prototype delegate (`TSchema`); works anywhere Zod 4 or `~standard.jsonSchema` is accepted |
| **5. OpenAI Structured Outputs (`strict: true`)** | `toLeanZod(s, { mode: 'strict' })` or `createLeanTool({ ..., options: { json: { mode: 'strict' } } })` | `mode: 'strict'` | Rewrites fixed objects (`additionalProperties: false`, all keys required + nullable) and **auto-normalizes `null` → omitted** on `.optional()`/`.default()` fields |
| **6. System Prompts / CLI Help / On-Demand Discovery** | `toLeanSchema(schema, opts)` + `SIGNATURE_LEGEND` | `LeanSchemaOptions` (`{ json?, signature? }`) | Smallest form (about −80%), and the least accurate one when it replaces a tool's JSON Schema ([first-call check](#first-call-check)); pair with `validateProtocol(schema, input)` |

---

## Quickstart

### 1. TypeScript MCP Server (`@modelcontextprotocol/server` v2 — 1-line swap)

```ts
import { McpServer } from '@octocodeai/octocode-lean-protocols/mcp';
import { StdioServerTransport } from '@modelcontextprotocol/server/stdio';
import { z } from 'zod';

const server = new McpServer({ name: 'greeting-server', version: '1.0.0' });

server.registerTool(
  'invite_user',
  {
    description: 'Invite a teammate',
    inputSchema: z.object({
      email: z.email().describe('Invitee address'),
      teamId: z.uuid(),
      role: z.enum(['admin', 'member']).default('member'),
      expiresInDays: z.int().min(1).max(30).optional(),
    }),
  },
  async ({ email, role }) => ({
    content: [{ type: 'text', text: `Invited ${email} as ${role}` }],
  }),
);

await server.connect(new StdioServerTransport());
```

### 2. Hook an Existing `McpServer` (v1 or v2) or Single Zod Schema

```ts
import { z } from 'zod';
import { McpServer } from '@modelcontextprotocol/server'; // or '@modelcontextprotocol/sdk/server/mcp.js'
import { toLeanZod, withLeanProtocols } from '@octocodeai/octocode-lean-protocols';

const server = withLeanProtocols(new McpServer({ name: 'my-server', version: '1.0.0' }));
// Or subclass without global prototype mutation: const LeanServer = withLeanProtocols(McpServer);
// Or wrap one schema (always call toLeanZod LAST, after .extend() / .pick() / .refine()):
const leanInput = toLeanZod(z.object({ email: z.email(), teamId: z.uuid() }));
```

### 3. Rust + `rmcp` ([`rust/`](./rust/))

```rust
use octocode_lean_protocols::{
    LeanRmcpOptions, LeanSchemaOptions, LeanServer, SIGNATURE_LEGEND, SimplifyMode,
    SimplifyOptions, lean_tool, render_signature, simplify_json_schema, to_lean_schema,
};
use rmcp::ServiceExt;

// Default 1-line wrapper around any rmcp::ServerHandler:
let service = LeanServer::new(my_handler)
    .serve(rmcp::transport::stdio())
    .await?;

// Or with custom options (e.g. shorten shared $defs, keep output_schema untouched):
let opts = LeanRmcpOptions {
    simplify: SimplifyOptions {
        shorten_def_names: true,
        ..Default::default()
    },
    include_output_schema: false,
};
let custom_service = LeanServer::with_options(my_handler, opts);
```

### 4. Prompts, Claude / OpenAI Tool APIs & Runnable Example

```ts
import { SIGNATURE_LEGEND, createLeanTool, toLeanSchema } from '@octocodeai/octocode-lean-protocols';

const tool = createLeanTool({
  name: 'invite_user',
  description: 'Invite a user to a team',
  schema: inviteUser,
  handler: async (args) => ({ invited: args.email }),
});

tool.inputSchema;     // Lean JSON Schema -> pass to Claude input_schema / OpenAI parameters
tool.promptSignature; // invite_user({ email: str<email> /* Invitee address */, ... }) // Invite a user to a team
SIGNATURE_LEGEND;     // Include once in your system prompt when serving signatures
await tool.call(rawInput);

const { json, signature, stats } = toLeanSchema(inviteUser);
```

Try the shipped 6-tool example server locally (supports `--raw` vs default lean mode, plus `--call` for CLI replay):

```bash
node packages/octocode-lean-protocols/examples/mcp-server.mjs --call invite_user '{"email":"maya@startup.io","workspaceId":"550e8400-e29b-41d4-a716-446655440000"}'
```

---

## Before and After

```ts
import { z } from 'zod';

const inviteUser = z.object({
  email: z.email().describe('Invitee address'),
  teamId: z.uuid(),
  role: z.enum(['admin', 'member']).default('member'),
  expiresInDays: z.int().min(1).max(30).optional(),
});
```

<details>
<summary>Raw <code>z.toJSONSchema(inviteUser)</code>: 666 bytes, 259 tokens</summary>

```json
{
  "$schema": "https://json-schema.org/draft/2020-12/schema",
  "type": "object",
  "properties": {
    "email": {
      "type": "string",
      "format": "email",
      "pattern": "^(?:[A-Za-z0-9_'+\\-]+\\.)*[A-Za-z0-9_'+\\-]*[A-Za-z0-9_+-]@(?:[A-Za-z0-9][A-Za-z0-9\\-]*\\.)+[A-Za-z]{2,}$",
      "description": "Invitee address"
    },
    "teamId": {
      "type": "string",
      "format": "uuid",
      "pattern": "^([0-9a-fA-F]{8}-[0-9a-fA-F]{4}-[1-8][0-9a-fA-F]{3}-[89abAB][0-9a-fA-F]{3}-[0-9a-fA-F]{12}|00000000-0000-0000-0000-000000000000|ffffffff-ffff-ffff-ffff-ffffffffffff)$"
    },
    "role": { "default": "member", "type": "string", "enum": ["admin", "member"] },
    "expiresInDays": { "type": "integer", "minimum": 1, "maximum": 30 }
  },
  "required": ["email", "teamId"]
}
```

</details>

**Lean JSON Schema** (served on MCP `tools/list` — 329 bytes, **−50.6%**):

```json
{
  "type": "object",
  "properties": {
    "email": { "type": "string", "description": "Invitee address (fmt:email)" },
    "teamId": { "type": "string", "description": "fmt:uuid" },
    "role": { "type": "string", "enum": ["admin", "member"], "description": "default:\"member\"" },
    "expiresInDays": { "type": "integer", "description": "[1..30]" }
  },
  "required": ["email", "teamId"]
}
```

**Prompt `signature`** (43 tokens, **−83%**):

```ts
{ email: str<email> /* Invitee address */, teamId: str<uuid>, role?: "admin" | "member" = "member", expiresInDays?: int[1..30] }
```

**Runtime validation failure** (`validateProtocol` / `createLeanTool.call`):

```text
Protocol validation failed. Fix these fields:
- email: Invalid email address (invalid_format)
- teamId: Invalid UUID (invalid_format)
- expiresInDays: Too big: expected number to be <=30 (too_big)
```

---

## Edge-Case Playbook

| Scenario / Edge Case | What Happens & Recommended Option |
|---|---|
| **OpenAI Structured Outputs (`mode: 'strict'`) + `.optional()` / `.default()`** | Strict CFG requires every property in `required` and widens optional fields to `T \| null` (adding ~9% tokens vs raw JSON Schema). When OpenAI sends `null` for an omitted optional/defaulted key, `toLeanZod(..., { mode: 'strict' })`, `createLeanTool`, and `validateProtocol(..., { mode: 'strict' })` **automatically strip `null` back to omitted** while preserving true `.nullable()` fields. |
| **Client-side AJV validation & MCP `outputSchema`** | Default `'lean'` mode folds `format`, `pattern`, `minimum`, `default`, etc. into `description` micro-tags (`fmt:email`, `[1..30]`, `range:(0..1)`). Use `mode: 'preserve'` when a downstream validator must enforce the exported constraints. To leave MCP `outputSchema` completely untouched for strict client-side `structuredContent` checks, pass `includeOutputSchema: false`. |
| **`.refine()`, `.transform()`, `.pipe()`** | `inputSchema` always advertises wire *input* (`io: 'input'`); `outputSchema` advertises wire *output* (`io: 'output'`). Cross-field `.refine()` rules still execute at runtime — surface them to the model with `.meta({ rule: 'endIso > startIso' })` (rendered as `rule:...` in JSON descriptions and `/* @rule: ... */` in signatures). |
| **`z.strictObject()` & Rust `#[serde(deny_unknown_fields)]`** | `'lean'` mode omits `additionalProperties: false` by default to save tokens. Pass `preserveStrict: true` when unknown keys will be rejected at runtime so the agent sees the closed-object constraint. |
| **Chaining after `toLeanZod(schema)`** | Wrap **last**: Zod methods like `.extend()`, `.pick()`, `.partial()` construct a new raw Zod instance from `_zod.def`. Call `toLeanZod(base.extend(...))`, not `toLeanZod(base).extend(...)`. Calling `toLeanZod(toLeanZod(s))` or `toLeanSchema(toLeanZod(s))` is idempotent. |
| **`flattenDiscriminatedUnions: true` & MCP SDK v1** | Merges `oneOf`/`anyOf` sharing a `const` discriminator into one flat object with a dispatch note, widening colliding property types across branches (e.g. `["string", "number"]`). Also note: `@modelcontextprotocol/sdk` v1's `normalizeObjectSchema` drops top-level `z.union` / `z.discriminatedUnion` unless flattened or upgraded to `@modelcontextprotocol/server` v2. |
| **`z.record()` key schemas** | Bare `z.record(z.string(), ...)` strips redundant `propertyNames: { type: "string" }` and `additionalProperties: {}`; constrained keys like `z.record(z.email(), ...)` preserve `propertyNames`. |
| **Shared / cyclic `$defs` & Draft-07 `definitions`** | Single-use acyclic `$defs` inline automatically; multi-use and recursive (`z.lazy()`) `$defs` stay hoisted (and rename to `d0`, `d1`, … with `shortenDefNames: true`). Standard Schema `target: 'draft-07'` preserves `definitions` and `#/definitions/...` pointers; nested `toLeanZod` sub-schemas with `$defs` delegate safely so `#/$defs/...` pointers are never orphaned. |

---

## Benchmarks & Cold Agent Evaluation

### 1. Shipped 6-Tool Example MCP Server ([`examples/mcp-server.mjs`](./examples/mcp-server.mjs), measured via `mcp-surface.mjs`)

| Tool | Features Exercised | Raw `@modelcontextprotocol/server` | Lean `/mcp` (`shortenDefNames: true`) | Savings |
|---|---|---:|---:|---:|
| `query_audit_log` | `uuid`, `email`, `ipv4`, `iso.datetime`, `int[1..200]=50` | 1,728 B | **662 B** | **−61.7%** |
| `set_quota_overrides` | `record(email, int[0..10000])`, shared `TimeWindow` `$defs` | 1,760 B | **819 B** | **−53.5%** |
| `invite_user` | `email`, `uuid`, `enum+default`, `.refine()`, `outputSchema` | 1,679 B | **945 B** | **−43.7%** |
| `create_webhook` | `uuid`, `url`, `array(enum)[1..4]`, `secret[16..128]` | 942 B | **678 B** | **−28.0%** |
| `deploy_release` | custom 40-hex SHA regex, exclusive `(0..1)` `canaryWeight` | 956 B | **706 B** | **−26.2%** |
| `send_notification` | 3-branch `discriminatedUnion` (`email`, `webhook`, `sms` E.164) | 1,205 B | **940 B** | **−22.0%** |
| **Total MCP Surface** | **All 6 tools (`inputSchema` + `outputSchema` + metadata)** | **8,270 B** | **4,750 B** | **−42.6%** |

- **Cold small-model agent interview & live replay (`flash`):** An isolated small-model agent given *only* the captured Lean `tools/list` JSON (zero source files, zero examples, zero retries) generated **8/8 (100%) valid first-try live tool calls** across all 6 tools (including omitting defaults, `0.15` exclusive `canaryWeight`, E.164 `+14155550142`, email-keyed quota maps, and shared `#/$defs/d0` time windows).
- **Blinded LLM-as-a-Judge (`n = 5` tools, Protocol A vs Protocol B unnamed):** Rated Lean **8.5 / 10** vs Raw **6.0 / 10** overall (**9.0 vs 6.0** on tool-call clarity, **8.5 vs 3.0** on signal-to-noise).

### 2. `octocode-mcp` production schemas

[The contract generator](../octocode-config/scripts/tool-contract/presentation.ts) calls `simplifyJsonSchema` in **preserve** mode on core's flat schemas and renders agent signatures from query rows. Native embeds these artifacts. The MCP server runs neither the TypeScript SDK hook nor a second Rust simplifier. [The contract tests](../octocode-config/tests/lean-mcp-schemas.test.ts) compare the generated schemas with core, including the history view without clone access.

The December 12 working tree gives the following UTF-8 byte totals. Each column sums the compact JSON serialization or raw signature strings in `contract/cli-presentation.json`. These exclude tool descriptions, instructions and runtime additions.

| Full catalog | Core input schemas | Preserved inputs | Query rows as JSON | Query signatures |
|---|---:|---:|---:|---:|
| 13 tools without a key | 35,499 | 35,499 | 30,743 | 24,116 |
| 14 tools with a key | 42,926 | 42,926 | 37,803 | 28,954 |

The previous settings (`preserveStrict: true`, `foldBoundsIntoDescription: false`) saved 45 bytes across the 14 input schemas. Only `clasify` changed. Signatures save 23.4% over the corresponding 14 query rows, before any shared legend. They are for readers. Use the JSON envelope for tool discovery.

#### Historical end-to-end projection

The comparison below includes core's work to project Zod into flat public fields. It measures both stages together.

| Surface (13 tools, `full` preset) | `inputSchema` Bytes | vs plain Zod 4 |
|---|---:|---:|
| Plain `z.toJSONSchema()` of the published fields | 122,353 B | baseline |
| Flat core projection followed by Lean JSON Schema | **35,531 B** | **−71.0%** |
| `signature` of the same rows | **24,167 B** | **−80.2%** |

#### First-call check

80 research questions, each asked three times in a fresh session of Claude Haiku 5.5 (2026-12-12). The session has the 13 live tools and may make one call. A call counts when the server takes it and its reply holds the answer. The same server ran behind all three forms; only the schemas the model saw differ.

| Schema the model sees | Right first call | vs plain Zod (95% interval) | Calls refused | Prompt tokens |
|---|---:|---:|---:|---:|
| Plain Zod 4 JSON Schema | **95.4%** (229/240) | baseline | 0 | 70,075 |
| **Lean JSON Schema** | **93.8%** (225/240) | −1.7 points (−5.4 to +1.3) | 4 | **24,890** |
| `signature` in the description | **90.4%** (217/240) | −5.0 points (−10.8 to −0.8) | 5 | 21,813 |

- **The JSON arm used 36% of the baseline prompt tokens.** The interval includes both a decline and a small improvement in first-call accuracy.
- **Keep `signature` for text a model or a person reads on demand.** As a replacement for a tool's JSON Schema it saves 12% more tokens and is measurably less accurate.
- One small model and one set of tools: measure your own before switching.

#### Whole answers

10 GitHub questions, answered once with each form by Claude Sonnet 5.5 at high effort and graded blind (2026-12-12):

| Schema the model sees | Quality (0–10) | Cost | First prompt |
|---|---:|---:|---:|
| Plain Zod 4 JSON Schema | 9.8 | $0.797 | 42,345 tokens |
| **Lean JSON Schema** | 9.5 | **$0.736** | **14,804 tokens** |

The host's text, instructions and schemas fill the first prompt and are cached: the first question writes them and later
ones read them at 1/40 of the price. That is why a prompt 65% smaller cut the bill by 8% here; a session that
starts with a cold cache saves more. Ten questions cannot tell 9.5 from 9.8.

### 3. Cross-Language TS ↔ Rust Parity ([`tests/parity.test.ts`](./tests/parity.test.ts))

[`tests/parity.test.ts`](./tests/parity.test.ts) sends the same JSON Schemas to Rust and TypeScript. It compares the serialized JSON text, signatures, UTF-8 byte counts, percentage reductions and supplied strict payloads. The generated cases cover both directions, Draft 7 and 2020-12, five option profiles, each standalone and nested [Zod fixture](./tests/zod4-fixture.ts), the combined schema and every installed Core tool. [Focused fixtures](./fixtures/parity-cases.json) cover collisions, numeric names, escaped references and recursion. [Independent Ajv tests](./tests/preserve.test.ts) compare acceptance with the Zod export.

Run `yarn verify` from this package. After updating Zod, run `node scripts/update-zod-patterns.mjs` with Node 24 or newer and review the diff. It snapshots exact built-in patterns for the standalone Rust crate. An unfamiliar regex is retained. Re-run both suites with the same Zod version before release. Rust struct literals for `SignatureOptions` should use `..Default::default()` for added fields. Exhaustive matches on `SimplifyMode` must include `Preserve`.

---

## API Reference

### TypeScript Root (`@octocodeai/octocode-lean-protocols`)

| Export | Signature & Options Type | Returns |
|---|---|---|
| `withLeanProtocols` | `(serverOrClass, options?: LeanMcpOptions)` *(flat options)* | Hooked `server` (`TServer`) or subclass (`TClass`) |
| `toLeanZod` | `(schema: TSchema, options?: ZodProjectionOptions)` *(flat options)* | Non-mutating prototype delegate typed `TSchema` |
| `toLeanSchema` | `(schema: z.ZodType, options?: LeanSchemaOptions)` *(`{ json?, signature? }`)* | `{ json, signature, stats, source() }` |
| `validateProtocolAsync` | Same arguments as `validateProtocol` | Promise of the same result shape |
| `validateProtocol` | `(schema: TSchema, input: unknown, options?: ValidateOptions)` | `{ ok: true, data }` or `{ ok: false, issues, feedback }` |
| `createLeanTool` | `({ name, description, schema, handler, options?: LeanSchemaOptions })` | `{ name, description, inputSchema, promptSignature, stats, schema, call }` |
| `SIGNATURE_LEGEND` | `string` constant | 1-line legend for system prompts (includes `/* @rule: ... */`) |
| `renderSignature` | `(jsonSchema: JsonSchemaNode, options?: SignatureOptions)` | `{ declarations, body, notations }`: a JSON Schema's signature, its hoisted `type` lines apart, and the notations it uses. It writes only the bound sides the schema states (`int[0..100]`, `int≥1`, `str[≤50]`), never an open `-inf`, `inf` or `0`. Each shape is spelled once: `$defs` entries that state one shape (notes included) share one declaration, an inline copy of a declared shape is written by its name, and an `allOf` over a declared shape reads `Name & { …only what it adds }` |
| `simplifyJsonSchema` | `(jsonSchema: JsonSchemaNode, options?: SimplifyOptions)` | The lean JSON Schema of a schema you already hold as JSON. Octocode's MCP `tools/list` is written with it, with `preserveStrict: true` and `foldBoundsIntoDescription: false`, so limits stay keywords a client can check |
| `signatureLegend` | `(notations?: Iterable<SignatureNotation>)` | The legend for just those notations (multiline `//` forms included); no argument: `SIGNATURE_LEGEND` |

### TypeScript MCP Subpath (`@octocodeai/octocode-lean-protocols/mcp`)

| Export | Description |
|---|---|
| `McpServer` / `LeanMcpServer` | ES subclass of `@modelcontextprotocol/server`'s `McpServer` accepting `{ lean?: LeanMcpOptions }` in constructor options (`LeanMcpServerOptions`) |

### Rust Crate ([`packages/octocode-lean-protocols/rust`](./rust/))

| Export | Description |
|---|---|
| `stringify_schema` | `(&Value) -> String` writes JavaScript-compatible floating-point text for exported schemas and retains native integer precision. Use this serializer for byte parity. |
| `strip_strict_nulls` | `(&Value, Value) -> Value` using the original schema |
| `LeanServer<H>` | `rmcp::ServerHandler` wrapper (`LeanServer::new(h)` / `LeanServer::with_options(h, LeanRmcpOptions)`) |
| `lean_tool` | `(tool: rmcp::model::Tool, options: &LeanRmcpOptions) -> rmcp::model::Tool` |
| `to_lean_schema` | `(schema: &Value, options: &LeanSchemaOptions) -> LeanSchemaResult` |
| `simplify_json_schema` | `(root: &Value, options: &SimplifyOptions) -> Value` |
| `render_signature` / `SIGNATURE_LEGEND` | `(schema: &Value, options: &SignatureOptions) -> String` + prompt legend constant |

### Requirements

- **TypeScript / JS:** Node.js `>=20`, ESM only, `zod ^4.0.0` peer dependency (optional `@modelcontextprotocol/server ^2.0.0` peer dependency only when importing `/mcp`).
- **Rust:** Edition 2024, `serde` + `serde_json` (`rmcp` feature enabled by default; disable with `default-features = false` for standalone JSON Schema simplification).
