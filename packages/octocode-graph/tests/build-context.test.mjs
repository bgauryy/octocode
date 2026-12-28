import assert from 'node:assert/strict';
import test from 'node:test';
import { readFileSync, mkdirSync, symlinkSync } from 'node:fs';
import { join } from 'node:path';
import { gunzipSync } from 'node:zlib';
import { planBuild, selectedScopes } from '../src/runtime/build-plan.ts';
import { evidenceWriter } from '../src/runtime/section.ts';
import { stitchPhase } from '../src/runtime/pipeline.ts';
import { tempDir } from './test-tmp.mjs';

const files = [
  'package.json',
  'lib/package.json',
  'lib/a.ts',
  'app/package.json',
  'app/b.ts',
  'entry.ts',
];
test('package export boundaries never partition native binding context', () => {
  const plan = planBuild(files);
  assert.ok(
    plan.partitions.length > 1,
    'fixture must have real package boundaries'
  );
  assert.equal(plan.snapshots.length, 1);
  assert.equal(plan.snapshots[0].path, '.');
  assert.ok(!plan.snapshots[0].exclude?.length);
  assert.deepEqual(planBuild(files, { whole: true }).snapshots, plan.snapshots);
  assert.equal(planBuild(files, { whole: true }).partitions.length, 1);
});
test('evidence append acknowledges compressed persistence before the next page', async () => {
  const file = join(tempDir('evidence-pressure-'), 'rows.gz');
  const writer = evidenceWriter();
  const first = writer.append(file, 'first\n');
  assert.equal(typeof first?.then, 'function');
  await first;
  assert.equal(gunzipSync(readFileSync(file)).toString(), 'first\n');
  await writer.append(file, 'second\n');
  assert.equal(gunzipSync(readFileSync(file)).toString(), 'first\nsecond\n');
  await writer.flush();
});

test('a refined semantic scope explicitly discloses incomplete cross-partition binding', () => {
  const root = tempDir('binding-coverage-');
  const part = () => ({
    files: [],
    imports: [],
    symbols: [],
    calls: [],
    externals: [],
    insights: { health: {}, findings: {}, issues: [], cycles: { all: [] } },
  });
  const chunks = [
    { id: 'a', path: 'a', files: 1 },
    { id: 'b', path: 'b', files: 1 },
  ];
  const D = stitchPhase({
    root,
    chunks,
    datas: new Map(chunks.map(c => [c.id, part()])),
    files: [],
    emit() {},
    opts: {},
  });
  assert.equal(D.coverage.bindingScope, 'partitioned');
  assert.equal(D.coverage.isPartial, true);
  assert.ok(D.coverage.partialReasons.includes('bindingScopePartitioned'));
  const shared = stitchPhase({
    root,
    chunks: [{ id: 'root', path: '.', files: 2 }],
    partitions: chunks,
    datas: new Map([['root', part()]]),
    files: [],
    emit() {},
    opts: {},
  });
  assert.equal(shared.coverage.bindingScope, 'repository');
  assert.deepEqual(shared.exportPartitions, chunks);
});

test('snapshot and partition planning classify each source extension once', () => {
  for (const whole of [true, false]) {
    const seen = [];
    const extensions = { has(ext) { seen.push(ext); return ext === 'ts'; } };
    const plan = planBuild(files, { extensions, whole });
    assert.equal(seen.length, files.length);
    assert.equal(plan.snapshots[0].files, 3);
    assert.equal(plan.partitions.reduce((n, part) => n + part.files, 0), 3);
    assert.notEqual(plan.snapshots[0], plan.partitions[0]);
  }
});

test('the source budget counts only graph grammars and never silently truncates', () => {
  const options = {extensions:new Set(['ts']), maxFiles: 2};
  assert.throws(() => planBuild(files, options), /max-files/);
  const plan = planBuild(files.filter(f => f.includes('/')), {...options, scopes:['app','lib']});
  assert.deepEqual(plan.snapshots.map(c=>[c.path,c.files]), [['app',1],['lib',1]]);
});

test('scopes stay inside the root, deduplicate and reject overlapping or excluded directories', () => {
  const base = tempDir('selected-scopes-');
  const root = join(base,'repo');
  mkdirSync(join(root,'a','b'),{recursive:true});
  symlinkSync(base,join(root,'outside'),'dir');
  const select = (scopes,opts={}) => selectedScopes(root,{scopes,exclude:[],...opts});
  assert.deepEqual(select(['a/','./a']), ['a']);
  for (const scopes of [[],['.'],['a','a/b'],['..'],['outside'],[join(root,'a')]])
    assert.throws(()=>select(scopes));
  assert.throws(()=>select(['a/b'],{exclude:['a']}));
  assert.throws(()=>select(['a'],{whole:true}));
  assert.throws(()=>select(['a'],{maxFiles:0}));
});
