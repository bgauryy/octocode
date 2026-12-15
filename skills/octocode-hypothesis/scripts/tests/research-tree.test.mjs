import { test } from 'node:test';
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { DIRECTIONS, SURFACES, coverage, planTree } from '../research-tree.mjs';

const script = fileURLToPath(new URL('../research-tree.mjs', import.meta.url));
const claim = (id, question, extra = {}) => ({
  id, question, kind: 'fact', claim: `claim ${id}`, rival: `rival ${id}`, refutedBy: `refuter ${id}`, at: `plan:${id}`,
  queries: [{ direction: 'supports', surface: 'web', text: `for ${id}` }, { direction: 'refutes', surface: 'github', text: `against ${id}` }],
  ...extra,
});
const ledgerRow = (decides, direction, status = 'verified', extra = {}) => ({ decides, direction, url: `https://s.test/${decides}/${direction}/${status}`, claimStatus: 'supported', verification: { status }, ...extra });

function run(files, args) {
  const dir = mkdtempSync(join(tmpdir(), 'research-tree-'));
  try {
    const paths = Object.fromEntries(Object.entries(files).map(([name, rows]) => {
      const path = join(dir, name);
      writeFileSync(path, rows.map((r) => (typeof r === 'string' ? r : JSON.stringify(r))).join('\n'));
      return [name, path];
    }));
    const r = spawnSync(process.execPath, [script, ...args.map((a) => paths[a] || a)], { encoding: 'utf8' });
    return { status: r.status, json: JSON.parse(r.stdout) };
  } finally { rmSync(dir, { recursive: true, force: true }); }
}

test('the plan groups claims by sub-question and by worker, with each worker\'s surfaces', () => {
  const plan = [claim('C1', 'Q latency', { worker: 'W1' }), claim('C2', 'Q latency', { worker: 'W2' }), claim('C3', 'Q cost')];
  const tree = planTree(plan);
  assert.equal(tree.claims, plan.length);
  assert.deepEqual(tree.questions.map((q) => [q.question, q.claims]), [['Q latency', ['C1', 'C2']], ['Q cost', ['C3']]]);
  assert.deepEqual(tree.workers.map((w) => w.worker), ['W1', 'W2', 'unassigned']);
  assert.deepEqual(tree.workers[0].surfaces, ['web', 'github']);
  assert.equal(tree.workers.reduce((n, w) => n + w.claims.length, 0), plan.length, 'every claim has exactly one worker');
});

test('coverage counts only verified rows, names each claim\'s state, and lists what to deepen', () => {
  const plan = [claim('C1', 'Q'), claim('C2', 'Q'), claim('C3', 'Q'), claim('C4', 'Q')];
  const rows = [
    ledgerRow('C1', 'supports'), ledgerRow('C1', 'refutes', 'verified-manual'),
    ledgerRow('C2', 'supports'), ledgerRow('C2', 'refutes', 'quote-not-found'),
    ledgerRow('C3', 'refutes', 'verified', { claimStatus: 'contradicted' }), ledgerRow('C3', 'refutes', 'verified', { url: 'https://s.test/other', claimStatus: 'contradicted' }),
    ledgerRow('C9', 'supports'),
  ];
  const r = coverage(plan, rows);
  const byId = Object.fromEntries(r.coverage.map((c) => [c.id, c]));
  assert.equal(byId.C1.sourceCoverage, 'bothSides');
  assert.equal(byId.C2.sourceCoverage, 'supportOnly', 'an unverified refuting row does not count');
  assert.equal(byId.C2.unverified, 1);
  assert.equal(byId.C3.sourceCoverage, 'refuteOnly');
  assert.equal(byId.C3.sources, 2);
  assert.equal(byId.C4.sourceCoverage, 'none');
  assert.deepEqual(r.deepen.map((d) => d.id), ['C2', 'C4'], 'a settled counterexample needs no fabricated supporting source');
  assert.equal(Object.values(r.sourceCoverageCounts).reduce((a, b) => a + b, 0), plan.length);
  assert.deepEqual(r.unplanned, [{ decides: 'C9', rows: 1 }]);
  assert.deepEqual(r.conflicting, [], 'one status per claim');
  const mixed = coverage([claim('C1', 'Q')], [ledgerRow('C1', 'supports'), ledgerRow('C1', 'refutes', 'verified', { claimStatus: 'unresolved' })]);
  assert.deepEqual(mixed.conflicting, [{ id: 'C1', claimStatus: ['supported', 'unresolved'] }]);
  assert.deepEqual(mixed.deepen.map((d) => d.id), ['C1'], 'both sides do not settle conflicting verdicts');
  for (const claimStatus of ['unresolved', undefined, 'unsupported-status']) {
    const unresolved = coverage([claim('C1', 'Q')], [ledgerRow('C1', 'supports', 'verified', { claimStatus }), ledgerRow('C1', 'refutes', 'verified', { claimStatus })]);
    assert.deepEqual(unresolved.deepen.map((d) => d.id), ['C1'], `both sides must retain verdict ${claimStatus}`);
  }
});

