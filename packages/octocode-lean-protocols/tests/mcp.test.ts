import { describe, expect, it } from 'vitest';
import { z } from 'zod';
import * as z4mini from 'zod/v4-mini';
import { McpServer, InMemoryTransport } from '@modelcontextprotocol/server';
import { Client } from '@modelcontextprotocol/client';
import { TOOL_DEFINITIONS } from '@octocodeai/octocode-core/mcp';
import {
  SIGNATURE_LEGEND,
  createLeanTool,
  toLeanSchema,
  toLeanZod,
  validateProtocol,
  withLeanProtocols,
} from '../src/index.js';
import { LeanMcpServer, type LeanMcpServerOptions } from '../src/mcp-server.js';

const inviteUser = z
  .object({
    email: z.email().describe('Invitee address'),
    teamId: z.uuid(),
    role: z.enum(['admin', 'member']).default('member'),
    expiresInDays: z.int().min(1).max(30).optional(),
  })
  .refine((v) => !v.email.endsWith('@blocked.test'), {
    message: 'Domain is blocked',
    path: ['email'],
  });

const utf8Bytes = (value: unknown): number => Buffer.byteLength(JSON.stringify(value), 'utf8');

async function connectPair(server: McpServer): Promise<{ client: Client; close: () => Promise<void> }> {
  const [clientTransport, serverTransport] = InMemoryTransport.createLinkedPair();
  const client = new Client({ name: 'lean-test-client', version: '1.0.0' });
  await Promise.all([server.connect(serverTransport), client.connect(clientTransport)]);
  return {
    client,
    close: async () => {
      await Promise.all([client.close(), server.close()]);
    },
  };
}

