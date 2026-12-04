import assert from 'node:assert/strict';
import { createRequire } from 'node:module';
import { mkdir } from 'node:fs/promises';
const require = createRequire(import.meta.url);
const { chromium } = require(process.env.PLAYWRIGHT_MODULE ?? 'playwright');
const captures = new URL(
  '../../../.octocode/tmp/agentic-simulator/',
  import.meta.url
);
await mkdir(captures, { recursive: true });
const browser = await chromium.launch({ headless: true, channel: 'chrome' });
try {
  const page = await browser.newPage({
    viewport: { width: 1440, height: 1050 },
  });
  const errors = [];
  page.on('pageerror', e => errors.push(e.message));
  await page.goto(new URL('../dist/index.html', import.meta.url).href);
  assert.equal(await page.locator('.agent-card').count(), 4);
  assert.equal(
    await page.locator('link[rel=stylesheet], script[src]').count(),
    0
  );
  assert.equal(await page.locator('#scenario').inputValue(), 'research');
  assert.equal(
    await page
      .locator('.workspace')
      .evaluate(el => getComputedStyle(el).display),
    'grid'
  );
  await page.locator('#run').click();
  assert.match(await page.locator('#state').textContent(), /COMPLETE/);
  assert.equal(await page.locator('#facts').textContent(), '6');
  for (const name of [
    'memory',
    'review',
    'events',
    'swarm',
    'pipeline',
    'stampede',
    'loss',
    'overflow',
    'retry',
    'budget',
  ]) {
    await page.locator('#scenario').selectOption(name);
    await page.locator('#run').click();
    assert.match(
      await page.locator('#state').textContent(),
      ['loss', 'overflow', 'budget'].includes(name) ? /BLOCKED/ : /COMPLETE/
    );
  }
  await page.locator('[data-tab="catalog"]').click();
  assert.equal(
    await page.locator('#workflow-catalog [data-workflow]').count(),
    10
  );
  const patterns = await page
    .locator('#workflow-select option')
    .evaluateAll(options => options.map(o => o.value));
  for (const pattern of patterns) {
    await page.locator('#workflow-select').selectOption(pattern);
    await page.locator('#load-workflow').click();
    assert.equal(await page.locator('#error').isVisible(), false);
    assert.ok(
      (await page.locator('#workflow-detail').textContent()).includes(
        'Boundary:'
      )
    );
    await page.locator('#run').click();
    assert.match(
      await page.locator('#state').textContent(),
      /COMPLETE|BLOCKED/
    );
  }
  await page.locator('[data-tab="permissions"]').click();
  await page.locator('#try-permissions').click();
  await page.locator('#run').click();
  assert.match(await page.locator('#state').textContent(), /BLOCKED/);
  assert.match(
    await page.locator('#permission-events').textContent(),
    /External-origin/
  );
  await page.locator('[data-policy="allowExternalContext"]').check();
  await page.locator('#apply-trust').click();
  await page.locator('#run').click();
  assert.match(await page.locator('#state').textContent(), /COMPLETE/);
  await page.locator('[data-grant="externalRead"]').uncheck();
  await page.locator('#permission-form button[type="submit"]').click();
  await page.locator('#run').click();
  assert.match(await page.locator('#state').textContent(), /BLOCKED/);
  assert.match(
    await page.locator('#permission-events').textContent(),
    /lacks externalRead/
  );
  const hookFlow = {
    version: 1,
    name: 'Hook browser test',
    agents: [{ id: 'a', grants: ['externalRead'] }],
    nodes: [
      {
        id: 'fetch',
        type: 'tool',
        agent: 'a',
        source: 'external',
        tokens: 500,
      },
      { id: 'answer', type: 'llm', agent: 'a', after: ['fetch'] },
    ],
  };
  await page.locator('[data-tab="editor"]').click();
  await page.locator('#editor').fill(JSON.stringify(hookFlow));
  await page.locator('#load-json').click();
  await page.locator('[data-tab="permissions"]').click();
  await page.locator('#hook-id').fill('sanitize');
  await page.locator('#hook-phase').selectOption('beforeModel');
  await page.locator('#hook-decision').selectOption('redact');
  await page.locator('#hook-source').selectOption('external');
  await page.locator('#hook-fee').fill('0.001');
  await page.locator('#hook-form button[type="submit"]').click();
  assert.equal(await page.locator('#hook-list tbody tr').count(), 1);
  await page.locator('#run').click();
  assert.match(await page.locator('#state').textContent(), /COMPLETE/);
  assert.match(
    await page.locator('#hook-summary').textContent(),
    /1 invocations.*0.00100/
  );
  await page.locator('[data-tab="timeline"]').click();
  await page.locator('.agent-card').first().click();
  assert.match(
    await page.locator('#context-inspector').textContent(),
    /redacted/
  );
  await page.locator('[data-tab="permissions"]').click();
  await page.locator('[data-remove-hook="sanitize"]').click();
  await page.locator('#run').click();
  assert.match(await page.locator('#state').textContent(), /BLOCKED/);
  await page.locator('#scenario').selectOption('research');
  await page.locator('[data-tab="timeline"]').click();
  await page.locator('#profile-editor').evaluate(el => (el.open = true));
  await page.locator('#profile-model').fill('calibrated-fixture');
  await page.locator('#profile-effort').selectOption('high');
  await page.locator('#profile-reasoning').fill('100');
  await page.locator('#profile-retention').fill('0.5');
  await page.locator('#profile-form details').evaluate(el => (el.open = true));
  await page.locator('[data-profile-price="outputPrice"]').fill('9');
  await page.locator('#profile-form button[type="submit"]').click();
  let profiled = JSON.parse(await page.locator('#editor').inputValue())
    .agents[0];
  assert.equal(profiled.model, 'calibrated-fixture');
  assert.equal(profiled.effort, 'high');
  assert.equal(profiled.reasoningTokens, 100);
  assert.equal(profiled.reasoningRetention, 0.5);
  assert.equal(profiled.profile.outputPrice, 9);
  await page.locator('[data-profile-price="outputPrice"]').fill('');
  await page.locator('#profile-form button[type="submit"]').click();
  profiled = JSON.parse(await page.locator('#editor').inputValue()).agents[0];
  assert.equal(Object.hasOwn(profiled.profile, 'outputPrice'), false);
  await page.locator('#run').click();
  assert.match(await page.locator('#state').textContent(), /COMPLETE/);
  assert.match(
    await page.locator('#context-inspector').textContent(),
    /reasoning/
  );
  assert.match(await page.locator('#cached').textContent(), /reasoning/);
  await page.locator('[data-tab="compare"]').click();
  await page.locator('#algorithm-worker-profile').selectOption('worker1');
  await page.locator('#compare-algorithms').click();
  await page.waitForFunction(
    () => !document.querySelector('#compare-algorithms').disabled
  );
  assert.equal(await page.locator('#error').isVisible(), false);
  await page.locator('#algorithm-worker-profile').selectOption('');
  await page.locator('#compare-algorithms').click();
  await page.waitForFunction(
    () => !document.querySelector('#compare-algorithms').disabled
  );
  assert.equal(await page.locator('#error').isVisible(), false);
  assert.equal(await page.locator('#algorithm-results tbody tr').count(), 7);
  assert.match(
    await page.locator('#algorithm-results').textContent(),
    /Frontier/
  );
  await page.locator('[data-algorithm="0"]').click();
  const adopted = JSON.parse(await page.locator('#editor').inputValue());
  assert.equal(new Set(adopted.nodes.flatMap(n => n.requires)).size, 6);
  assert.ok(
    adopted.agents.every(
      a => a.model === 'calibrated-fixture' && a.reasoningTokens === 100
    )
  );
  await page.locator('#run').click();
  assert.match(await page.locator('#state').textContent(), /COMPLETE/);
  await page.locator('#scenario').selectOption('research');
  await page.locator('[data-tab="compare"]').click();
  await page.locator('#orchestration-settings > summary').click();
  await page.locator('[data-policy="dispatcher"]').selectOption('leastContext');
  await page.locator('#apply').click();
  await page.locator('#algorithm-items').fill('100');
  await page.locator('#algorithm-workers').fill('100');
  await page.locator('#algorithm-team-size').fill('10');
  await page.locator('#algorithm-batch-size').fill('20');
  await page.locator('#algorithm-assignment').selectOption('leastLoaded');
  await page.locator('#algorithm-durations').selectOption('uneven');
  await page.locator('#compare-algorithms').click();
  await page.waitForFunction(
    () => !document.querySelector('#compare-algorithms').disabled,
    null,
    { timeout: 120000 }
  );
  assert.equal(await page.locator('#error').isVisible(), false);
  assert.equal(await page.locator('#algorithm-results tbody tr').count(), 7);
  await page.screenshot({
    path: new URL('scale-comparison.png', captures).pathname,
    fullPage: true,
  });
  await page.locator('[data-algorithm="4"]').click();
  const hierarchy = JSON.parse(await page.locator('#editor').inputValue());
  assert.ok(hierarchy.agents.length > 100);
  assert.equal(hierarchy.policies.dispatcher, 'leastContext');
  assert.ok((await page.locator('.agent-card').count()) <= 24);
  await page.locator('[data-tab="timeline"]').click();
  await page.locator('#inspect-agent').selectOption(hierarchy.agents.at(-1).id);
  assert.match(
    await page.locator('#inspector-title').textContent(),
    new RegExp(hierarchy.agents.at(-1).name)
  );
  await page.locator('[data-tab="flow"]').click();
  await page.locator('#flow-panel details').evaluate(el => (el.open = true));
  assert.equal(await page.locator('.task-node').count(), 100);
  await page.locator('#tasks-next').click();
  assert.match(await page.locator('#task-page').textContent(), /101–200/);
  await page.locator('[data-tab="compare"]').click();
  await page.locator('#run-campaign').click();
  assert.ok((await page.locator('#campaign-results tbody tr').count()) >= 6);
  await page.locator('#scenario').selectOption('research');
  await page.locator('#quick-check').click();
  assert.equal(await page.locator('#check-results tbody tr').count(), 5);
  for (const name of [
    'Work completion',
    'Primary evidence',
    'Required reply outcomes',
    'Cost ceiling',
    'Context pressure',
    'Drain state',
  ])
    assert.equal(
      await page
        .locator('#audit .audit-item')
        .filter({ hasText: name })
        .count(),
      1
    );
  assert.equal(await page.locator('#areas .area-card').count(), 6);
  await page.locator('[data-tab="compare"]').click();
  await page.locator('#sweep').click();
  assert.equal(await page.locator('#sweep-results tbody tr').count(), 11);
  assert.ok((await page.locator('#sweep-chart circle').count()) > 0);
  const beforeCandidate = JSON.parse(
    await page.locator('#editor').inputValue()
  );
  await page.locator('[data-variant="1"]').click();
  const afterCandidate = JSON.parse(await page.locator('#editor').inputValue());
  assert.deepEqual(afterCandidate.nodes, beforeCandidate.nodes);
  assert.equal(afterCandidate.name, beforeCandidate.name);
  assert.equal(await page.locator('[data-policy="cache"]').inputValue(), 'off');
  await page.locator('#scenario').selectOption('memory');
  await page.locator('#run').click();
  await page.locator('[data-tab="memory"]').click();
  assert.equal(await page.locator('#memory-store tbody tr').count(), 1);
  assert.match(
    await page.locator('#memory-summary').textContent(),
    /1 stored hits \/ 2 reads/
  );
  assert.equal(await page.locator('#cost-ledger tbody tr').count(), 6);
  assert.equal(await page.locator('#cache-layers tbody tr').count(), 6);
  await page.locator('#cache-settings').evaluate(el => (el.open = true));
  await page.locator('[data-policy="resumeCache"]').selectOption('retain');
  await page.locator('#apply').click();
  assert.equal(
    JSON.parse(await page.locator('#editor').inputValue()).policies.resumeCache,
    'retain'
  );
  await page.locator('#run').click();
  await page.locator('[data-tab="flow"]').click();
  assert.ok((await page.locator('#dag .edge').count()) > 0);
  await page.locator('#dag [data-task="recall"]').focus();
  await page.keyboard.press('Enter');
  assert.equal(
    await page.locator('[data-tab="timeline"]').getAttribute('aria-selected'),
    'true'
  );
  assert.ok(
    await page.locator('#context-chart polyline').getAttribute('points')
  );
  await page.locator('[data-tab="editor"]').click();
  await page.locator('#node-id').fill('extra_memory');
  await page.locator('#node-type').selectOption('memoryRead');
  await page.locator('#node-memory').fill('finding');
  await page.locator('#node-memory-scope').selectOption('agent');
  await page.locator('#node-after').fill('answer');
  await page.locator('#node-form button[type="submit"]').click();
  assert.ok(
    JSON.parse(await page.locator('#editor').inputValue()).nodes.some(
      n =>
        n.id === 'extra_memory' &&
        n.memoryKey === 'finding' &&
        n.memoryScope === 'agent'
    )
  );
  const modular = {
    name: 'Modular smoke',
    agents: [{ id: 'a' }],
    modules: [
      {
        id: 'scout',
        nodes: [
          {
            id: 'read',
            type: 'tool',
            agent: 'a',
            tokens: 100,
            evidence: ['claim'],
          },
        ],
      },
      {
        id: 'review',
        nodes: [
          { id: 'verify', type: 'verify', agent: 'a', requires: ['claim'] },
        ],
      },
    ],
    links: [
      {
        from: { module: 'scout', task: 'read' },
        to: { module: 'review', task: 'verify' },
      },
    ],
  };
  await page.locator('#editor').fill(JSON.stringify(modular));
  await page.locator('#load-json').click();
  await page.locator('#run').click();
  assert.match(await page.locator('#state').textContent(), /COMPLETE/);
  assert.equal(await page.locator('#facts').textContent(), '1');
  await page.locator('#scenario').selectOption('research');
  await page.locator('[data-tab="compare"]').click();
  await page.locator('#compare').click();
  assert.equal(await page.locator('#comparison tbody tr').count(), 2);
  await page.locator('[data-tab="editor"]').click();
  const flow = JSON.parse(await page.locator('#editor').inputValue());
  flow.name = '<img src=x onerror="window.BAD=true">';
  await page.locator('#editor').fill(JSON.stringify(flow));
  await page.locator('#load-json').click();
  assert.equal(await page.evaluate(() => window.BAD), undefined);
  await page.locator('#editor').fill('{invalid');
  await page.locator('#load-json').click();
  assert.equal(await page.locator('#error').isVisible(), true);
  await page.locator('#scenario').selectOption('recovery');
  await page.locator('[data-tab="timeline"]').click();
  for (let i = 0; i < 100; i++) {
    if (
      (await page.locator('#notice').textContent()).includes('action: publish')
    )
      break;
    await page.locator('#step').click();
  }
  assert.match(await page.locator('#notice').textContent(), /action: publish/);
  await page.locator('#crash').click();
  await page.locator('#resume').click();
  await page.locator('#run').click();
  assert.match(await page.locator('#state').textContent(), /COMPLETE/);
  await page.locator('#scenario').selectOption('research');
  await page.locator('[data-policy="captureFailure"]').check();
  await page.locator('#apply').click();
  await page.locator('#run').click();
  assert.match(await page.locator('#state').textContent(), /BLOCKED/);
  await page.locator('#scenario').selectOption('swarm');
  await page.locator('#step').click();
  await page.locator('#step').click();
  await page.locator('#step').click();
  await page.locator('#run').click();
  await page.locator('[data-tab="overview"]').click();
  await page.screenshot({
    path: new URL('desktop.png', captures).pathname,
    fullPage: true,
  });
  await page.locator('#theme').click();
  await page.screenshot({
    path: new URL('dark.png', captures).pathname,
    fullPage: true,
  });
  for (const width of [320, 736, 1024, 1440]) {
    await page.setViewportSize({ width, height: 1050 });
    assert.ok(
      await page.evaluate(
        () => document.documentElement.scrollWidth <= innerWidth
      ),
      `horizontal overflow at ${width}`
    );
    await page.locator('[data-tab="overview"]').click();
    if (width === 320) {
      await page.screenshot({
        path: new URL('mobile.png', captures).pathname,
        fullPage: true,
      });
      await page.locator('#configure').click();
      assert.equal(await page.locator('#harness-config').isVisible(), true);
      await page.locator('#configure').click();
      assert.equal(await page.locator('#harness-config').isVisible(), false);
    }
    assert.ok(
      await page.evaluate(
        () => document.documentElement.scrollWidth <= innerWidth
      ),
      `overview overflow at ${width}`
    );
    await page.locator('[data-tab="source"]').click();
    assert.equal(await page.locator('#source-results tbody tr').count(), 4);
    assert.ok(
      await page.evaluate(
        () => document.documentElement.scrollWidth <= innerWidth
      ),
      `source overflow at ${width}`
    );
    for (const tab of ['permissions', 'catalog', 'memory', 'compare']) {
      await page.locator(`[data-tab="${tab}"]`).click();
      assert.ok(
        await page.evaluate(
          () => document.documentElement.scrollWidth <= innerWidth
        ),
        `${tab} overflow at ${width}`
      );
    }
  }
  const downloaded = page.waitForEvent('download');
  await page.locator('[data-tab="trace"]').click();
  await page.locator('#export-trace').click();
  assert.equal((await downloaded).suggestedFilename(), 'agentic-run.json');
  assert.deepEqual(errors, []);
  process.stdout.write(
    'Browser checks passed: 12 presets, model/effort/reasoning profiles, seven fixed-work strategies, 100-worker hierarchy, paged large-flow inspection, robustness campaign, 10 catalog workflows, grants, trust gates, redaction hooks, acceptance suite, policy sweep, memory ledger, graph navigation, context chart, node builder, module import, faults, A/B, exports, four viewport sizes and light/dark rendering.\n'
  );
} finally {
  await browser.close();
}