test('a claim without a rival, a refuting observation or both query directions is refused with its line', () => {
  const ok = claim('C1', 'Q');
  const cases = [
    [{ ...ok, kind: undefined }, /"kind" must be one of/],
    [{ ...ok, rival: '' }, /"rival" must be a non-empty string/],
    [{ ...ok, refutedBy: undefined }, /"refutedBy" must be a non-empty string/],
    [{ ...ok, queries: ok.queries.filter((q) => q.direction === 'supports') }, /has no "refutes" query; plan both directions/],
    [{ ...ok, queries: [{ ...ok.queries[0], surface: 'blogs' }, ok.queries[1]] }, new RegExp(`surface must be one of ${SURFACES.join(', ')}`)],
    [{ ...ok, queries: [{ ...ok.queries[0], direction: 'maybe' }, ok.queries[1]] }, new RegExp(`direction must be one of ${DIRECTIONS.join(', ')}`)],
  ];
  for (const [row, pattern] of cases) {
    const { at, ...clean } = row;
    const bad = run({ 'plan.jsonl': [clean] }, ['--plan', 'plan.jsonl']);
    assert.equal(bad.status, 2, JSON.stringify(bad.json));
    assert.equal(bad.json.error.code, 'invalidPlan');
    assert.match(bad.json.error.message, /plan\.jsonl:1:/);
    assert.match(bad.json.error.message, pattern);
  }
  const { at, ...clean } = ok;
  const dup = run({ 'plan.jsonl': [clean, clean] }, ['--plan', 'plan.jsonl']);
  assert.match(dup.json.error.message, /plan\.jsonl:2: id C1 repeats/);
});

test('the CLI joins several verified ledgers to the plan; an empty plan fails', () => {
  const { at, ...c1 } = claim('C1', 'Q', { worker: 'W1' });
  const r = run({ 'plan.jsonl': [c1], 'a.jsonl': [ledgerRow('C1', 'supports')], 'b.jsonl': ['', ledgerRow('C1', 'refutes')] },
    ['--plan', 'plan.jsonl', '--verified', 'a.jsonl', '--verified', 'b.jsonl']);
  assert.equal(r.status, 0, JSON.stringify(r.json));
  assert.equal(r.json.coverage[0].sourceCoverage, 'bothSides');
  assert.deepEqual(r.json.deepen, []);
  const planOnly = run({ 'plan.jsonl': [c1] }, ['--plan', 'plan.jsonl']);
  assert.equal(planOnly.json.coverage[0].sourceCoverage, 'none', 'planning already identifies the next evidence gap');
  const empty = run({ 'plan.jsonl': [''] }, ['--plan', 'plan.jsonl']);
  assert.equal(empty.status, 1);
  assert.equal(empty.json.error.code, 'noClaims');
  const missing = run({}, ['--verified', 'x.jsonl']);
  assert.equal(missing.status, 2);
});

const hypothesis = (extra = {}) => claim('H1', 'Does contention explain latency?', {
  kind: 'hypothesis',
  protocol: {
    version: 1, method: 'poc', test: 'node fixture.mjs --compare',
    predictions: { hypothesis: 'The benefit grows with measured contention', rival: 'The benefit tracks host pressure instead of contention' },
    assumptions: ['Equivalent queue semantics and comparable offered load'],
    controls: { positive: { check: 'Known contention is detectable' }, negative: { check: 'Low-contention load produces no lock-wait signal' }, fidelity: { check: 'The variant removes the measured contention path' } },
    measures: 'p99 and lock-wait distributions at the workload levels named by the decision',
    analysis: 'Counterbalance run order; estimate uncertainty from independent runs',
    stoppingRule: 'Finish the predeclared precision plan, or stop for invalid controls',
    outcomes: { supports: 'Benefit clears the decision margin with the predicted lock-wait change', refutes: 'The valid interval excludes the claimed benefit', inconclusive: 'The interval crosses the decision margin', invalid: 'Control or correctness check fails' },
  },
  ...extra,
});

