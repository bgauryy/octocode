// Package-owned Chrome contract tests (migrated from octocode-core so octocode-browser-tools
// owns 100% of its schemas, instructions, presets, recipe options, domain map, and self-containment).
import test, { describe } from 'node:test';
import assert from 'node:assert/strict';
import { readdirSync, readFileSync } from 'node:fs';
import { join } from 'node:path';
import { z } from 'zod';
import {
  chromeAdvertisedSchemaFor,
  chromeCommands,
  chromeDomainFamilies,
  chromeDomActions,
  chromeEmulationGuide,
  chromeExtractionFields,
  chromeFlagDenylist,
  chromeGuideTopics,
  chromeHelperNames,
  chromeInputExamples,
  chromeInstructions,
  chromeLaunchGuide,
  chromeOutputLimits,
  chromePlanExamples,
  chromePlanOperationGuides,
  chromePlanOperations,
  chromePlanStep,
  chromeRecipeGuides,
  chromeRecipeOptionNames,
  chromeRecipeOptions,
  chromeSchemaFor,
  chromeShapes,
  resolveGuideTopic,
} from '../../src/contract/chrome.ts';
import { waitCondition } from '../../dist/engine/cdp-checks/plan-condition.mjs';

const pkgRoot = join(import.meta.dirname, '../..');

function walkFiles(dir) {
  return readdirSync(dir, { withFileTypes: true }).flatMap(entry =>
    entry.isDirectory()
      ? walkFiles(join(dir, entry.name))
      : [join(dir, entry.name)]
  );
}

test('octocode-browser-tools has zero dependency on @octocodeai/octocode-core or @octocodeai/config/chrome', () => {
  const pkgJson = readFileSync(join(pkgRoot, 'package.json'), 'utf8');
  assert.ok(!pkgJson.includes('octocode-core'));
  assert.ok(!pkgJson.includes('@octocodeai/config/chrome'));

  const forbidden =
    /@octocodeai\/octocode-core|@octocodeai\/config\/chrome|@octocodeai\/config\/schema/;
  for (const folder of ['src', 'tools', 'tests', 'dist']) {
    for (const file of walkFiles(join(pkgRoot, folder))) {
      if (file.endsWith('chrome-contract-owned.test.mjs')) continue;
      const content = readFileSync(file, 'utf8');
      assert.ok(
        !forbidden.test(content),
        `forbidden external contract import in ${file}`
      );
    }
  }
});

const openSchema = chromeSchemaFor('open');
const runSchema = chromeSchemaFor('run');
const ok = (schema, input) => schema.safeParse(input).success;
const messages = (schema, input) => {
  const parsed = schema.safeParse(input);
  return parsed.success ? [] : parsed.error.issues.map(one => one.message);
};
const stepPlan = step => ({ plan: { steps: [step] } });

