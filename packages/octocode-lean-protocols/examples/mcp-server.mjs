#!/usr/bin/env node
import { McpServer as RawMcpServer, InMemoryTransport } from '@modelcontextprotocol/server';
import { StdioServerTransport } from '@modelcontextprotocol/server/stdio';
import { Client } from '@modelcontextprotocol/client';
import { z } from 'zod';
import { McpServer as LeanMcpServer } from '../dist/mcp-server.js';

const TimeWindow = z
  .object({
    startIso: z.iso.datetime().describe('Window start (ISO-8601 UTC)'),
    endIso: z.iso.datetime().describe('Window end (ISO-8601 UTC)'),
  })
  .meta({ id: 'TimeWindow' });

export function registerExampleTools(server) {
  server.registerTool(
    'invite_user',
    {
      description: 'Invite a teammate to a workspace with role and expiry (blocks @blocked.invalid).',
      inputSchema: z
        .object({
          email: z.email().describe('Invitee email address'),
          workspaceId: z.uuid().describe('Target workspace UUID'),
          role: z.enum(['admin', 'editor', 'viewer']).default('viewer').describe('Assigned role'),
          expiresInDays: z.int().min(1).max(30).default(7).describe('Invite TTL in days'),
          notify: z.boolean().default(true),
        })
        .refine((v) => !v.email.endsWith('@blocked.invalid'), {
          message: 'Email domain @blocked.invalid is not allowed',
          path: ['email'],
        }),
      outputSchema: z.object({
        inviteId: z.uuid(),
        email: z.email(),
        role: z.enum(['admin', 'editor', 'viewer']),
        expiresInDays: z.int().min(1).max(30),
      }),
    },
    async (args) => ({
      content: [{ type: 'text', text: JSON.stringify({ status: 'invited', ...args }) }],
      structuredContent: {
        inviteId: '550e8400-e29b-41d4-a716-446655440001',
        email: args.email,
        role: args.role,
        expiresInDays: args.expiresInDays,
      },
    }),
  );

  server.registerTool(
    'create_webhook',
    {
      description: 'Register an HTTPS webhook endpoint for workspace events.',
      inputSchema: z.object({
        workspaceId: z.uuid(),
        targetUrl: z.url().describe('HTTPS endpoint receiving JSON event POSTs'),
        events: z
          .array(z.enum(['user.invited', 'deploy.succeeded', 'deploy.failed', 'billing.updated']))
          .min(1)
          .max(4)
          .describe('Subscribed event types'),
        secret: z.string().min(16).max(128).optional().describe('Optional HMAC signing secret'),
        retries: z.int().min(0).max(5).default(3),
      }),
    },
    async (args) => ({
      content: [
        {
          type: 'text',
          text: JSON.stringify({ status: 'registered', targetUrl: args.targetUrl, events: args.events, retries: args.retries }),
        },
      ],
    }),
  );

  server.registerTool(
    'query_audit_log',
    {
      description: 'Search workspace audit events within an ISO-8601 UTC window.',
      inputSchema: z.object({
        workspaceId: z.uuid(),
        actorEmail: z.email().optional().describe('Filter by actor email'),
        actorIp: z.ipv4().optional().describe('Filter by IPv4 address'),
        since: z.iso.datetime().describe('Window start (ISO-8601 UTC, e.g. 2026-04-01T00:00:00Z)'),
        until: z.iso.datetime().optional().describe('Window end (ISO-8601 UTC)'),
        limit: z.int().min(1).max(200).default(50),
      }),
    },
    async (args) => ({
      content: [
        {
          type: 'text',
          text: JSON.stringify({ status: 'ok', matched: 2, since: args.since, limit: args.limit }),
        },
      ],
    }),
  );

  server.registerTool(
    'deploy_release',
    {
      description: 'Trigger a release deployment for a 40-char lowercase hex git commit SHA.',
      inputSchema: z.object({
        projectId: z.uuid(),
        environment: z.enum(['staging', 'canary', 'production']),
        commitSha: z
          .string()
          .regex(/^[0-9a-f]{40}$/)
          .describe('Full 40-char lowercase hex git SHA'),
        canaryWeight: z
          .number()
          .gt(0)
          .lt(1)
          .optional()
          .describe('Exclusive traffic fraction between 0 and 1 when environment is canary'),
        rolloutPercent: z.int().min(1).max(100).default(100),
        dryRun: z.boolean().default(false),
      }),
    },
    async (args) => ({
      content: [
        {
          type: 'text',
          text: JSON.stringify({
            status: args.dryRun ? 'dry_run' : 'deployed',
            environment: args.environment,
            shortSha: args.commitSha.slice(0, 7),
            canaryWeight: args.canaryWeight ?? null,
            rolloutPercent: args.rolloutPercent,
          }),
        },
      ],
    }),
  );

  server.registerTool(
    'send_notification',
    {
      description: 'Send an alert notification over email, webhook, or SMS.',
      inputSchema: z.discriminatedUnion('channel', [
        z.object({
          channel: z.literal('email'),
          to: z.email(),
          subject: z.string().min(1).max(140),
          body: z.string().min(1).max(4000),
        }),
        z.object({
          channel: z.literal('webhook'),
          endpoint: z.url(),
          payload: z.record(z.string(), z.unknown()).describe('Arbitrary JSON event payload'),
        }),
        z.object({
          channel: z.literal('sms'),
          phone: z.e164().describe('Recipient phone in E.164 format (e.g. +14155550199)'),
          text: z.string().min(1).max(160),
        }),
      ]),
    },
    async (args) => ({
      content: [{ type: 'text', text: JSON.stringify({ status: 'sent', channel: args.channel }) }],
    }),
  );

  server.registerTool(
    'set_quota_overrides',
    {
      description: 'Set per-user API quota overrides keyed by user email for a time window.',
      inputSchema: z.object({
        workspaceId: z.uuid(),
        quotasByEmail: z
          .record(z.email(), z.int().min(0).max(10000))
          .describe('Map of user email address to quota limit'),
        window: TimeWindow,
        fallbackWindow: TimeWindow.optional(),
      }),
    },
    async (args) => ({
      content: [
        {
          type: 'text',
          text: JSON.stringify({
            status: 'updated',
            usersUpdated: Object.keys(args.quotasByEmail).length,
          }),
        },
      ],
    }),
  );
}

