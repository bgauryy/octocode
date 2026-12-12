import { describe, expect, it } from 'vitest';
import { z } from 'zod';
import { createLeanTool, toLeanSchema, validateProtocol } from '../src/index.js';

const deploySchema = z.object({
  service: z.string().regex(/^[a-z0-9-]+$/).describe('Microservice slug'),
  env: z.enum(['staging', 'canary', 'prod']),
  replicas: z.int().min(1).max(50).default(3).describe('Target pod count'),
  rollout: z.discriminatedUnion('strategy', [
    z.object({ strategy: z.literal('immediate'), force: z.boolean().default(false) }),
    z.object({
      strategy: z.literal('canary'),
      weightPct: z.int().min(5).max(95),
      bakeMinutes: z.int().min(1).max(120),
    }),
  ]),
  notifyEmails: z.array(z.email()).min(1).max(5).optional(),
  scope: z.enum(['local', 'repo']).nullable().default('local'),
});

describe('toLeanSchema reduction & runtime bridge', () => {
  it('measures real byte reductions on deploySchema and format-heavy schemas', () => {
    const deployRes = toLeanSchema(deploySchema);
    expect(deployRes.stats.rawBytes).toBeGreaterThan(deployRes.stats.jsonBytes);
    expect(deployRes.stats.jsonReductionPct).toBeGreaterThan(10);
    expect(deployRes.stats.signatureReductionPct).toBeGreaterThan(60);

    const formatHeavy = z.object({
      id: z.uuid(),
      email: z.email(),
      createdAt: z.iso.datetime(),
      updatedAt: z.iso.datetime(),
      count: z.int(),
      retries: z.int(),
    });
    const formatRes = toLeanSchema(formatHeavy);
    expect(formatRes.stats.jsonReductionPct).toBeGreaterThan(65);
    expect(formatRes.stats.signatureReductionPct).toBeGreaterThan(85);
  });

  it('validateProtocol returns transformed Zod output on valid input', () => {
    const schema = z.object({
      at: z.string().transform((s) => new Date(s)),
      count: z.int().min(1).default(2),
    });

    const res = validateProtocol(schema, { at: '2026-12-11T00:00:00Z' });
    expect(res.ok).toBe(true);
    if (res.ok) {
      expect(res.data.at).toBeInstanceOf(Date);
      expect(res.data.count).toBe(2);
    }
  });

  it('validateProtocol returns 1-line-per-issue repair feedback without leaking raw secret values', () => {
    const secret = 'SUPER_SECRET_INVALID_TOKEN_VALUE';
    const res = validateProtocol(deploySchema, {
      service: secret,
      env: 'prod',
      rollout: { strategy: 'canary', weightPct: 150, bakeMinutes: 10 },
    });

    expect(res.ok).toBe(false);
    if (!res.ok) {
      expect(res.issues.length).toBeGreaterThanOrEqual(2);
      expect(res.issues.some((i) => i.path === 'service' && i.code === 'invalid_format')).toBe(true);
      expect(res.issues.some((i) => i.path === 'rollout.weightPct' && i.code === 'too_big')).toBe(
        true,
      );
      expect(res.feedback).toContain('- service:');
      expect(res.feedback).toContain('- rollout.weightPct:');
      expect(res.feedback).not.toContain(secret);
    }
  });

  it('createLeanTool exposes inputSchema, promptSignature, and validated call()', async () => {
    const tool = createLeanTool({
      name: 'schedule_deployment',
      description: 'Schedule a service rollout',
      schema: deploySchema,
      handler: async (args) => ({
        scheduled: args.service,
        replicas: args.replicas,
      }),
    });

    expect(tool.name).toBe('schedule_deployment');
    expect(tool.inputSchema.type).toBe('object');
    expect(tool.promptSignature.startsWith('schedule_deployment({')).toBe(true);
    expect(tool.promptSignature.endsWith('// Schedule a service rollout')).toBe(true);

    const okRes = await tool.call({
      service: 'auth-api',
      env: 'canary',
      rollout: { strategy: 'immediate' },
    });
    expect(okRes).toEqual({
      isError: false,
      content: { scheduled: 'auth-api', replicas: 3 },
    });

    const errRes = await tool.call({
      service: 'BAD SERVICE',
      env: 'prod',
      rollout: { strategy: 'canary', weightPct: 200, bakeMinutes: 0 },
    });
    expect(errRes.isError).toBe(true);
    if (errRes.isError) {
      expect(errRes.issues.length).toBeGreaterThanOrEqual(3);
      expect(errRes.content).toContain('Protocol validation failed.');
    }

    const rootFail = validateProtocol(z.string().min(3), 'a');
    expect(rootFail.ok).toBe(false);
    if (!rootFail.ok) {
      expect(rootFail.issues[0]?.path).toBe('<root>');
    }

    const noDescTool = createLeanTool({
      name: 'ping',
      description: '',
      schema: z.object({ ok: z.boolean() }),
      handler: (args) => args.ok,
    });
    expect(noDescTool.promptSignature).toBe('ping({ ok: bool })');
  });

  it('createLeanTool puts shared type declarations above the call line', () => {
    const LineRange = z
      .object({ start: z.int().min(1), end: z.int().min(1) })
      .meta({ id: 'LineRange' });
    const tool = createLeanTool({
      name: 'read_lines',
      description: 'Read line ranges',
      schema: z.object({ a: z.array(LineRange), b: z.array(LineRange), c: z.array(LineRange) }),
      handler: () => 'ok',
    });
    expect(tool.promptSignature.split('\n')).toEqual([
      'type LineRange = { start: int≥1, end: int≥1 }',
      'read_lines({ a: LineRange[], b: LineRange[], c: LineRange[] }) // Read line ranges',
    ]);
  });

  it('reports byte stats as UTF-8 bytes', () => {
    const res = toLeanSchema(z.object({ note: z.string().describe('naïve café 🚀') }));
    const utf8 = (text: string): number => new TextEncoder().encode(text).length;
    expect(res.stats.signatureBytes).toBe(utf8(res.signature));
    expect(res.stats.jsonBytes).toBe(utf8(JSON.stringify(res.json)));
  });
});
