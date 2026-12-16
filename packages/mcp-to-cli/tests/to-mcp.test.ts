import { describe, expect, it } from 'vitest';
import { Client } from '@modelcontextprotocol/client';
import { InMemoryTransport, McpServer } from '@modelcontextprotocol/server';
import { z } from 'zod';
import { cliView } from '../src/run.js';
import {
  commandJsonSchema,
  defineCli,
  defineCommand,
  type CliCommand,
} from '../src/spec.js';
import {
  jsonSchemaStandard,
  mcpServerOptions,
  registerOn,
  type ToolRegistrar,
} from '../src/to-mcp.js';

const schema = z.object({ query: z.string().describe('Search text') });
const inputSchema = {
  type: 'object',
  properties: { note: { type: 'string', description: 'A note' } },
  required: ['note'],
};

const spec = defineCli({
  name: 'issues',
  instructions: 'Read the index.',
  commands: [
    defineCommand({
      name: 'search',
      description: 'Search issues',
      schema,
      run: input => `found ${String(input.query)}`,
    }),
    defineCommand({
      name: 'note',
      title: 'Add note',
      description: 'Add a note',
      inputSchema,
      outputSchema: {
        type: 'object',
        properties: { note: { type: 'string' } },
        required: ['note'],
      },
      annotations: { readOnlyHint: false },
      mcpName: 'notes.add',
      run: input => ({ note: input.note }),
    }),
    defineCommand({
      name: 'quiet',
      description: 'Quiet',
      schema: z.object({}),
      run: () => undefined,
    }),
  ],
});

describe('commandJsonSchema', () => {
  it('gives the Zod input JSON Schema and the original imported schema', () => {
    const zodCommand = spec.commands[0] as CliCommand;
    const mcpCommand = spec.commands[1] as CliCommand;
    expect(commandJsonSchema(zodCommand)).toEqual(
      z.toJSONSchema(schema, { io: 'input' })
    );
    expect(commandJsonSchema(mcpCommand)).toBe(inputSchema);
    expect(() =>
      commandJsonSchema({ ...zodCommand, schema: undefined })
    ).toThrow(/schema/);
    expect(() =>
      commandJsonSchema({ ...mcpCommand, inputSchema: undefined })
    ).toThrow(/inputSchema/);
  });

  it('registers Zod schemas and a Standard Schema wrapper', async () => {
    const registered: Array<{
      name: string;
      config: {
        description?: string;
        title?: string;
        outputSchema?: unknown;
        annotations?: { readOnlyHint?: boolean };
        inputSchema?: {
          '~standard'?: {
            validate: (value: unknown) => {
              value?: unknown;
              issues?: unknown[];
            };
            jsonSchema: { input: () => unknown };
          };
        };
      };
      callback: (
        args: Record<string, unknown>
      ) => Promise<{ content: Array<{ type: 'text'; text: string }> }>;
    }> = [];
    const server: ToolRegistrar = {
      registerTool(name, config, callback) {
        registered.push({
          name,
          config: config as (typeof registered)[number]['config'],
          callback,
        });
      },
    };
    registerOn(server, spec);
    expect(registered.map(item => item.name)).toEqual([
      'search',
      'notes.add',
      'quiet',
    ]);
    expect(registered[1]?.config.description).toBe('Add a note');
    expect(registered[1]?.config.title).toBe('Add note');
    expect(registered[1]?.config.annotations).toEqual({ readOnlyHint: false });
    const standard = jsonSchemaStandard(inputSchema);
    expect(standard['~standard']).toBeDefined();
    const wrapped = registered[1]?.config.inputSchema?.['~standard'];
    expect(wrapped?.jsonSchema.input()).toBe(inputSchema);
    expect(wrapped?.validate({ note: 'a' })).toEqual({ value: { note: 'a' } });
    expect(wrapped?.validate({})).toMatchObject({ issues: expect.any(Array) });
    expect(wrapped?.validate({ note: 1 }).issues?.[0]).toMatchObject({
      path: ['note'],
    });
    await expect(registered[0]?.callback({ query: 'q' })).resolves.toEqual({
      content: [{ type: 'text', text: 'found q' }],
    });
    await expect(registered[1]?.callback({ note: 'a' })).resolves.toEqual({
      content: [{ type: 'text', text: JSON.stringify({ note: 'a' }) }],
      structuredContent: { note: 'a' },
    });
    await expect(registered[2]?.callback({})).resolves.toEqual({
      content: [{ type: 'text', text: '' }],
    });
    const viewed = defineCommand({
      name: 'view',
      description: 'View',
      inputSchema: { type: 'object', properties: {} },
      run: () =>
        cliView('{"ok":true}', {
          structuredContent: { ok: true },
          isError: false,
        }),
    });
    const exposed: Array<{
      callback: (
        args: Record<string, unknown>
      ) => Promise<{
        content: Array<{ type: 'text'; text: string }>;
        structuredContent?: Record<string, unknown>;
      }>;
    }> = [];
    registerOn(
      {
        registerTool(_name, _config, callback) {
          exposed.push({ callback });
        },
      },
      { ...spec, commands: [viewed] }
    );
    await expect(exposed[0]?.callback({})).resolves.toEqual({
      content: [{ type: 'text', text: '{"ok":true}' }],
      structuredContent: { ok: true },
    });
    const fallback: ToolRegistrar = {
      registerTool() {
        return undefined;
      },
    };
    const mcpCommand = spec.commands[1];
    if (!mcpCommand) throw new Error('missing command');
    registerOn(fallback, {
      ...spec,
      commands: [{ ...mcpCommand, inputSchema: undefined }],
    });
  });

  it('serves instructions and tools through an in-memory MCP server', async () => {
    const server = new McpServer(
      { name: 'issues', version: '1.0.0' },
      mcpServerOptions(spec)
    );
    registerOn(server as unknown as ToolRegistrar, spec);
    const client = new Client({ name: 'mcp-to-cli-test', version: '0.1.0' });
    const [serverTransport, clientTransport] =
      InMemoryTransport.createLinkedPair();
    await Promise.all([
      server.connect(serverTransport),
      client.connect(clientTransport),
    ]);
    try {
      expect(client.getInstructions()).toBe('Read the index.');
      const listed = await client.listTools();
      const search = listed.tools.find(tool => tool.name === 'search');
      const note = listed.tools.find(tool => tool.name === 'notes.add');
      expect(search?.description).toBe('Search issues');
      expect(search?.inputSchema).toMatchObject({
        type: 'object',
        properties: { query: { type: 'string', description: 'Search text' } },
      });
      expect(note?.description).toBe('Add a note');
      expect(note?.title).toBe('Add note');
      expect(note?.annotations).toMatchObject({ readOnlyHint: false });
      expect(note?.outputSchema).toMatchObject({
        type: 'object',
        properties: { note: { type: 'string' } },
      });
      expect(note?.inputSchema).toMatchObject({
        properties: { note: { description: 'A note' } },
      });
      const result = await client.callTool({
        name: 'search',
        arguments: { query: 'hi' },
      });
      expect(result.isError).not.toBe(true);
      const content = Array.isArray(result.content) ? result.content : [];
      const text = content.find(
        block => block.type === 'text' && 'text' in block
      );
      expect(text && 'text' in text ? text.text : '').toBe('found hi');
    } finally {
      await client.close();
      await server.close();
    }
  });
});