describe('toLeanZod', () => {
  it('emits lean JSON Schema for z.toJSONSchema, z4mini.toJSONSchema (SDK v1) and ~standard (SDK v2) without mutating the original', () => {
    const lean = toLeanZod(inviteUser);

    expect(lean instanceof z.ZodObject).toBe(true);
    expect(lean).not.toBe(inviteUser);

    // Original schema is untouched and still emits Zod's built-in email regex
    const rawJson = z.toJSONSchema(inviteUser, { io: 'input', unrepresentable: 'any' }) as {
      properties: Record<string, Record<string, unknown>>;
    };
    expect(typeof rawJson.properties.email?.pattern).toBe('string');

    // z.toJSONSchema & z4mini.toJSONSchema (SDK v1 path) emit lean schema
    const viaClassic = z.toJSONSchema(lean, { io: 'input', unrepresentable: 'any' }) as {
      properties: Record<string, Record<string, unknown>>;
    };
    const viaMini = z4mini.toJSONSchema(lean, { target: 'draft-7', io: 'input' }) as {
      properties: Record<string, Record<string, unknown>>;
    };
    expect(viaClassic.properties.email?.pattern).toBeUndefined();
    expect(viaClassic.properties.email?.description).toBe('Invitee address (fmt:email)');
    expect(viaMini.properties.email?.pattern).toBeUndefined();
    expect(viaMini.properties.teamId?.pattern).toBeUndefined();
    expect(utf8Bytes(viaMini)).toBeLessThan(
      utf8Bytes(z4mini.toJSONSchema(inviteUser, { target: 'draft-7', io: 'input' })),
    );

    // Standard JSON Schema v1 (SDK v2 path) emits lean schema without $schema
    const viaStandard = lean['~standard'].jsonSchema.input({ target: 'draft-2020-12' });
    expect(viaStandard.$schema).toBeUndefined();
    expect(viaStandard).toEqual(toLeanSchema(inviteUser).json);
  });

  it('preserves full Zod runtime validation: formats, bounds, defaults, transforms and refinements', async () => {
    const schema = z
      .object({
        email: z.email().transform((s) => s.toLowerCase()),
        teamId: z.uuid(),
        role: z.enum(['admin', 'member']).default('member'),
        expiresInDays: z.int().min(1).max(30).optional(),
      })
      .refine((v) => !v.email.endsWith('@blocked.test'), {
        message: 'Domain is blocked',
        path: ['email'],
      });
    const lean = toLeanZod(schema);

    const ok = await z4mini.safeParseAsync(lean, {
      email: 'DANA@EXAMPLE.COM',
      teamId: '550e8400-e29b-41d4-a716-446655440000',
    });
    expect(ok.success).toBe(true);
    if (ok.success) {
      expect(ok.data).toEqual({
        email: 'dana@example.com',
        teamId: '550e8400-e29b-41d4-a716-446655440000',
        role: 'member',
      });
    }

    const badFormat = lean.safeParse({
      email: 'not-an-email',
      teamId: 'bad-uuid',
      expiresInDays: 99,
    });
    expect(badFormat.success).toBe(false);
    if (!badFormat.success) {
      expect(badFormat.error.issues.map((i) => i.path.join('.'))).toEqual([
        'email',
        'teamId',
        'expiresInDays',
      ]);
    }

    const badRefine = lean.safeParse({
      email: 'dana@blocked.test',
      teamId: '550e8400-e29b-41d4-a716-446655440000',
    });
    expect(badRefine.success).toBe(false);
    if (!badRefine.success) {
      expect(badRefine.error.issues[0]?.code).toBe('custom');
      expect(badRefine.error.issues[0]?.path).toEqual(['email']);
    }
  });

  it('supports output io, nested composition, idempotent re-wrapping and rejects non-Zod-4 input', () => {
    const transformed = z.object({
      id: z.uuid(),
      count: z.string().transform((s) => Number(s)),
    });
    const lean = toLeanZod(transformed);

    const inputJson = lean['~standard'].jsonSchema.input({ target: 'draft-2020-12' }) as {
      properties: Record<string, Record<string, unknown>>;
    };
    const outputJson = lean['~standard'].jsonSchema.output({ target: 'draft-2020-12' }) as {
      properties: Record<string, Record<string, unknown>>;
    };
    expect(inputJson.properties.count?.type).toBe('string');
    expect(outputJson.properties.count?.type).toBeUndefined(); // transform output is unrepresentable -> any
    expect(outputJson.properties.id?.pattern).toBeUndefined();

    // Nested inside another z.object
    const outer = z.object({ inner: lean });
    const outerJson = z.toJSONSchema(outer, { io: 'input', unrepresentable: 'any' }) as unknown as {
      properties: { inner: { properties: Record<string, Record<string, unknown>> } };
    };
    expect(outerJson.properties.inner.properties.id?.pattern).toBeUndefined();

    // Idempotency: re-wrapping or passing to toLeanSchema unwraps to original first
    const doubleWrapped = toLeanZod(lean);
    expect(toLeanSchema(doubleWrapped).stats.rawBytes).toBe(
      toLeanSchema(transformed).stats.rawBytes,
    );

    expect(() => toLeanZod({ _def: { typeName: 'ZodObject' } } as unknown as z.ZodType)).toThrow(
      TypeError,
    );
  });
});