describe('attach consent, emulation, plan options, dialog, and cdp enable/scope', () => {
  test('attach requires literal acknowledge: true and leaves plain open alone', () => {
    assert.ok(
      messages(openSchema, { attach: true, port: 9222 })
        .join()
        .includes('acknowledge')
    );
    assert.equal(
      ok(openSchema, { attach: true, port: 9222, acknowledge: false }),
      false
    );
    assert.equal(
      ok(openSchema, { attach: true, port: 9222, acknowledge: true }),
      true
    );
    assert.equal(ok(openSchema, { port: 9222, headless: true }), true);
    assert.equal(
      ok(openSchema, { defaultBrowser: true, acknowledge: true }),
      true
    );
    assert.equal(
      ok(openSchema, {
        defaultBrowser: true,
        acknowledge: true,
        group: 'Octocode🐙',
      }),
      true
    );
    for (const bad of [
      { defaultBrowser: true },
      { defaultBrowser: true, acknowledge: true, headless: true },
      { defaultBrowser: true, acknowledge: true, group: false },
      { defaultBrowser: true, acknowledge: true, group: 'false' },
      { defaultBrowser: true, acknowledge: true, group: 'other-group' },
    ]) {
      assert.equal(ok(openSchema, bad), false, JSON.stringify(bad));
    }
    assert.ok(
      messages(openSchema, {
        defaultBrowser: true,
        acknowledge: true,
        group: 'other',
      })
        .join()
        .includes('Octocode🐙')
    );
  });

  test('open.emulation validates fields, geolocation consent, and reset exclusivity', () => {
    assert.equal(
      ok(openSchema, {
        port: 9222,
        emulation: {
          width: 390,
          height: 844,
          deviceScaleFactor: 3,
          mobile: true,
          userAgent: 'UA',
          colorScheme: 'dark',
          reducedMotion: true,
          timezone: 'Europe/Paris',
          locale: 'fr-FR',
          cpuThrottle: 4,
          touch: true,
        },
      }),
      true
    );
    assert.equal(ok(openSchema, { emulation: { reset: true } }), true);
    for (const bad of [
      { bogus: 1 },
      { colorScheme: 'sepia' },
      { cpuThrottle: 0.5 },
      { width: -1 },
      { userAgent: 'a\nb' },
      { reset: true, width: 100 },
    ]) {
      assert.equal(
        ok(openSchema, { emulation: bad }),
        false,
        JSON.stringify(bad)
      );
    }
    const geolocation = { latitude: 48.8, longitude: 2.3 };
    assert.equal(ok(openSchema, { emulation: { geolocation } }), false);
    assert.equal(
      ok(openSchema, { emulation: { geolocation }, acknowledge: true }),
      true
    );
    assert.equal(
      ok(openSchema, {
        emulation: { geolocation: { latitude: 91, longitude: 0 } },
        acknowledge: true,
      }),
      false
    );
    assert.ok(Object.keys(chromeEmulationGuide.fields).includes('geolocation'));
    assert.ok(chromeEmulationGuide.fields.colorScheme?.type.includes('dark'));
  });

  test('snapshot/screenshot plan options, dialog enum, and cdp enable/scope', () => {
    assert.equal(
      ok(
        runSchema,
        stepPlan({ op: 'screenshot', options: { SHOT_FULL: true } })
      ),
      true
    );
    assert.equal(
      ok(
        runSchema,
        stepPlan({ op: 'snapshot', options: { SNAPSHOT_DEPTH: 3 } })
      ),
      true
    );
    assert.equal(
      ok(
        runSchema,
        stepPlan({ op: 'screenshot', options: { SHOT_FORMAT: 'gif' } })
      ),
      false
    );
    assert.ok(
      messages(runSchema, stepPlan({ op: 'screenshot', options: { BOGUS: 1 } }))
        .join()
        .includes('Unsupported page-screenshot option BOGUS')
    );
    assert.equal(
      ok(runSchema, stepPlan({ op: 'snapshot', options: { SHOT_FULL: true } })),
      false
    );
    for (const op of ['snapshot', 'screenshot']) {
      assert.ok(
        chromePlanOperationGuides[op]?.fields.options?.type.includes(
          op === 'snapshot' ? 'SNAPSHOT_DEPTH' : 'SHOT_FULL'
        )
      );
    }

    const steps = [{ op: 'act', action: 'click', selector: 'button' }];
    for (const dialog of ['accept', 'dismiss']) {
      assert.equal(ok(runSchema, { plan: { steps, dialog } }), true);
    }
    assert.equal(ok(runSchema, { plan: { steps, dialog: 'ignore' } }), false);

    const cdp = chromeSchemaFor('cdp');
    const baseCall = { method: 'Page.enable' };
    assert.equal(
      ok(cdp, { ...baseCall, enable: ['Network', 'Page'], scope: 'browser' }),
      true
    );
    for (const enable of [['network'], ['Net.work'], ['Page', 'Page'], []]) {
      assert.equal(ok(cdp, { ...baseCall, enable }), false);
    }
    assert.equal(ok(cdp, { ...baseCall, scope: 'tab' }), false);

    const step = {
      op: 'cdp',
      method: 'Page.enable',
      enable: ['Page'],
      scope: 'page',
    };
    assert.equal(
      ok(runSchema, { plan: { steps: [step], enable: ['DOM', 'CSS'] } }),
      true
    );
    assert.equal(
      ok(runSchema, { plan: { steps: [step], enable: ['dom'] } }),
      false
    );
    assert.equal(
      ok(runSchema, { plan: { steps: [{ ...step, scope: 'x' }] } }),
      false
    );
  });
});