describe('request cancellation', () => {
  it('passes an MCP cancellation signal to the command without hiding its partial result', async () => {
    let received: AbortSignal | undefined;
    let started!: () => void;
    let cancelled!: () => void;
    const ready = new Promise<void>(resolve => {
      started = resolve;
    });
    const stopped = new Promise<void>(resolve => {
      cancelled = resolve;
    });
    const local = defineCli({
      name: 'cancel-test',
      instructions: '',
      commands: [
        defineCommand({
          name: 'wait',
          description: 'Wait',
          schema: z.object({}),
          run: async (_input, context) => {
            received = context?.signal;
            started();
            await new Promise<void>(resolve =>
              received?.addEventListener(
                'abort',
                () => {
                  cancelled();
                  resolve();
                },
                { once: true }
              )
            );
            return { ok: false, cancelled: true };
          },
        }),
      ],
    });
    const server = new McpServer(
      { name: 'cancel-test', version: '1.0.0' },
      mcpServerOptions(local)
    );
    registerOn(server as unknown as ToolRegistrar, local);
    const client = new Client({ name: 'cancel-client', version: '1.0.0' });
    const [a, b] = InMemoryTransport.createLinkedPair();
    await Promise.all([server.connect(a), client.connect(b)]);
    try {
      const controller = new AbortController();
      const request = client
        .callTool(
          { name: 'wait', arguments: {} },
          { signal: controller.signal }
        )
        .catch(error => error);
      await ready;
      expect(received).toBeDefined();
      controller.abort();
      await stopped;
      expect(received?.aborted).toBe(true);
      await request;
    } finally {
      await client.close();
      await server.close();
    }
  });

  it('preserves structuredContent and isError on structured tool failures', async () => {
    const local = defineCli({
      name: 'error-test',
      instructions: '',
      commands: [
        defineCommand({
          name: 'thrown',
          description: 'Throws structured failure',
          schema: z.object({}),
          run: () => {
            throw Object.assign(new Error('navigation blocked'), {
              structuredContent: { ok: false, errorCode: 'NAV_BLOCKED' },
            });
          },
        }),
        defineCommand({
          name: 'viewed_error',
          description: 'Returns cliView failure',
          schema: z.object({}),
          run: () =>
            cliView('{"ok":false,"errorCode":"BAD"}', {
              structuredContent: { ok: false, errorCode: 'BAD' },
              isError: true,
            }),
        }),
      ],
    });
    const server = new McpServer(
      { name: 'error-test', version: '1.0.0' },
      mcpServerOptions(local)
    );
    registerOn(server as unknown as ToolRegistrar, local);
    const client = new Client({ name: 'error-client', version: '1.0.0' });
    const [a, b] = InMemoryTransport.createLinkedPair();
    await Promise.all([server.connect(a), client.connect(b)]);
    try {
      const thrown = await client.callTool({ name: 'thrown', arguments: {} });
      expect(thrown.isError).toBe(true);
      expect(thrown.structuredContent).toEqual({
        ok: false,
        errorCode: 'NAV_BLOCKED',
      });

      const viewed = await client.callTool({
        name: 'viewed_error',
        arguments: {},
      });
      expect(viewed.isError).toBe(true);
      expect(viewed.structuredContent).toEqual({ ok: false, errorCode: 'BAD' });
    } finally {
      await client.close();
      await server.close();
    }

    const plainFail = defineCli({
      name: 'plain-fail',
      instructions: '',
      commands: [
        defineCommand({
          name: 'fail',
          description: 'Fail',
          schema: z.object({}),
          run: () => {
            throw new Error('plain');
          },
        }),
      ],
    });
    const plainServer = new McpServer(
      { name: 'plain-fail', version: '1.0.0' },
      mcpServerOptions(plainFail)
    );
    registerOn(plainServer as unknown as ToolRegistrar, plainFail);
    const plainClient = new Client({ name: 'plain-client', version: '1.0.0' });
    const [c, d] = InMemoryTransport.createLinkedPair();
    await Promise.all([plainServer.connect(c), plainClient.connect(d)]);
    try {
      const plainRes = await plainClient.callTool({
        name: 'fail',
        arguments: {},
      });
      expect(plainRes.isError).toBe(true);
      expect(plainRes.structuredContent).toBeUndefined();
    } finally {
      await plainClient.close();
      await plainServer.close();
    }
  });
});

