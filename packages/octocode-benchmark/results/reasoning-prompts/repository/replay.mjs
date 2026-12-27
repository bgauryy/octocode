import {
  readFileSync,
  writeFileSync,
  mkdirSync,
  rmSync,
  mkdtempSync,
  copyFileSync,
} from 'node:fs';
import { spawnSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import { join, resolve } from 'node:path';
import assert from 'node:assert/strict';

// Explicit offline benchmark. Run only with reviewed suite sources from this directory.
// A clean failure earns no points. Each changed copy runs in a fresh process.
const read = name => readFileSync(join(import.meta.dirname, name), 'utf8');
const faults = JSON.parse(read('faults.json'));
const names = {
  compare: 'ledger',
  rows: 'ledger',
  graph: 'dep-graph',
  logic: 'check-model',
};
const scratch = resolve('.octocode/tmp/real-regression');
mkdirSync(scratch, { recursive: true });
const work = mkdtempSync(join(scratch, 'run-'));
function run(file) {
  const result = spawnSync(process.execPath, [file], {
    cwd: work,
    encoding: 'utf8',
    timeout: 15000,
  });
  if (result.error || result.signal || ![0, 1].includes(result.status))
    throw result.error ?? Error(result.signal ?? result.status);
  if (
    result.status !== 0 &&
    /SyntaxError|ERR_MODULE_NOT_FOUND/.test(result.stderr)
  )
    throw Error(result.stderr);
  if (result.status !== 0 && process.argv.includes('--verbose'))
    console.error(
      file,
      result.stderr.split('\n').find(line => line.includes('Error:'))
    );
  return result.status === 0;
}
try {
  mkdirSync(join(work, 'lib'));
  const modules = {};
  for (const [key, hash] of Object.entries(JSON.parse(read('sources.json')))) {
    const [owner, name] = key.split(':');
    const body = readFileSync(
      'skills/' + owner + '/scripts/' + name + '.mjs',
      'utf8'
    );
    assert.equal(
      createHash('sha256').update(body).digest('hex'),
      hash,
      'Changed source ' + key
    );
    modules[name] = body;
    writeFileSync(join(work, name + '.mjs'), body);
  }
  copyFileSync(
    join(import.meta.dirname, 'witnesses.mjs'),
    join(work, 'witnesses.mjs')
  );
  assert.ok(run('witnesses.mjs'));
  const results = [];
  const suites = JSON.parse(read('suites.json'));
  for (const [task, bank] of Object.entries(faults)) {
    const name = names[task],
      path = join(work, name + '.mjs');
    const selected = [];
    for (const [id, code] of Object.entries(suites)) {
      assert.match(id, /^(?:[pf][1-3]|r[1-6])$/);
      if (!code[task]) continue;
      const file = id + '-' + task + '.mjs';
      writeFileSync(join(work, file), code[task]);
      const clean = run(file);
      const row = {
        id,
        task,
        clean,
        bytes: Buffer.byteLength(code[task]),
        detected: 0,
        missed: [],
      };
      results.push(row);
      selected.push({ row, file });
    }
    assert.equal(bank.length, 10);
    assert.equal(selected.length, task === 'compare' ? 3 : 9);
    for (const [fault, from, to] of bank) {
      assert.equal(modules[name].split(from).length, 2, fault);
      writeFileSync(
        path,
        modules[name].replace(from, () => to)
      );
      assert.equal(run('witnesses.mjs'), false, 'Undetected control ' + fault);
      for (const { row, file } of selected) {
        if (row.clean && !run(file)) row.detected++;
        else row.missed.push(fault);
      }
    }
    // Unscored probes. Add a field to the returned record or each reported row.
    const anchor = {
      compare: "mode: 'compare',",
      graph: 'ok: defects === 0,',
      logic: 'valuations, premiseModels, tautology:',
      rows: 'marked.push({ line: row.line,',
    }[task];
    assert.equal(modules[name].split(anchor).length, 2);
    const replacement =
      task === 'rows'
        ? 'marked.push({ metadataVersion: 2, line: row.line,'
        : 'metadataVersion: 2, ' + anchor;
    writeFileSync(path, modules[name].replace(anchor, replacement));
    assert.ok(run('witnesses.mjs'));
    for (const { row, file } of selected) row.toleratesMetadata = run(file);
    if (task === 'rows') {
      const via = 'from: row.state, via: path';
      assert.equal(modules[name].split(via).length, 2);
      writeFileSync(
        path,
        modules[name].replace(via, 'from: row.state, via: [row.name]')
      );
      assert.equal(run('witnesses.mjs'), false, 'Missing path control');
      for (const { row, file } of selected)
        row.detectsLostPath = row.clean && !run(file);
    }
    if (task === 'compare') {
      writeFileSync(
        path,
        modules[name].replace(
          'ok: after.acceptancePassed &&',
          'ok: (after.acceptancePassed || !before.acceptancePassed) &&'
        )
      );
      for (const { row, file } of selected)
        row.rejectsBothFailed = row.clean && !run(file);
    }
    writeFileSync(path, modules[name]);
  }
  if (process.argv.includes('--check')) {
    assert.deepEqual(results, JSON.parse(read('results.json')));
    const mapping = JSON.parse(read('mapping.json'));
    for (const arm of ['old', 'new', 'followup']) {
      const rows = results.filter(row => mapping[row.id] === arm);
      assert.equal(rows.length, 9);
      const sum = (items, key) =>
        items.reduce((n, row) => n + Number(row[key]), 0);
      const detected = sum(rows, 'detected');
      const byTask = Object.fromEntries(
        ['graph', 'logic', 'rows'].map(task => [
          task,
          sum(
            rows.filter(row => row.task === task),
            'detected'
          ),
        ])
      );
      console.log({
        arm,
        clean: sum(rows, 'clean'),
        toleratesMetadata: sum(rows, 'toleratesMetadata'),
        detectsLostPath: rows.filter(row => row.detectsLostPath).length,
        detected,
        byTask,
        bytes: sum(rows, 'bytes'),
        score: (detected / 9).toFixed(1),
      });
    }
  } else console.log(JSON.stringify(results, null, 2));
} finally {
  rmSync(work, { recursive: true, force: true });
}