export function createExampleServer(useRaw = false) {
  const info = { name: useRaw ? 'workspace-ops-raw' : 'workspace-ops-lean', version: '1.0.0' };
  const server = useRaw
    ? new RawMcpServer(info)
    : new LeanMcpServer(info, { lean: { shortenDefNames: true } });
  registerExampleTools(server);
  return server;
}

async function runSingleCall(useRaw, toolName, rawJson) {
  let parsedArgs;
  try {
    parsedArgs = JSON.parse(rawJson);
  } catch (err) {
    process.stdout.write(`errorCode: invalidInput\nInvalid JSON: ${err.message}\n`);
    process.exit(1);
  }

  const server = createExampleServer(useRaw);
  const [clientTransport, serverTransport] = InMemoryTransport.createLinkedPair();
  const client = new Client({ name: 'example-cli-runner', version: '1.0.0' });
  await Promise.all([server.connect(serverTransport), client.connect(clientTransport)]);
  try {
    const res = await client.callTool({ name: toolName, arguments: parsedArgs });
    const text = res.content?.[0]?.text ?? JSON.stringify(res);
    if (res.isError) {
      process.stdout.write(`errorCode: invalidInput\n${text}\n`);
      process.exit(1);
    }
    process.stdout.write(`${text}\n`);
  } finally {
    await Promise.all([client.close(), server.close()]);
  }
}

const argv = process.argv.slice(2);
const useRaw = argv.includes('--raw');
const callIdx = argv.indexOf('--call');

if (callIdx !== -1) {
  const toolName = argv[callIdx + 1];
  const rawJson = argv[callIdx + 2] ?? '{}';
  if (!toolName) {
    process.stderr.write('Usage: node examples/mcp-server.mjs [--raw] --call <tool> <json>\n');
    process.exit(2);
  }
  await runSingleCall(useRaw, toolName, rawJson);
} else if (import.meta.url === `file://${process.argv[1]}`) {
  const server = createExampleServer(useRaw);
  await server.connect(new StdioServerTransport());
}
