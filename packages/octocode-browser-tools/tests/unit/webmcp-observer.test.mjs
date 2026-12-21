import test from 'node:test';
import assert from 'node:assert/strict';
import { execFile } from 'node:child_process';
import { existsSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { createServer } from 'node:http';
import { tmpdir } from 'node:os';
import { delimiter, join } from 'node:path';
import { promisify } from 'node:util';
import { connectStdio } from '../fixtures/mcp-client.mjs';
import {
  formatWebMcpLine,
  isConsequentialWebMcpTool,
  isDeclarativeManualSubmit,
  isReadOnlyWebMcpTool,
  summarizeWebMcpTool,
} from '../../dist/engine/cdp-checks/webmcp-observer.mjs';
import { validatePlan } from '../../dist/engine/cdp-checks/plan-validate.mjs';
import { freePort } from '../fixtures/free-port.mjs';

const bin = join(import.meta.dirname, '../../bin/octocode-browser-tools.mjs');
const chromeCandidates = [
  '/Applications/Google Chrome.app',
  ...process.env.PATH.split(delimiter).flatMap(dir =>
    ['google-chrome', 'chromium', 'chrome'].map(name => join(dir, name))
  ),
];
const skipChrome = !chromeCandidates.some(existsSync) && 'no Chrome installed';

test('MCP instructions name the webmcp op and point to the web-research guide, which holds the discovery paths and the WebMCP detail', async () => {
  const client = await connectStdio({
    command: process.execPath,
    args: [bin, '--mcp'],
  });
  try {
    const instructions = client.getInstructions() ?? '';
    // The full discovery list lives in the web-research guide; instructions name it.
    const guide = (
      await client.callTool({
        name: 'schema',
        arguments: { topic: 'web-research' },
      })
    ).content
      .map(item => item.text ?? '')
      .join('');
    for (const path of [
      '/.well-known/agent-card.json',
      '/.well-known/mcp.json',
      '/.well-known/agents.json',
      '/.well-known/ard.json',
      '/llms-full.txt',
      '/agents.txt',
      '/robots.txt',
      '/.well-known/ai-plugin.json',
    ])
      assert.ok(guide.includes(path), `web-research guide missing: ${path}`);
    for (const expected of [
      'WebMCP (In-Browser Client Tools — W3C Draft)',
      'document.modelContext',
      'form[toolname][tooldescription]',
      'WebMCP.enable',
      'WebMCP.invokeTool',
      'toolautosubmit',
    ])
      assert.ok(
        guide.includes(expected),
        `web-research guide missing: ${expected}`
      );
    for (const expected of [
      'topic: "web-research"',
      '/.well-known/agent-card.json',
      'op: "webmcp"',
      'readOnlyHint',
      'consequentialHint',
    ])
      assert.ok(
        instructions.includes(expected),
        `instructions missing: ${expected}`
      );
  } finally {
    await client.close();
  }
});

test('webmcp plan validation and safety classifications enforce readOnly, consequential, and declarative rules', () => {
  const valid = validatePlan({
    steps: [
      { op: 'webmcp' },
      {
        op: 'webmcp',
        name: 'lookup_order',
        input: { orderId: 'ORD-42' },
        save: 'lookup',
      },
      {
        op: 'webmcp',
        name: 'cancel_order',
        acknowledge: true,
        input: {
          reason: { $step: 2, pointer: '/output/status' },
        },
      },
    ],
  });
  assert.equal(valid.steps.length, 3);

  assert.throws(
    () => validatePlan({ steps: [{ op: 'webmcp', name: '   ' }] }),
    /nonempty text/
  );
  assert.throws(
    () => validatePlan({ steps: [{ op: 'webmcp', name: 'x', input: [1, 2] }] }),
    /must be an object/
  );
  assert.throws(
    () =>
      validatePlan({
        steps: [
          { op: 'goto', url: 'https://example.com' },
          {
            op: 'webmcp',
            name: 'x',
            input: { bad: { $step: 1, pointer: '/url' } },
          },
        ],
      }),
    /earlier CDP result/
  );

  // Read-only imperative tool
  const ro = {
    frameId: 'f1',
    name: 'get_quote',
    description: 'Read quote',
    inputSchema: {
      type: 'object',
      properties: { sku: { type: 'string' }, currency: { type: 'string' } },
      required: ['sku'],
    },
    annotations: { readOnlyHint: true },
  };
  assert.equal(isReadOnlyWebMcpTool(ro), true);
  assert.equal(isConsequentialWebMcpTool(ro), false);

  // Consequential overrides readOnlyHint
  const cons = {
    ...ro,
    name: 'charge_card',
    annotations: { readOnlyHint: true, consequentialHint: true },
  };
  assert.equal(isReadOnlyWebMcpTool(cons), false);
  assert.equal(isConsequentialWebMcpTool(cons), true);

  // Declarative form without autosubmit requires consent (manual submit)
  const declManual = {
    frameId: 'f1',
    name: 'ship_form',
    backendNodeId: 42,
    annotations: { readOnly: true, autosubmit: false },
  };
  assert.equal(isDeclarativeManualSubmit(declManual), true);
  assert.equal(isReadOnlyWebMcpTool(declManual), false);

  const line = formatWebMcpLine(
    [
      summarizeWebMcpTool(ro),
      summarizeWebMcpTool(cons),
      summarizeWebMcpTool(declManual),
    ],
    '[WEBMCP]'
  );
  assert.match(
    line,
    /\[WEBMCP\] tools=3: get_quote\(sku\*, currency\) \[readOnly\]/
  );
  assert.match(line, /charge_card\(sku\*, currency\) \[consequential\]/);
  assert.match(line, /ship_form\(\) \[declarative:manual-submit\]/);
});

const webmcpFixtureHtml = `<!doctype html>
<html>
<head><meta charset="utf-8"><title>WebMCP Suite</title></head>
<body>
  <h1>Order Console</h1>
  <form id="addr-form" toolname="prefill_shipping" tooldescription="Prefill shipping city and zip">
    <input name="city" required value="">
    <input name="zip" value="">
    <button type="submit">Save Shipping</button>
  </form>
  <script>
    if (document.modelContext?.registerTool) {
      document.modelContext.registerTool({
        name: 'lookup_order',
        description: 'Read order status by ID',
        inputSchema: {
          type: 'object',
          properties: { orderId: { type: 'string' } },
          required: ['orderId'],
        },
        annotations: { readOnlyHint: true },
        execute: async ({ orderId }) => ({
          orderId,
          tier: 'enterprise-plus',
          totalCents: 12900,
        }),
      });
      document.modelContext.registerTool({
        name: 'echo_tier',
        description: 'Echo tier label',
        inputSchema: {
          type: 'object',
          properties: { tier: { type: 'string' } },
          required: ['tier'],
        },
        annotations: { readOnlyHint: true },
        execute: async ({ tier }) => ({ echoed: String(tier).toUpperCase() }),
      });
      document.modelContext.registerTool({
        name: 'refund_order',
        description: 'Issue customer refund',
        inputSchema: {
          type: 'object',
          properties: { orderId: { type: 'string' } },
          required: ['orderId'],
        },
        annotations: { readOnlyHint: false, consequentialHint: true },
        execute: async ({ orderId }) => ({ refunded: true, orderId }),
      });
    }
  </script>
</body>
</html>`;

test(
  'live Chrome OOTB WebMCP checking, notifications, policy gates, $step chaining, and declarative forms',
  { skip: skipChrome, timeout: 120000 },
  async t => {
    const cwd = mkdtempSync(join(tmpdir(), 'octo-webmcp-ootb-'));
    const port = await freePort();
    const server = await new Promise(resolve => {
      const s = createServer((_req, res) => {
        res.setHeader('content-type', 'text/html; charset=utf-8');
        res.end(webmcpFixtureHtml);
      }).listen(0, '127.0.0.1', () => resolve(s));
    });
    const url = `http://127.0.0.1:${server.address().port}/`;
    const cli = async (command, input) => {
      writeFileSync(join(cwd, 'in.json'), JSON.stringify(input));
      const r = await promisify(execFile)(
        process.execPath,
        [bin, '/cli', command, '--input', 'in.json', '--json'],
        { cwd, encoding: 'utf8' }
      ).catch(error => error);
      const parsed = JSON.parse(r.stdout || r.stderr);
      return parsed.structuredContent ?? parsed;
    };

    try {
      // 1. `open` with URL checks and attaches webmcpTools right on launch
      const opened = await cli('open', { port, headless: true, url });
      assert.equal(opened.ok, true, JSON.stringify(opened));
      const openedTools = opened.data?.webmcpTools ?? [];
      if (!openedTools.length) {
        t.skip('installed Chrome did not expose WebMCP on localhost');
        return;
      }
      const toolNames = openedTools.map(item => item.name);
      assert.ok(
        toolNames.includes('lookup_order'),
        JSON.stringify(openedTools)
      );
      assert.ok(
        toolNames.includes('refund_order'),
        JSON.stringify(openedTools)
      );

      // 2a. Passive `run` without snapshot notifies in flow.webmcpTools and warnings
      const passive = await cli('run', {
        connection: { port },
        plan: {
          steps: [
            { op: 'goto', url },
            { op: 'extract', selector: 'h1', fields: ['text'] },
          ],
        },
      });
      assert.equal(passive.ok, true, JSON.stringify(passive));
      assert.ok(
        Array.isArray(passive.flow?.webmcpTools) &&
          passive.flow.webmcpTools.some(item => item.name === 'lookup_order'),
        'flow.webmcpTools populated'
      );
      assert.ok(
        (passive.warnings ?? []).some(w => w.includes('WebMCP tools on page')),
        `warnings should notify WebMCP tools: ${JSON.stringify(passive.warnings)}`
      );

      // 2b. `snapshot` step surfaces [WEBMCP] directly inside inline snapshot
      const snapped = await cli('run', {
        connection: { port },
        plan: { steps: [{ op: 'snapshot' }] },
      });
      assert.equal(snapped.ok, true, JSON.stringify(snapped));
      assert.match(snapped.snapshot ?? '', /\[WEBMCP\] tools=/);

      // 3. Read-only `webmcp` invocation + `$step` pointer chaining without acknowledge
      const chained = await cli('run', {
        connection: { port },
        plan: {
          steps: [
            {
              op: 'webmcp',
              name: 'lookup_order',
              input: { orderId: 'ORD-99' },
            },
            {
              op: 'webmcp',
              name: 'echo_tier',
              input: {
                tier: { $step: 1, pointer: '/output/tier' },
              },
            },
          ],
        },
      });
      assert.equal(chained.ok, true, JSON.stringify(chained));
      const step2Out = chained.flow?.steps?.[1]?.data?.output;
      assert.deepEqual(step2Out, { echoed: 'ENTERPRISE-PLUS' });

      // 4. Consequential / mutating tool refused without acknowledge: true, succeeds with acknowledge: true
      const refused = await cli('run', {
        connection: { port },
        plan: {
          steps: [
            {
              op: 'webmcp',
              name: 'refund_order',
              input: { orderId: 'ORD-99' },
            },
          ],
        },
      });
      assert.equal(refused.ok, false);
      assert.match(JSON.stringify(refused), /\[POLICY\].*acknowledge: true/);

      const approved = await cli('run', {
        connection: { port },
        plan: {
          steps: [
            {
              op: 'webmcp',
              name: 'refund_order',
              acknowledge: true,
              input: { orderId: 'ORD-99' },
            },
          ],
        },
      });
      assert.equal(approved.ok, true, JSON.stringify(approved));
      assert.deepEqual(approved.flow?.steps?.[0]?.data?.output, {
        refunded: true,
        orderId: 'ORD-99',
      });

      // 5. Declarative <form toolname> without toolautosubmit pre-fills inputs & awaits manual submit
      if (toolNames.includes('prefill_shipping')) {
        const prefill = await cli('run', {
          connection: { port },
          plan: {
            steps: [
              {
                op: 'webmcp',
                name: 'prefill_shipping',
                acknowledge: true,
                input: { city: 'Tel Aviv', zip: '61000' },
              },
              {
                op: 'extract',
                selector: '#addr-form input[name="city"]',
                fields: ['value'],
              },
            ],
          },
        });
        assert.equal(prefill.ok, true, JSON.stringify(prefill));
        assert.equal(
          prefill.flow?.steps?.[0]?.data?.status,
          'PendingUserSubmit'
        );
        assert.equal(prefill.flow?.steps?.[0]?.data?.prefilled, true);
        assert.equal(
          prefill.flow?.steps?.[1]?.data?.rows?.[0]?.value?.value,
          'Tel Aviv'
        );
      }
    } finally {
      try {
        await cli('cleanup', { port });
      } finally {
        server.close();
        rmSync(cwd, { recursive: true, force: true });
      }
    }
  }
);
