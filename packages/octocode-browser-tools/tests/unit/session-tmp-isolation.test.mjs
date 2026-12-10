// Per-session tmp folder isolation: each browser session gets its own dedicated
// `.octocode/octocode-browser-tools/tmp/sessions/<sessionKey>/` folder across concurrent ports,
// sequential sessions on the same port, measure-query `--latest`, query confinement, and pruning.
import test from 'node:test';
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import {
  existsSync,
  mkdirSync,
  mkdtempSync,
  readdirSync,
  rmSync,
  utimesSync,
  writeFileSync,
} from 'node:fs';
import { tmpdir } from 'node:os';
import { delimiter, join } from 'node:path';
import { freePort } from '../fixtures/free-port.mjs';
import { spawnPageServer } from '../fixtures/page-server.mjs';
import {
  clearSessionTmpState,
  ensureSessionTmpDir,
  sessionTmpDir,
  stateDirFor,
} from '../../dist/engine/session-registry.mjs';
import { createRunDir } from '../../dist/engine/cdp-runner-session.mjs';
import { pruneOldRunDirs } from '../../dist/engine/sandbox-staging.mjs';
import { measurePaths } from '../../dist/engine/cdp-checks/measure-artifacts.mjs';
import { toPointer } from '../../dist/engine/evidence-predicates.mjs';

const bin = join(import.meta.dirname, '../../bin/octocode-browser-tools.mjs');
const chromeCandidates = [
  '/Applications/Google Chrome.app',
  ...process.env.PATH.split(delimiter).flatMap(dir =>
    ['google-chrome', 'chromium', 'chrome'].map(name => join(dir, name))
  ),
];
const skip = !chromeCandidates.some(existsSync) && 'no Chrome installed';

test('sessionTmpDir isolates concurrent ports, reuses live sessions, mints fresh folders after cleanup, and integrates with measurePaths and pruneOldRunDirs', () => {
  const cwd = mkdtempSync(join(tmpdir(), 'octo-session-tmp-unit-'));
  try {
    const octoDir = join(cwd, '.octocode');
    const a1 = ensureSessionTmpDir(cwd, '9222', { fresh: true });
    const b1 = ensureSessionTmpDir(cwd, '9223', { fresh: true });
    assert.match(
      a1.relDir,
      /^\.octocode\/octocode-browser-tools\/tmp\/sessions\/s-9222-[0-9a-f]{8}$/
    );
    assert.match(
      b1.relDir,
      /^\.octocode\/octocode-browser-tools\/tmp\/sessions\/s-9223-[0-9a-f]{8}$/
    );
    assert.notEqual(a1.dir, b1.dir);

    const aReused = ensureSessionTmpDir(cwd, '9222', { fresh: false });
    assert.equal(aReused.sessionKey, a1.sessionKey);
    assert.equal(sessionTmpDir(octoDir, '9222'), a1.dir);

    const runA = createRunDir(octoDir, '9222');
    const runB = createRunDir(octoDir, '9223');
    assert.ok(runA.startsWith(`${a1.dir}/`));
    assert.ok(runB.startsWith(`${b1.dir}/`));

    writeFileSync(
      join(runB, 'performance-measure.json'),
      JSON.stringify({ lcp: 120 })
    );
    const tmpRoot = join(octoDir, 'octocode-browser-tools', 'tmp');
    const discovered = measurePaths({ latest: true, under: tmpRoot });
    assert.equal(discovered.dir, runB);

    clearSessionTmpState(stateDirFor(cwd), '9222');
    const a2 = ensureSessionTmpDir(cwd, '9222', { fresh: true });
    assert.notEqual(a2.sessionKey, a1.sessionKey);
    assert.ok(
      existsSync(runA),
      'prior session artifacts remain readable until pruned'
    );

    const oldDate = new Date(Date.now() - 5 * 24 * 60 * 60 * 1000);
    const flowCatalog = join(tmpRoot, 'flow-catalog');
    const oldCatalog = join(flowCatalog, 'old-catalog.json');
    mkdirSync(flowCatalog, { recursive: true });
    writeFileSync(oldCatalog, '{}');
    utimesSync(oldCatalog, oldDate, oldDate);

    const apiResponses = join(tmpRoot, 'api-responses');
    const oldApi = join(apiResponses, 'old-resp.json');
    mkdirSync(apiResponses, { recursive: true });
    writeFileSync(oldApi, '{}');
    utimesSync(oldApi, oldDate, oldDate);

    const redactedHar = join(tmpRoot, 'redacted-har');
    const oldHar = join(redactedHar, 'old.har');
    mkdirSync(redactedHar, { recursive: true });
    writeFileSync(oldHar, '{}');
    utimesSync(oldHar, oldDate, oldDate);

    const oldScreencast = join(a1.dir, 'screencasts', 'clip-1');
    mkdirSync(oldScreencast, { recursive: true });
    writeFileSync(join(oldScreencast, 'frame.png'), 'x');
    utimesSync(join(oldScreencast, 'frame.png'), oldDate, oldDate);
    utimesSync(oldScreencast, oldDate, oldDate);
    utimesSync(join(a1.dir, 'screencasts'), oldDate, oldDate);

    utimesSync(runA, oldDate, oldDate);
    utimesSync(a1.dir, oldDate, oldDate);
    const removed = pruneOldRunDirs(tmpRoot, Date.now(), runB);
    assert.ok(removed.includes(runA));
    assert.ok(removed.includes(oldCatalog), 'expired flow-catalog pruned');
    assert.ok(removed.includes(oldApi), 'expired api-responses pruned');
    assert.ok(removed.includes(oldHar), 'expired redacted-har pruned');
    assert.ok(
      removed.includes(oldScreencast),
      'expired session screencast pruned'
    );
    assert.equal(
      existsSync(a1.dir),
      false,
      'empty expired session dir removed'
    );
    assert.equal(existsSync(runB), true, 'fresh session run dir preserved');
    assert.deepEqual(readdirSync(octoDir), ['octocode-browser-tools']);
  } finally {
    rmSync(cwd, { recursive: true, force: true });
  }
});

