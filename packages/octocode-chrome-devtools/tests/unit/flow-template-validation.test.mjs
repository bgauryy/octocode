import test from 'node:test';
import assert from 'node:assert/strict';
import { build } from 'esbuild';
import {
  cpSync,
  mkdtempSync,
  rmSync,
  mkdirSync,
  symlinkSync,
  writeFileSync,
} from 'node:fs';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { pathToFileURL } from 'node:url';
import { spawnSync } from 'node:child_process';

const root = resolve(import.meta.dirname, '../..');
const work = mkdtempSync(join(tmpdir(), 'chrome-flow-template-'));
cpSync(join(root, 'dist/engine'), join(work, 'engine'), { recursive: true });
await build({
  entryPoints: [
    'flow-command',
    'flows/flow-core',
    'cdp-checks/plan-validate',
  ].map(name => join(root, 'src/engine', `${name}.mts`)),
  outbase: join(root, 'src/engine'),
  outdir: join(work, 'engine'),
  outExtension: { '.js': '.mjs' },
  bundle: false,
  platform: 'node',
  format: 'esm',
  target: 'node24',
});
const {
  validateDefinition,
  resolveParams,
  expandFlow,
  validateExpanded,
  saveFlow,
  loadFlows,
} = await import(pathToFileURL(join(work, 'engine/flows/flow-core.mjs')));
test.after(() => rmSync(work, { recursive: true, force: true }));

test('direct flow entry executes through a symlink and imports remain inert', () => {
  const entry = join(work, 'engine/flow-command.mjs');
  const linked = join(work, 'flow-entry.mjs');
  symlinkSync(entry, linked);
  const invoke = file =>
    spawnSync(process.execPath, [file, '--help'], {
      cwd: work,
      encoding: 'utf8',
      timeout: 10000,
    });
  const direct = invoke(entry);
  assert.equal(direct.status, 0, direct.stderr);
  assert.match(direct.stdout, /Usage: flow list/);
  const viaLink = invoke(linked);
  assert.equal(viaLink.status, 0, viaLink.stderr);
  assert.equal(viaLink.stdout, direct.stdout);
  const imported = spawnSync(
    process.execPath,
    [
      '--input-type=module',
      '-e',
      `await import(${JSON.stringify(pathToFileURL(entry).href)})`,
    ],
    { cwd: work, encoding: 'utf8', timeout: 10000 }
  );
  assert.equal(imported.status, 0, imported.stderr);
  assert.equal(imported.stdout, '');
  assert.equal(imported.stderr, '');
});

const template = () => ({
  name: 'history-pattern',
  description: 'A history direction supplied by the caller',
  expects: [],
  params: {
    direction: {
      type: 'string',
      required: true,
      pattern: '^(back|forward)$',
      description: 'Direction',
    },
  },
  plan: { steps: [{ op: 'history', direction: '{{direction}}' }] },
});

test('a required constrained parameter is not rejected by a fabricated sample, and actual values still validate', () => {
  const def = template();
  assert.doesNotThrow(() => validateDefinition(def));
  const { values } = resolveParams(def, { direction: 'back' });
  assert.doesNotThrow(() => validateExpanded(expandFlow(def, values).plan, []));
  assert.throws(
    () => resolveParams(def, { direction: 'sideways' }),
    /must match/
  );
  const flexible = template();
  flexible.params.direction.pattern = '.+';
  assert.doesNotThrow(() => validateDefinition(flexible));
  const bad = resolveParams(flexible, { direction: 'sideways' }).values;
  assert.throws(
    () => validateExpanded(expandFlow(flexible, bad).plan, []),
    /history needs direction/
  );
});

test('unresolved templates still reject unknown literal operations, owner fields and malformed placeholders', () => {
  const badPlans = [
    { steps: [{ op: 'unknown-operation' }] },
    { steps: [{ op: 'history', direction: '{{direction}}', typo: true }] },
    { steps: [{ op: 'history', direction: '{{direction}}' }], typo: true },
    {
      steps: [{ op: 'history', direction: '{{direction}}' }],
      observe: { afterMs: 10, typo: true },
    },
    {
      steps: [
        {
          op: 'cdp',
          method: 'Runtime.enable',
          after: { typo: '{{direction}}' },
        },
      ],
    },
    {
      steps: [
        {
          op: 'cdp',
          method: 'Runtime.enable',
          frame: { typo: '{{direction}}' },
        },
      ],
    },
  ];
  for (const plan of badPlans)
    assert.throws(
      () => validateDefinition({ ...template(), plan }),
      /Unsupported op|Unknown .* field/
    );
  assert.throws(
    () =>
      validateDefinition({
        ...template(),
        plan: { steps: [{ op: 'goto', url: '{{bad-name}}' }] },
      }),
    /Malformed placeholder/
  );
  assert.throws(
    () =>
      validateDefinition({
        ...template(),
        plan: { steps: [{ op: 'goto', url: '{{unknown}}' }] },
      }),
    /no param definition/
  );
});