describe('authored MCP input JSON Schema', () => {
  it('exports optional defaults and transformation inputs without altering imported schemas', () => {
    const command = defineCommand({
      name: 'defaults',
      description: 'Defaults',
      schema: z.object({
        query: z.string(),
        args: z.array(z.string()).default([]),
        length: z.string(),
      }),
      run: input => input,
    });
    const exported = commandJsonSchema(command);
    expect(exported.required).toEqual(['query', 'length']);
    expect(exported.properties).toMatchObject({
      args: { default: [] },
      length: { type: 'string' },
    });
    const transformed = defineCommand({
      name: 'transform',
      description: 'Transform',
      schema: z.object({ length: z.string().transform(value => value.length) }),
      run: input => input,
    });
    expect(commandJsonSchema(transformed).properties).toMatchObject({
      length: { type: 'string' },
    });
  });
});

it('serves a Zod result as its output JSON Schema and structured MCP content', async () => {
  const command = defineCommand({
    name: 'count', description: 'Count', schema: z.object({}),
    outputSchema: z.object({ count: z.int().default(0) }), run: () => ({}),
  });
  const server = new McpServer({ name: 'demo', version: '1.0.0' });
  registerOn(server as unknown as ToolRegistrar, defineCli({ name: 'demo', instructions: '', commands: [command] }));
  const client = new Client({ name: 'test', version: '1.0.0' });
  const [a, b] = InMemoryTransport.createLinkedPair();
  await Promise.all([server.connect(a), client.connect(b)]);
  try {
    expect((await client.listTools()).tools[0]?.outputSchema).toMatchObject({
      required: ['count'], properties: { count: { type: 'integer', default: 0 } },
    });
    const result = await client.callTool({ name: 'count', arguments: {} });
    expect(result.isError).not.toBe(true);
    expect(result.structuredContent).toEqual({ count: 0 });
  } finally {
    await client.close();
    await server.close();
  }
});