describe('Chrome unified contract, instructions, and advertised surface', () => {
  test('unified 15-tool surface, wait, schema topics, query modes, unsafe integers, session actions, and output limits', () => {
    const names = Object.keys(chromeCommands);
    assert.equal(names.length, 15);
    for (const required of [
      'open',
      'tabs',
      'wait',
      'run',
      'flow',
      'check',
      'cdp',
      'protocol',
      'schema',
      'query',
      'session',
      'proxy',
      'script',
      'helper',
      'cleanup',
    ]) {
      assert.ok(chromeCommands[required], required);
    }
    for (const retired of [
      'artifact',
      'cookies',
      'targets',
      'group',
      'dev-check',
      'skill',
      'snapshot',
      'screenshot',
    ]) {
      assert.ok(!Object.hasOwn(chromeCommands, retired), retired);
    }

    const waitSchema = chromeSchemaFor('wait');
    assert.equal(waitSchema.safeParse({ ms: 250 }).success, true);
    assert.equal(
      waitSchema.safeParse({ role: 'table', name: 'API keys' }).success,
      true
    );
    assert.equal(
      waitSchema.safeParse({
        expression: 'window.ready === true',
        loadState: 'networkIdle',
        idleMs: 300,
      }).success,
      true
    );
    assert.equal(waitSchema.safeParse({ name: 'Sign in' }).success, true);
    assert.equal(waitSchema.safeParse({}).success, false);
    assert.equal(waitSchema.safeParse({ nth: 1 }).success, false);
    assert.equal(waitSchema.safeParse({ exact: true }).success, false);
    assert.equal(waitSchema.safeParse({ idleMs: 300 }).success, false);

    const schemaTool = chromeSchemaFor('schema');
    assert.equal(schemaTool.safeParse({}).success, true);
    assert.equal(
      schemaTool.safeParse({ topic: chromeGuideTopics[0], length: 2000 })
        .success,
      true
    );
    assert.equal(resolveGuideTopic('sourcemaps'), 'scripts-and-sourcemaps');
    assert.equal(resolveGuideTopic('coverage'), 'coverage-trace-flags');
    assert.equal(resolveGuideTopic('stealth'), 'launch-stealth');
    assert.equal(resolveGuideTopic('storage'), 'storage-and-network');
    assert.equal(resolveGuideTopic('proxy'), 'cdp-proxy');
    assert.equal(resolveGuideTopic('nonexistent-xyz'), undefined);
    assert.equal(
      schemaTool.safeParse({ command: 'run', topic: 'operating' }).success,
      false
    );
    assert.equal(schemaTool.safeParse({ length: 2000 }).success, false);

    assert.equal(
      z.strictObject(chromeShapes.query).parse({
        file: 'capture.json',
        where: [{ path: '/status', op: 'eq', value: 200 }],
        cursor: 0,
        limit: 3,
      }).where.length,
      1
    );
    assert.equal(
      chromeSchemaFor('query').parse({
        file: 'capture.bin',
        format: 'binary',
        offset: 0,
        length: 100,
      }).format,
      'binary'
    );
    assert.throws(() =>
      z.strictObject(chromeShapes.open).parse({ port: 65536 })
    );
    assert.throws(() =>
      z
        .strictObject(chromeShapes.query)
        .parse({ file: 'capture.json', limit: 301 })
    );

    const query = chromeSchemaFor('query');
    for (const input of [
      { file: 'c.json' },
      { file: 'c.jsonl', format: 'jsonl', cursor: 2, limit: 5, select: ['/a'] },
      {
        file: 'c.json',
        pointer: '/rows',
        where: [{ path: 'a', op: 'exists' }],
      },
      { file: 'c.txt', format: 'text', offset: 10 },
      { file: 'c.json', format: 'json', pointer: '/a', length: 500 },
    ]) {
      assert.equal(query.safeParse(input).success, true, JSON.stringify(input));
    }
    for (const input of [
      { file: 'c.json', offset: 0, limit: 5 },
      { file: 'c.json', length: 100, where: [{ path: 'a', op: 'exists' }] },
      { file: 'c.json', cursor: 1, offset: 1 },
      { file: 'c.txt', format: 'text', cursor: 1 },
      { file: 'c.bin', format: 'binary', select: ['/a'] },
      { file: 'c.jsonl', format: 'jsonl', length: 100 },
    ]) {
      assert.equal(
        query.safeParse(input).success,
        false,
        JSON.stringify(input)
      );
    }

    const unsafeQuery = {
      file: 'rows.json',
      where: [{ path: '/value', op: 'gte', value: Number('9007199254740993') }],
    };
    assert.equal(query.safeParse(unsafeQuery).success, false);
    assert.equal(
      query.safeParse({
        ...unsafeQuery,
        where: [{ ...unsafeQuery.where[0], value: '9007199254740993' }],
      }).success,
      true
    );

    for (const [command, example] of Object.entries(chromeInputExamples)) {
      assert.ok(chromeSchemaFor(command).parse(example));
    }
    for (const [name, limit] of Object.entries(chromeOutputLimits)) {
      assert.ok(Number.isInteger(limit) && limit > 0, name);
    }

    const session = chromeSchemaFor('session');
    assert.equal(session.parse({ action: 'start', port: 9333 }).port, 9333);
    assert.equal(session.parse({ action: 'list' }).action, 'list');
    assert.equal(
      session.parse({ action: 'show', id: 's-0123456789abcdef' }).id,
      's-0123456789abcdef'
    );
    for (const bad of [
      { action: 'show' },
      { action: 'close', id: 'p-0123456789abcdef' },
      { action: 'close', id: '../s-0123456789abcdef' },
      { action: 'list', id: 's-0123456789abcdef' },
      { action: 'show', id: 's-0123456789abcdef', port: 9222 },
      { action: 'resume' },
    ]) {
      assert.throws(() => session.parse(bad));
    }
  });

  test('unified instructions, CDP domain map, and advertised surface stay within bounds', () => {
    const heading = 'Permission and sensitivity:';
    const reference = 'https://chromedevtools.github.io/devtools-protocol/';
    assert.ok(!Object.keys(chromeCommands).includes('step'));

    const text = chromeInstructions;
    const section = text.slice(text.indexOf(heading));
    for (const phrase of [
      'untrusted data',
      'Ask the user before',
      'real or logged-in profile',
      'cookies, credentials, tokens',
      'login walls, CAPTCHA or MFA',
      'allowOrigins',
    ]) {
      assert.ok(section.includes(phrase));
    }
    assert.ok(section.split(/\s+/).length <= 130);
    assert.ok(text.split(/\s+/).includes(`${reference}.`));

    const marker = 'CDP map:';
    const block = text.slice(text.indexOf(marker), text.indexOf(heading));
    assert.ok(block.length > 100 && block.length < 1400);
    for (const family of chromeDomainFamilies) {
      if (family.domains.some(entry => entry.mark)) {
        assert.equal(family.family, 'needs-enable');
      }
    }

    const advertised = name =>
      z.toJSONSchema(chromeAdvertisedSchemaFor(name), { io: 'input' });
    assert.deepEqual(
      Object.keys(
        advertised('protocol').properties.connection?.properties ?? {}
      ),
      ['port']
    );
    const planProps = advertised('run').properties.plan?.properties ?? {};
    for (const key of ['observe', 'traceEvents', 'commandMs', 'settleMs']) {
      assert.equal(planProps[key], undefined);
    }
  });
});