describe('withLeanProtocols (real MCP Server + Client integration)', () => {
  it('automatically injects lean inputSchema and outputSchema on registerTool while enforcing original Zod validation', async () => {
    const rawServer = new McpServer({ name: 'raw', version: '1.0.0' });
    const leanServer = withLeanProtocols(new McpServer({ name: 'lean', version: '1.0.0' }));

    const outputSchema = z.object({
      invitedEmail: z.email(),
      teamId: z.uuid(),
      role: z.enum(['admin', 'member']),
    });

    rawServer.registerTool(
      'invite_user',
      { description: 'Invite user', inputSchema: inviteUser, outputSchema },
      async (args) => ({
        content: [{ type: 'text', text: JSON.stringify(args) }],
        structuredContent: { invitedEmail: args.email, teamId: args.teamId, role: args.role },
      }),
    );

    leanServer.registerTool(
      'invite_user',
      { description: 'Invite user', inputSchema: inviteUser, outputSchema },
      async (args) => ({
        content: [{ type: 'text', text: JSON.stringify(args) }],
        structuredContent: { invitedEmail: args.email, teamId: args.teamId, role: args.role },
      }),
    );

    // Also register a tool using a raw Zod 4 shape `{ field: z.email() }`
    leanServer.registerTool(
      'ping_email',
      { description: 'Ping', inputSchema: { email: z.email(), count: z.int().min(1).max(5) } },
      async (args) => ({ content: [{ type: 'text', text: `${args.email}:${args.count}` }] }),
    );

    const rawConn = await connectPair(rawServer);
    const leanConn = await connectPair(leanServer);
    try {
      const rawTool = (await rawConn.client.listTools()).tools[0]!;
      const leanTools = (await leanConn.client.listTools()).tools;
      const leanTool = leanTools.find((t) => t.name === 'invite_user')!;
      const pingTool = leanTools.find((t) => t.name === 'ping_email')!;

      expect(utf8Bytes(leanTool.inputSchema)).toBeLessThan(utf8Bytes(rawTool.inputSchema));
      expect(utf8Bytes(leanTool.outputSchema)).toBeLessThan(utf8Bytes(rawTool.outputSchema));
      expect((pingTool.inputSchema.properties as Record<string, Record<string, unknown>>).email?.pattern).toBeUndefined();

      // Valid call injects default `role: 'member'`
      const ok = await leanConn.client.callTool({
        name: 'invite_user',
        arguments: {
          email: 'dana@example.com',
          teamId: '550e8400-e29b-41d4-a716-446655440000',
        },
      });
      expect(ok.isError).not.toBe(true);
      expect(ok.structuredContent).toEqual({
        invitedEmail: 'dana@example.com',
        teamId: '550e8400-e29b-41d4-a716-446655440000',
        role: 'member',
      });

      // Invalid format / bounds still rejected by Zod
      const bad = await leanConn.client.callTool({
        name: 'invite_user',
        arguments: { email: 'not-email', teamId: 'bad', expiresInDays: 99 },
      });
      expect(bad.isError).toBe(true);

      // Refinement still enforced
      const blocked = await leanConn.client.callTool({
        name: 'invite_user',
        arguments: {
          email: 'dana@blocked.test',
          teamId: '550e8400-e29b-41d4-a716-446655440000',
        },
      });
      expect(blocked.isError).toBe(true);
    } finally {
      await Promise.all([rawConn.close(), leanConn.close()]);
    }
  });

  it('retroactively upgrades tools registered before withLeanProtocols() and handles handle.update()', async () => {
    const server = new McpServer({ name: 'retro', version: '1.0.0' });
    server.registerTool(
      'pre_registered',
      { description: 'Pre', inputSchema: inviteUser },
      async () => ({ content: [] }),
    );

    // Apply plugin AFTER tool registration (and twice to verify idempotency)
    const same = withLeanProtocols(withLeanProtocols(server));
    expect(same).toBe(server);

    const handle = server.registerTool(
      'updatable',
      { description: 'Updatable', inputSchema: z.object({ a: z.string() }) },
      async () => ({ content: [] }),
    );
    handle.update({ paramsSchema: z.object({ email: z.email() }) });

    const conn = await connectPair(server);
    try {
      const tools = (await conn.client.listTools()).tools;
      const pre = tools.find((t) => t.name === 'pre_registered')!;
      const upd = tools.find((t) => t.name === 'updatable')!;

      expect((pre.inputSchema.properties as Record<string, Record<string, unknown>>).email?.pattern).toBeUndefined();
      expect((upd.inputSchema.properties as Record<string, Record<string, unknown>>).email?.pattern).toBeUndefined();
    } finally {
      await conn.close();
    }
  });

  it('shrinks every production octocode-core tool over real MCP tools/list', async () => {
    const rawServer = new McpServer({ name: 'octo-raw', version: '1.0.0' });
    const leanServer = withLeanProtocols(new McpServer({ name: 'octo-lean', version: '1.0.0' }), {
      shortenDefNames: true,
    });

    for (const [name, tool] of Object.entries(TOOL_DEFINITIONS)) {
      rawServer.registerTool(name, { description: tool.description, inputSchema: tool.schema }, async () => ({
        content: [],
      }));
      leanServer.registerTool(name, { description: tool.description, inputSchema: tool.schema }, async () => ({
        content: [],
      }));
    }

    const rawConn = await connectPair(rawServer);
    const leanConn = await connectPair(leanServer);
    try {
      const rawTools = (await rawConn.client.listTools()).tools;
      const leanTools = (await leanConn.client.listTools()).tools;
      expect(rawTools.length).toBe(Object.keys(TOOL_DEFINITIONS).length);
      expect(leanTools.length).toBe(rawTools.length);
      expect(utf8Bytes(leanTools.map((t) => t.inputSchema))).toBeLessThan(
        utf8Bytes(rawTools.map((t) => t.inputSchema)),
      );
    } finally {
      await Promise.all([rawConn.close(), leanConn.close()]);
    }
  });

  it('hooks legacy SDK v1 server.tool() and rejects invalid server arguments', () => {
    const toolsKey = '_registeredTools';
    // Minimal SDK v1 shape: `tool()` converts raw shape -> ZodObject in `_registeredTools[name]`
    const fakeV1Server = {
      [toolsKey]: {} as Record<string, { inputSchema?: z.ZodType }>,
      registerTool(name: string, config: { inputSchema?: z.ZodType }) {
        this[toolsKey][name] = { inputSchema: config.inputSchema };
        return { update() {} };
      },
      tool(name: string, _desc: string, shape: Record<string, z.ZodType>) {
        this[toolsKey][name] = { inputSchema: z.object(shape) };
        return { update() {} };
      },
    };

    withLeanProtocols(fakeV1Server);
    fakeV1Server.tool('v1_invite', 'Invite', { email: z.email(), teamId: z.uuid() });

    const listed = z4mini.toJSONSchema(fakeV1Server[toolsKey].v1_invite!.inputSchema!, {
      target: 'draft-7',
      io: 'input',
    }) as { properties: Record<string, Record<string, unknown>> };
    expect(listed.properties.email?.pattern).toBeUndefined();
    expect(listed.properties.teamId?.pattern).toBeUndefined();

    expect(() => withLeanProtocols(null as unknown as McpServer)).toThrow(TypeError);

    // Also test class mixin on a v1-style class with prototype `tool()` and handle `update({ inputSchema, outputSchema })`
    class FakeV1Class {
      [toolsKey]: Record<string, { inputSchema?: unknown; outputSchema?: unknown }> = {};
      registerTool(name: string, config: { inputSchema?: unknown; outputSchema?: unknown }) {
        this[toolsKey][name] = { ...config };
        return {
          update: (u: { inputSchema?: unknown; outputSchema?: unknown }) => {
            Object.assign(this[toolsKey][name]!, u);
          },
        };
      }
      tool(name: string, shape: Record<string, z.ZodType>) {
        this[toolsKey][name] = { inputSchema: z.object(shape) };
        return { update() {} };
      }
    }

    const MixedV1 = withLeanProtocols(FakeV1Class);
    const v1Inst = new MixedV1();
    v1Inst.tool('legacy_ping', { email: z.email() });
    const h = v1Inst.registerTool('modern_ping', {
      inputSchema: z.object({ a: z.string() }),
      outputSchema: z.object({ outEmail: z.email() }),
    });
    h.update({
      inputSchema: z.object({ updatedEmail: z.email() }),
      outputSchema: z.object({ updatedId: z.uuid() }),
    });

    const updatedIn = z4mini.toJSONSchema(v1Inst[toolsKey].modern_ping!.inputSchema as z.ZodType, {
      target: 'draft-7',
      io: 'input',
    }) as { properties: Record<string, Record<string, unknown>> };
    expect(updatedIn.properties.updatedEmail?.pattern).toBeUndefined();
  });

  it('supports drop-in LeanMcpServer subclass (/mcp) and class mixin withLeanProtocols(McpServer)', async () => {
    // 1. Subpath drop-in: `import { McpServer } from '@octocodeai/octocode-lean-protocols/mcp'`
    const dropIn = new LeanMcpServer(
      { name: 'greeting-server', version: '1.0.0' },
      { lean: { shortenDefNames: true } },
    );
    expect(dropIn instanceof McpServer).toBe(true);
    dropIn.registerTool(
      'invite',
      { description: 'Invite', inputSchema: inviteUser },
      async ({ email, role }) => ({ content: [{ type: 'text', text: `${email}:${role}` }] }),
    );

    // 2. Class mixin: `const CustomMcpServer = withLeanProtocols(McpServer)` (zero global mutation)
    const MixedServer = withLeanProtocols(McpServer);
    const mixed = new MixedServer({ name: 'mixed-server', version: '1.0.0' });
    expect(mixed instanceof McpServer).toBe(true);
    mixed.registerTool(
      'invite',
      { description: 'Invite', inputSchema: inviteUser },
      async ({ email, role }) => ({ content: [{ type: 'text', text: `${email}:${role}` }] }),
    );

    // Unwrapped base McpServer is completely unaffected
    const untouched = new McpServer({ name: 'base-server', version: '1.0.0' });
    untouched.registerTool(
      'invite',
      { description: 'Invite', inputSchema: inviteUser },
      async () => ({ content: [] }),
    );

    const dropInConn = await connectPair(dropIn);
    const mixedConn = await connectPair(mixed);
    const baseConn = await connectPair(untouched);
    try {
      const dropInTool = (await dropInConn.client.listTools()).tools[0]!;
      const mixedTool = (await mixedConn.client.listTools()).tools[0]!;
      const baseTool = (await baseConn.client.listTools()).tools[0]!;

      expect(utf8Bytes(dropInTool.inputSchema)).toBeLessThan(utf8Bytes(baseTool.inputSchema));
      expect(utf8Bytes(mixedTool.inputSchema)).toBeLessThan(utf8Bytes(baseTool.inputSchema));
      expect((dropInTool.inputSchema.properties as Record<string, Record<string, unknown>>).email?.pattern).toBeUndefined();
      expect((mixedTool.inputSchema.properties as Record<string, Record<string, unknown>>).email?.pattern).toBeUndefined();
      expect(typeof (baseTool.inputSchema.properties as Record<string, Record<string, unknown>>).email?.pattern).toBe('string');

      const res = await dropInConn.client.callTool({
        name: 'invite',
        arguments: {
          email: 'dana@example.com',
          teamId: '550e8400-e29b-41d4-a716-446655440000',
        },
      });
      expect(res.content).toEqual([{ type: 'text', text: 'dana@example.com:member' }]);
      expect(Object.hasOwn(dropIn, 'registerTool')).toBe(false);
    } finally {
      await Promise.all([dropInConn.close(), mixedConn.close(), baseConn.close()]);
    }
  });

  it('honors Standard JSON Schema target, guards nested $defs, strips bare propertyNames, and wraps pre-registered handles', async () => {
    // 1. Bare z.record(z.string(), ...) strips redundant propertyNames; constrained keys keep it
    const bareRec = toLeanSchema(z.record(z.string(), z.unknown())).json;
    const constrainedRec = toLeanSchema(z.record(z.email(), z.number())).json;
    expect(bareRec.propertyNames).toBeUndefined();
    expect(constrainedRec.propertyNames).toBeDefined();

    // 2. Standard JSON Schema `target: 'draft-07'` emits `definitions` instead of `$defs`
    const point = z.object({ x: z.number(), y: z.number() }).meta({ id: 'Point' });
    const segment = z.object({ start: point, end: point });
    const leanSegment = toLeanZod(segment);
    const as2020 = leanSegment['~standard'].jsonSchema.input({ target: 'draft-2020-12' });
    const asDraft7 = leanSegment['~standard'].jsonSchema.input({ target: 'draft-07' });
    expect(as2020.$defs).toBeDefined();
    expect(asDraft7.definitions).toBeDefined();

    // 3. Nested schema with $defs does not orphan `#/$defs/...` inside child property
    const outer = z.object({ seg: leanSegment });
    const outerJson = z.toJSONSchema(outer, { io: 'input', unrepresentable: 'any' }) as unknown as {
      $defs?: Record<string, unknown>;
      properties: { seg: Record<string, unknown> };
    };
    expect(outerJson.properties.seg.$defs).toBeUndefined();
    expect(outerJson.$defs?.Point).toBeDefined();

    // 4. Retroactive withLeanProtocols() also wraps previously returned handle.update()
    const server = new McpServer({ name: 'retro-handle', version: '1.0.0' });
    const preHandle = server.registerTool(
      'dynamic',
      { description: 'Dynamic', inputSchema: z.object({ a: z.string() }) },
      async () => ({ content: [] }),
    );
    withLeanProtocols(server);
    preHandle.update({ paramsSchema: z.object({ email: z.email() }) });

    const conn = await connectPair(server);
    try {
      const tool = (await conn.client.listTools()).tools[0]!;
      expect(
        (tool.inputSchema.properties as Record<string, Record<string, unknown>>).email?.pattern,
      ).toBeUndefined();
    } finally {
      await conn.close();
    }
  });

  it('normalizes OpenAI mode: strict null values on optional/defaulted fields while preserving true nullable fields', async () => {
    const strictInviteSchema = z.object({
      email: z.email(),
      role: z.enum(['admin', 'member']).default('member'),
      expiresInDays: z.int().min(1).max(30).optional(),
      explicitNote: z.string().nullable(),
    });

    // OpenAI Structured Outputs sends `null` for every omitted optional/defaulted key
    const openAiPayload = {
      email: 'dana@example.com',
      role: null,
      expiresInDays: null,
      explicitNote: null,
    };

    // 1. validateProtocol with { mode: 'strict' } (including nested $ref + array items)
    const tagItem = z.object({ label: z.string(), weight: z.number().optional() }).meta({ id: 'TagItem' });
    const nestedStrictSchema = strictInviteSchema.extend({
      primaryTag: tagItem.optional(),
      tags: z.array(tagItem).optional(),
    });
    const nestedPayload = {
      ...openAiPayload,
      primaryTag: { label: 'vip', weight: null },
      tags: [{ label: 'eng', weight: null }],
    };
    const validated = validateProtocol(nestedStrictSchema, nestedPayload, { mode: 'strict' });
    expect(validated.ok).toBe(true);
    if (validated.ok) {
      expect(validated.data).toEqual({
        email: 'dana@example.com',
        role: 'member',
        explicitNote: null,
        primaryTag: { label: 'vip' },
        tags: [{ label: 'eng' }],
      });
    }

    // Direct safeParse on strict toLeanZod (exercises _zod.run normalization)
    const strictZod = toLeanZod(nestedStrictSchema, { mode: 'strict' });
    const directParsed = strictZod.safeParse(nestedPayload);
    expect(directParsed.success).toBe(true);

    // 2. createLeanTool with options.json.mode = 'strict'
    const tool = createLeanTool({
      name: 'invite_strict',
      description: 'Strict invite',
      schema: strictInviteSchema,
      options: { json: { mode: 'strict' } },
      handler: (args) => args,
    });
    const toolRes = await tool.call(openAiPayload);
    expect(toolRes.isError).toBe(false);
    if (!toolRes.isError) {
      expect(toolRes.content).toEqual({
        email: 'dana@example.com',
        role: 'member',
        explicitNote: null,
      });
    }

    // 3. LeanMcpServer with { lean: { mode: 'strict' } } over real MCP tools/call
    const opts: LeanMcpServerOptions = { lean: { mode: 'strict' } };
    const strictServer = new LeanMcpServer({ name: 'strict-mcp', version: '1.0.0' }, opts);
    strictServer.registerTool(
      'invite_strict',
      { description: 'Strict invite', inputSchema: strictInviteSchema },
      async (args) => ({ content: [{ type: 'text', text: JSON.stringify(args) }] }),
    );
    const conn = await connectPair(strictServer);
    try {
      const res = await conn.client.callTool({ name: 'invite_strict', arguments: openAiPayload });
      expect(res.isError).not.toBe(true);
      expect(res.content).toEqual([
        {
          type: 'text',
          text: '{"email":"dana@example.com","role":"member","explicitNote":null}',
        },
      ]);
    } finally {
      await conn.close();
    }

    expect(SIGNATURE_LEGEND).toContain('@rule');
  });
});