test(
  'concurrent and sequential real Chrome sessions isolate all artifacts inside their own sessionTmpDir and stay queryable after cleanup',
  { skip, timeout: 240000 },
  async () => {
    const cwd = mkdtempSync(join(tmpdir(), 'octo-session-tmp-chrome-'));
    mkdirSync(cwd, { recursive: true });
    const web = spawnPageServer(
      '<!doctype html><title>SessionTmp</title><main><h1>Isolated Session</h1><button>Go</button></main>'
    );
    const webPort = await new Promise(resolve =>
      web.stdout.once('data', chunk => resolve(Number(chunk)))
    );
    const portA = await freePort();
    const portB = await freePort();
    const url = `http://127.0.0.1:${webPort}/`;
    const cli = (command, input, name = 'in.json') => {
      writeFileSync(join(cwd, name), JSON.stringify(input));
      const r = spawnSync(
        process.execPath,
        [bin, '/cli', command, '--input', name, '--json'],
        { cwd, encoding: 'utf8' }
      );
      const parsed = JSON.parse(r.stdout || r.stderr);
      return {
        ...(parsed.structuredContent ?? parsed),
        raw: r.stdout + r.stderr,
      };
    };
    try {
      const openA1 = cli(
        'open',
        { port: portA, headless: true, url },
        'oa1.json'
      );
      const openB1 = cli(
        'open',
        { port: portB, headless: true, url },
        'ob1.json'
      );
      assert.equal(openA1.ok, true, openA1.raw);
      assert.equal(openB1.ok, true, openB1.raw);

      const dirA1 = openA1.data.sessionTmpDir;
      const dirB1 = openB1.data.sessionTmpDir;
      assert.match(
        dirA1,
        new RegExp(
          `^\\.octocode/octocode-browser-tools/tmp/sessions/s-${portA}-[0-9a-f]{8}$`
        )
      );
      assert.match(
        dirB1,
        new RegExp(
          `^\\.octocode/octocode-browser-tools/tmp/sessions/s-${portB}-[0-9a-f]{8}$`
        )
      );
      assert.notEqual(dirA1, dirB1);

      const snapA1 = cli(
        'check',
        { recipe: 'page-snapshot', connection: { port: portA } },
        'sa1.json'
      );
      const shotB1 = cli(
        'check',
        { recipe: 'page-screenshot', connection: { port: portB } },
        'sb1.json'
      );
      assert.equal(snapA1.ok, true, snapA1.raw);
      assert.equal(shotB1.ok, true, shotB1.raw);

      assert.ok(
        snapA1.files.length > 0 &&
          snapA1.files.every(f => f.startsWith(`${dirA1}/`)),
        `Session A1 files must live under ${dirA1}: ${JSON.stringify(snapA1.files)}`
      );
      assert.ok(
        shotB1.files.length > 0 &&
          shotB1.files.every(f => f.startsWith(`${dirB1}/`)),
        `Session B1 files must live under ${dirB1}: ${JSON.stringify(shotB1.files)}`
      );

      assert.equal(cli('cleanup', { port: portA }, 'ca1.json').ok, true);
      const openA2 = cli(
        'open',
        { port: portA, headless: true, url },
        'oa2.json'
      );
      assert.equal(openA2.ok, true, openA2.raw);
      const dirA2 = openA2.data.sessionTmpDir;
      assert.notEqual(
        dirA2,
        dirA1,
        'sequential session on same port gets a fresh tmp folder'
      );

      const snapA2 = cli(
        'check',
        { recipe: 'page-snapshot', connection: { port: portA } },
        'sa2.json'
      );
      assert.equal(snapA2.ok, true, snapA2.raw);
      assert.ok(snapA2.files.every(f => f.startsWith(`${dirA2}/`)));

      const queriedOld = cli(
        'query',
        { file: snapA1.files[0], pointer: '/title' },
        'qa1.json'
      );
      assert.equal(queriedOld.ok, true, queriedOld.raw);

      // Interview-uncovered UX regressions:
      // 1) query auto-detects .txt, .csv, and .jsonl/.ndjson without explicit format
      const nodesTxt = snapA1.files.find(f => f.endsWith('page-nodes.txt'));
      assert.ok(nodesTxt);
      const autoTxt = cli('query', { file: nodesTxt }, 'qtxt.json');
      assert.equal(autoTxt.ok, true, autoTxt.raw);
      assert.equal(autoTxt.data.format, 'text');

      const csvRel = `${dirA2}/sample.csv`;
      writeFileSync(join(cwd, csvRel), 'sku,status\nSKU-1,OK\n');
      const autoCsv = cli('query', { file: csvRel }, 'qcsv.json');
      assert.equal(autoCsv.ok, true, autoCsv.raw);
      assert.equal(autoCsv.data.format, 'text');

      const ndjsonRel = `${dirA2}/events.ndjson`;
      writeFileSync(
        join(cwd, ndjsonRel),
        `${JSON.stringify({ seq: 1, url: 'https://example.test/a' })}\n`
      );
      const autoNdjson = cli('query', { file: ndjsonRel }, 'qnd.json');
      assert.equal(autoNdjson.ok, true, autoNdjson.raw);
      assert.equal(autoNdjson.data.rows.length, 1);

      // 2) bare-slash relative pointer in select/where fails loudly instead of returning null
      assert.throws(
        () => toPointer('request/url'),
        /JSON pointer must start with \//
      );
      assert.equal(toPointer('/request/url'), '/request/url');
      assert.equal(toPointer('request.url'), '/request/url');

      // 3) block-urls-persist & screencast-start emit no false warnings, and Shadow DOM click has no NO_VISIBLE_EFFECT
      const blockRes = cli(
        'flow',
        {
          action: 'run',
          name: 'block-urls-persist',
          params: { url: 'http://127.0.0.1/*.ads', acknowledge: true },
          connection: { port: portA },
        },
        'blk.json'
      );
      assert.equal(blockRes.ok, true, blockRes.raw);
      assert.ok(
        !blockRes.raw.includes('applies only to this connection'),
        `block-urls-persist must not emit connection-only note: ${blockRes.raw}`
      );

      const shadowMut = cli(
        'run',
        {
          connection: { port: portA },
          plan: {
            steps: [
              {
                op: 'evaluate',
                expression:
                  "const h=document.createElement('div');h.id='sh';document.body.appendChild(h);const sr=h.attachShadow({mode:'open'});sr.innerHTML='<button id=\"sb\" onclick=\"this.getRootNode().getElementById(\\'so\\').textContent=\\'DONE\\'\">TapShadow</button><span id=\"so\">IDLE</span>';true",
              },
              { op: 'act', action: 'click', role: 'button', name: 'TapShadow' },
            ],
          },
        },
        'shmut.json'
      );
      assert.equal(shadowMut.ok, true, shadowMut.raw);
      assert.ok(
        !shadowMut.raw.includes('NO_VISIBLE_EFFECT'),
        `Shadow DOM text mutation must not raise NO_VISIBLE_EFFECT: ${shadowMut.raw}`
      );

      assert.deepEqual(readdirSync(join(cwd, '.octocode')), [
        'octocode-browser-tools',
      ]);
    } finally {
      cli('cleanup', { port: portA }, 'cleanA.json');
      cli('cleanup', { port: portB }, 'cleanB.json');
      web.kill();
      rmSync(cwd, { recursive: true, force: true });
    }
  }
);