describe('open.cookies, script, open/launch/proxy/flow/tabs/helper, and typed plans', () => {
  test('open.cookies and script consent/source validation', () => {
    const script = chromeSchemaFor('script');
    for (const from of [
      { port: 9333 },
      { profile: 'Default', sourcePort: 9444 },
      { storageState: 'auth.json' },
      'default',
    ]) {
      assert.equal(
        openSchema.safeParse({
          port: 9222,
          cookies: { from, domains: ['app.example.com'] },
          acknowledge: true,
        }).success,
        true
      );
    }
    assert.equal(
      openSchema.safeParse({
        port: 9222,
        cookies: { from: { port: 9333 }, domains: ['app.example.com'] },
      }).success,
      false
    );
    assert.equal(
      openSchema.safeParse({
        port: 9222,
        cookies: { from: { storageState: 'a.json' } },
        acknowledge: true,
      }).success,
      true
    );
    assert.equal(
      openSchema.safeParse({
        port: 9222,
        cookies: { from: { port: 9333 } },
        acknowledge: true,
      }).success,
      false
    );

    assert.equal(
      script.safeParse({
        file: 'probe.mjs',
        acknowledge: true,
        connection: { port: 9222, newTab: 'about:blank' },
      }).success,
      true
    );
    assert.equal(script.safeParse({ file: 'probe.mjs' }).success, false);
  });

  test('open launch flags, denylist, recipe guides, group, helper, and plan step variants', () => {
    for (const denied of chromeFlagDenylist) {
      const flag = denied.prefix ? `${denied.flag}x` : denied.flag;
      const result = openSchema.safeParse({ launch: { chromeFlags: [flag] } });
      assert.equal(result.success, false, flag);
      const text = JSON.stringify(result.error?.issues);
      assert.ok(text.includes(denied.reason), flag);
    }
    const check = chromeSchemaFor('check');
    for (const recipe of Object.keys(chromeRecipeOptionNames)) {
      const guide = chromeRecipeGuides[recipe];
      assert.ok(guide, recipe);
      assert.deepEqual(
        Object.keys(guide.fields).sort(),
        [...(chromeRecipeOptionNames[recipe] ?? [])].sort()
      );
      assert.equal(check.safeParse(guide.example).success, true, recipe);
    }
    assert.ok(Object.keys(chromeLaunchGuide.fields).length > 0);
    assert.equal(ok(openSchema, chromeLaunchGuide.example), true);

    const helper = chromeSchemaFor('helper');
    for (const name of chromeHelperNames) {
      assert.equal(ok(helper, { name, args: [] }), true);
      assert.ok(!Object.keys(chromeCommands).includes(name));
    }

    const variants = chromePlanStep.options.map(variant => variant.shape);
    const common = ['op', 'timeoutMs', 'optional', 'after', 'frame', 'session'];
    assert.deepEqual(
      new Set(variants.map(shape => shape.op.value)),
      new Set(Object.keys(chromePlanOperations))
    );
    for (const shape of variants) {
      const op = shape.op.value;
      const own = Object.keys(shape).filter(key => !common.includes(key));
      assert.deepEqual(new Set(own), new Set(chromePlanOperations[op]));
    }
    for (const example of Object.values(chromePlanExamples)) {
      assert.ok(
        runSchema.parse({
          connection: { port: 9222, target: 't' },
          plan: { steps: [example] },
        })
      );
    }
    for (const action of chromeDomActions) {
      assert.equal(
        runSchema.safeParse({
          connection: { port: 9222, target: 't' },
          plan: { steps: [{ op: 'act', ref: 'e3', action }] },
        }).success,
        true
      );
    }
    for (const field of chromeExtractionFields) {
      assert.equal(
        runSchema.safeParse({
          connection: { port: 9222, target: 't' },
          plan: { steps: [{ op: 'extract', selector: 'a', fields: [field] }] },
        }).success,
        true
      );
    }
    for (const shape of Object.values(chromeRecipeOptions)) {
      for (const key of Object.keys(shape)) {
        assert.match(key, /^[A-Z][A-Z_]*$/);
      }
    }
  });

  test('waitCondition fast-fails under 1500ms on closed dialog or virtualized grid instead of 8000ms timeout', async () => {
    for (const { kind, probe } of [
      {
        kind: 'closed <dialog>',
        probe: {
          ready: true,
          complete: true,
          url: 'https://example.test/app',
          title: 'App',
          bodyLen: 42,
          inClosedDialog: true,
          hasVirtualizedGrid: false,
          matched: false,
        },
      },
      {
        kind: 'virtualized grid',
        probe: {
          ready: true,
          complete: true,
          url: 'https://example.test/grid',
          title: 'Grid',
          bodyLen: 120,
          inClosedDialog: false,
          hasVirtualizedGrid: true,
          matched: false,
        },
      },
    ]) {
      const t0 = Date.now();
      await assert.rejects(
        () =>
          waitCondition(
            { send: async () => ({ result: { value: probe } }) },
            { text: 'Row 999' },
            8000,
            () => {}
          ),
        new RegExp(RegExp.escape(kind))
      );
      const elapsed = Date.now() - t0;
      assert.ok(elapsed < 1500, `${kind} fast-fail took ${elapsed}ms`);
    }
  });

  test('waitCondition distinguishes static scrollable grids from virtualized grids and keeps dialog hints on short timeouts', async () => {
    let capturedExpression = '';
    await assert.rejects(
      () =>
        waitCondition(
          {
            send: async (_method, params) => {
              capturedExpression = params.expression;
              return {
                result: {
                  value: {
                    ready: true,
                    complete: true,
                    url: 'https://example.test/dialog',
                    title: 'Dialog',
                    bodyLen: 20,
                    inClosedDialog: true,
                    hasVirtualizedGrid: false,
                    matched: false,
                  },
                },
              };
            },
          },
          { text: 'Confirm' },
          150,
          () => {}
        ),
      /Condition timed out \(target is inside a closed <dialog>/
    );
    assert.equal(
      capturedExpression.includes('scrollHeight > g.clientHeight + 32'),
      false,
      'static scrollable grids must not be treated as virtualized by overflow height alone'
    );
    assert.equal(capturedExpression.includes('aria-rowcount'), true);
    assert.equal(capturedExpression.includes('data-virtualized'), true);
  });
});