test('hypothesis plans require discriminating predictions, controls and all outcome rules', () => {
  const ok = hypothesis();
  assert.equal(planTree([ok]).protocols[0].method, 'poc');
  for (const [field, value] of [['protocol', undefined], ['protocol', { ...ok.protocol, controls: undefined }], ['protocol', { ...ok.protocol, stoppingRule: '' }], ['protocol', { ...ok.protocol, predictions: { hypothesis: 'same prediction', rival: ' SAME   prediction ' } }], ['protocol', { ...ok.protocol, outcomes: { ...ok.protocol.outcomes, inconclusive: '' } }]]) {
    assert.throws(() => planTree([{ ...ok, [field]: value }]), /plan:H1:/);
  }
  const noQuery = { ...ok, queries: [] };
  assert.equal(planTree([noQuery]).claims, 1, 'a local POC need not invent web queries');
  assert.throws(() => planTree([claim('F1', 'Q', { protocol: ok.protocol })]), /hypothesis/, 'a fact cannot hide an experiment protocol');
});

test('protocol changes require a preserved earlier plan, a new version and an amendment', () => {
  const before = hypothesis();
  const changed = hypothesis({ protocol: { ...before.protocol, stoppingRule: 'A revised precision design' } });
  assert.throws(() => planTree([changed], [before]), /version/);
  const revised = { ...changed, protocol: { ...changed.protocol, version: before.protocol.version + 1, amendment: 'The pilot revealed wider run-to-run variation; use fresh confirmatory runs' } };
  assert.equal(planTree([revised], [before]).protocols[0].version, revised.protocol.version);
  assert.throws(() => planTree([revised]), /previous-plan/);
  assert.throws(() => planTree([{ ...revised, protocol: { ...revised.protocol, amendment: '' } }], [before]), /amendment/);
  assert.equal(planTree([before], [before]).claims, 1, 'an unchanged protocol resumes without a revision');
});

test('POC results bind to the protocol, require an artifact and cannot pass failed controls', () => {
  const dir = mkdtempSync(join(tmpdir(), 'protocol-result-'));
  try {
    const before = hypothesis({ baseDir: dir });
    const digest = planTree([before]).protocols[0].digest;
    const result = { protocolDigest: digest, status: 'valid', claimStatus: 'supported', observed: 'The recorded interval clears the margin and lock wait falls as predicted', evidence: 'observations.json', controls: { positive: 'pass', negative: 'pass', fidelity: 'pass' } };
    assert.throws(() => planTree([{ ...before, result }], [before]), /evidence/);
    writeFileSync(join(dir, result.evidence), JSON.stringify({ observation: 'Fixture evidence for exercising the recorder, not a real latency result' }));
    assert.equal(planTree([{ ...before, result }], [before]).protocols[0].status, 'valid');
    assert.throws(() => planTree([{ ...before, result }]), /previous-plan/);
    assert.equal(coverage([before], [ledgerRow('H1', 'supports'), ledgerRow('H1', 'refutes')]).deepen[0].action, 'runPOC', 'quotes cannot substitute for an unrun local check');
    assert.deepEqual(coverage([{ ...before, result }], []).deepen, [], 'execution evidence need not be fabricated as a web quotation');
    assert.equal(coverage([{ ...before, result }], []).coverage[0].action, null, 'a settled claim has no queued next action');
    assert.equal(coverage([{ ...before, result }], []).coverage[0].sourceCoverage, 'none', 'no source quotes is independent of a supported execution verdict');
    assert.equal('state' in coverage([{ ...before, result }], []).coverage[0], false, 'source coverage must not appear to be the claim state');
    assert.throws(() => planTree([{ ...before, result: { ...result, controls: { ...result.controls, negative: 'fail' } } }], [before]), /invalid/);
    assert.throws(() => planTree([{ ...before, result: { ...result, status: 'inconclusive' } }], [before]), /unresolved/);
    const inconclusive = { ...before, result: { ...result, status: 'inconclusive', claimStatus: 'unresolved' } };
    assert.equal(coverage([inconclusive], []).deepen[0].action, 'refinePOC');
    const invalid = { ...before, result: { ...result, status: 'invalid', claimStatus: 'unresolved', controls: { ...result.controls, negative: 'fail' } } };
    assert.equal(coverage([invalid], []).deepen[0].action, 'repairPOC');
    assert.throws(() => planTree([{ ...before, protocol: { ...before.protocol, measures: 'Different outcome' }, result }], [before]), /digest/);
  } finally { rmSync(dir, { recursive: true, force: true }); }
});