test('concrete and default-complete definitions retain full semantic validation', () => {
  assert.throws(
    () =>
      validateDefinition({
        ...template(),
        params: {},
        plan: { steps: [{ op: 'history', direction: 'sideways' }] },
      }),
    /history needs direction/
  );
  const def = template();
  def.params.direction = {
    type: 'string',
    description: 'Direction',
    default: 'sideways',
  };
  assert.throws(() => validateDefinition(def), /history needs direction/);
  def.params.direction.default = 'back';
  assert.doesNotThrow(() => validateDefinition(def));
});

test('declared parameter types must fit their plan positions without inventing parameter values', () => {
  const def = (type, plan) => ({
    ...template(),
    params: { input: { type, required: true, description: 'An actual input' } },
    plan,
  });
  for (const [type, plan, field] of [
    [
      'string',
      { steps: [{ op: 'wait', selector: 'main', timeoutMs: '{{input}}' }] },
      /timeoutMs/,
    ],
    [
      'number',
      { steps: [{ op: 'history', direction: '{{input}}' }] },
      /direction/,
    ],
    [
      'string',
      { steps: [{ op: 'reload', ignoreCache: '{{input}}' }] },
      /ignoreCache/,
    ],
    [
      'number',
      {
        steps: [{ op: 'cdp', method: 'Runtime.enable', session: '{{input}}' }],
      },
      /session/,
    ],
    [
      'boolean',
      { steps: [{ op: 'wait', after: { selector: '{{input}}' } }] },
      /selector/,
    ],
    [
      'string',
      { steps: [{ op: 'snapshot' }], observe: { afterMs: '{{input}}' } },
      /afterMs/,
    ],
  ])
    assert.throws(() => validateDefinition(def(type, plan)), field);
  assert.doesNotThrow(() =>
    validateDefinition(
      def('number', {
        waitMs: '{{input}}',
        steps: [{ op: 'wait', selector: 'main', timeoutMs: '{{input}}' }],
        observe: { afterMs: '{{input}}' },
      })
    )
  );
  assert.doesNotThrow(() =>
    validateDefinition(
      def('boolean', {
        traceEvents: '{{input}}',
        steps: [
          { op: 'reload', ignoreCache: '{{input}}', optional: '{{input}}' },
        ],
      })
    )
  );
  assert.doesNotThrow(() =>
    validateDefinition(
      def('number', {
        steps: [{ op: 'wait', selector: '#row-{{input}}' }],
      })
    )
  );
  const bounded = def('number', {
    steps: [{ op: 'wait', selector: 'main', timeoutMs: '{{input}}' }],
  });
  assert.doesNotThrow(() => validateDefinition(bounded));
  assert.doesNotThrow(() =>
    validateExpanded(expandFlow(bounded, { input: 1 }).plan, [])
  );
  assert.throws(
    () => validateExpanded(expandFlow(bounded, { input: -1 }).plan, []),
    /timeoutMs/
  );
  const before = loadFlows(work).flows.length;
  assert.throws(() => saveFlow(work, 'bad-number', bounded.plan), /timeoutMs/);
  assert.equal(loadFlows(work).flows.length, before);
});

test('show distinguishes an unresolved template from a ready plan and run refuses invalid actual plans before browser execution', () => {
  const dir = join(work, '.octocode/octocode-chrome-devtools/flows');
  mkdirSync(dir, { recursive: true });
  const def = template();
  def.params.direction.pattern = '.+';
  writeFileSync(join(dir, `${def.name}.json`), JSON.stringify(def));
  const call = (action, params) =>
    spawnSync(
      process.execPath,
      [
        join(work, 'engine/flow-command.mjs'),
        action,
        def.name,
        ...(params ? ['--params', JSON.stringify(params)] : []),
      ],
      { cwd: work, encoding: 'utf8', timeout: 10000 }
    );
  const missing = call('show');
  assert.equal(missing.status, 0, missing.stderr);
  assert.equal(JSON.parse(missing.stdout).valid, false);
  assert.deepEqual(JSON.parse(missing.stdout).missing, ['direction']);
  const ready = call('show', { direction: 'back' });
  assert.equal(ready.status, 0, ready.stderr);
  assert.equal(JSON.parse(ready.stdout).valid, true);
  const bad = call('run', { direction: 'sideways' });
  assert.notEqual(bad.status, 0);
  assert.match(bad.stderr, /history needs direction/);
  assert.doesNotMatch(bad.stdout + bad.stderr, /CDP_RUNNER|BROWSER step=/);
});