test('the CLI validates a POC against its pre-run snapshot and resolves artifacts beside the plan', () => {
  const before = hypothesis({ queries: [] });
  const initial = run({ 'before.jsonl': [before] }, ['--plan', 'before.jsonl']);
  assert.equal(initial.status, 0);
  assert.equal(initial.json.deepen[0].action, 'runPOC');
  const result = { protocolDigest: initial.json.protocols[0].digest, status: 'valid', claimStatus: 'supported', observed: 'Recorded controls and effect meet the planned rule', evidence: 'observations.json', controls: { positive: 'pass', negative: 'pass', fidelity: 'pass' } };
  const files = { 'before.jsonl': [before], 'after.jsonl': [{ ...before, result }], 'observations.json': [{ fixture: 'Synthetic result used only to exercise the record validator' }] };
  const after = run(files, ['--plan', 'after.jsonl', '--previous-plan', 'before.jsonl']);
  assert.equal(after.status, 0, JSON.stringify(after.json));
  assert.deepEqual(after.json.deepen, []);
  const missingSnapshot = run(files, ['--plan', 'after.jsonl']);
  assert.equal(missingSnapshot.status, 2);
  assert.match(missingSnapshot.json.error.message, /after\.jsonl:1:.*previous-plan/);
  const rewritten = { ...before, protocol: { ...before.protocol, version: before.protocol.version + 1, amendment: 'New precision design', analysis: 'Changed after the first run' } };
  const digest = planTree([rewritten], [before]).protocols[0].digest;
  const bad = run({ ...files, 'after.jsonl': [{ ...rewritten, result: { ...result, protocolDigest: digest } }] }, ['--plan', 'after.jsonl', '--previous-plan', 'before.jsonl']);
  assert.equal(bad.status, 2);
  assert.match(bad.json.error.message, /matching pre-run protocol snapshot/);
});

test('protocol identity ignores object key order and source checks can declare inapplicable controls', () => {
  const before = hypothesis();
  const reordered = { ...before, protocol: Object.fromEntries(Object.entries(before.protocol).reverse()) };
  assert.equal(planTree([before]).protocols[0].digest, planTree([reordered], [before]).protocols[0].digest);
  const source = { ...before, protocol: { ...before.protocol, method: 'source', assumptions: [], controls: Object.fromEntries(['positive', 'negative', 'fidelity'].map((role) => [role, { notApplicable: `The ${role} experimental control does not apply to this source-only check` }])) } };
  assert.equal(planTree([source]).protocols[0].status, 'notApplicable');
  assert.throws(() => planTree([{ ...source, queries: [] }]), /supports/);
});

test('route preview batches literal API queries by worker and surface while preserving claim directions', () => {
  const shared = { surface: 'papers', text: '--help', direction: 'supports' };
  const other = { surface: 'github', text: 'private symbol', direction: 'refutes' };
  const a = claim('A', 'Q', { worker: 'one', queries: [shared, other, shared] });
  const b = claim('B', 'Q', { worker: 'one', queries: [
    { ...shared, direction: 'refutes' }, { ...shared, surface: 'web' }, { ...shared, surface: 'news' },
  ] });
  const c = claim('C', 'Q', { queries: [shared, other] });
  const files = { 'plan.jsonl': [a, b, c, hypothesis({ queries: [] })] };
  const plain = run(files, ['--plan', 'plan.jsonl']);
  assert.equal(plain.status, 0);
  assert.equal(plain.json.routes, undefined);
  const preview = run(files, ['--plan', 'plan.jsonl', '--routes']);
  assert.equal(preview.status, 0, JSON.stringify(preview.json));
  const routes = preview.json.routes;
  assert.equal(routes.length, 6);
  assert.deepEqual(routes[0].queries, [{ text: shared.text, uses: [
    { id: a.id, direction: 'supports' }, { id: b.id, direction: 'refutes' },
  ] }]);
  assert.deepEqual(routes.filter(r => r.surface === 'papers').map(r => r.worker), ['one', 'unassigned']);
  for (const route of routes) {
    if (route.surface === 'github') {
      assert.equal(route.searchArgs, undefined);
      assert.equal(route.queries[0].text, other.text);
    } else {
      assert.deepEqual(route.searchArgs, ['--kind', route.surface, '--query', shared.text]);
    }
  }
  assert.deepEqual(preview.json.coverage, plain.json.coverage);
  assert.deepEqual(preview.json.protocols, plain.json.protocols);
});
