// User workflows on real headless Chrome: top-level downloadedFiles, save-storage-state round trip,
// clipboard-write/read, web-vitals-a11y and typed playbooks. Skipped without Chrome.
import test from 'node:test';
import assert from 'node:assert/strict';
import {
  existsSync,
  mkdirSync,
  mkdtempSync,
  readFileSync,
  rmSync,
  statSync,
} from 'node:fs';
import { createServer } from 'node:http';
import { tmpdir } from 'node:os';
import { delimiter, isAbsolute, join } from 'node:path';
import { chrome, closeChrome } from '../../dist/runtime.js';
import { freePort } from '../fixtures/free-port.mjs';

const candidates = [
  '/Applications/Google Chrome.app',
  ...(process.env.PATH ?? '')
    .split(delimiter)
    .flatMap(dir =>
      ['google-chrome', 'chromium', 'chrome'].map(name => join(dir, name))
    ),
];
const skip = !candidates.some(existsSync) && 'no Chrome installed';
const json = value => JSON.parse(JSON.stringify(value));
const SECRET = 'SESSION_SECRET_VALUE_7731';

test(
  'user workflows: downloads, storage-state round trip, clipboard, vitals, playbooks',
  { skip, timeout: 280000 },
  async () => {
    const root = mkdtempSync(join(tmpdir(), 'octo-user-flows-'));
    const work = join(root, 'workspace');
    mkdirSync(work, { recursive: true });
    const prevCwd = process.cwd();
    process.chdir(work);
    const server = createServer((req, res) => {
      if (req.url === '/') {
        res.setHeader('set-cookie', [`sid=${SECRET}; Path=/; HttpOnly`]);
        res.setHeader('content-type', 'text/html');
        return res.end(
          '<!doctype html><title>home</title><script>localStorage.setItem("theme","dark")</script><p>home</p>'
        );
      }
      if (req.url.startsWith('/whoami')) {
        res.setHeader('content-type', 'text/plain');
        return res.end(`cookie=${req.headers.cookie ?? ''}`);
      }
      if (req.url === '/invoice.csv') {
        res.setHeader('content-type', 'text/csv');
        res.setHeader(
          'content-disposition',
          'attachment; filename="invoice.csv"'
        );
        return res.end('id,total\n1,42\n');
      }
      if (req.url === '/dl') {
        res.setHeader('content-type', 'text/html');
        return res.end(
          '<!doctype html><title>dl</title><a id=dl href="/invoice.csv">Export</a>'
        );
      }
      if (req.url === '/audit') {
        res.setHeader('content-type', 'text/html');
        return res.end(
          '<!doctype html><title>audit</title><h1>Audit</h1><img src="data:image/gif;base64,R0lGODlhAQABAAAAACw="><label>Named <input name=ok></label><input name=lonely><button></button>'
        );
      }
      res.statusCode = 404;
      return res.end();
    });
    await new Promise(r => server.listen(0, '127.0.0.1', r));
    const origin = `http://127.0.0.1:${server.address().port}`;
    const port = await freePort();
    const port2 = await freePort();
    try {
      assert.equal(
        (await chrome.open({ port, headless: true, url: `${origin}/` })).ok,
        true
      );

      // 1. Downloads surface as top-level downloadedFiles.
      const dl = json(
        await chrome.run({
          connection: { port },
          plan: {
            observe: { downloads: true },
            steps: [
              { op: 'goto', url: `${origin}/dl`, after: { selector: '#dl' } },
              { op: 'act', action: 'click', selector: '#dl' },
            ],
          },
        })
      );
      assert.equal(dl.ok, true, JSON.stringify(dl));
      assert.equal(
        dl.downloadedFiles?.length,
        1,
        JSON.stringify(dl) +
          dl.files
            .filter(f => f.endsWith('downloads-index.json'))
            .map(f => readFileSync(f, 'utf8'))
      );
      const [download] = dl.downloadedFiles;
      assert.equal(download.suggestedFilename, 'invoice.csv');
      assert.ok(download.bytes > 0);
      assert.ok(!isAbsolute(download.file), download.file);
      assert.match(readFileSync(download.file, 'utf8'), /1,42/);
      assert.deepEqual(dl.flow.downloadedFiles, dl.downloadedFiles);

      // 2. save-storage-state -> a second Chrome restores the HttpOnly cookie and localStorage.
      assert.equal(
        (
          await chrome.run({
            connection: { port },
            plan: { steps: [{ op: 'goto', url: `${origin}/` }] },
          })
        ).ok,
        true
      );
      const saved = json(
        await chrome.flow({
          action: 'run',
          name: 'save-storage-state',
          params: { acknowledge: true },
          connection: { port },
        })
      );
      assert.equal(saved.ok, true, JSON.stringify(saved));
      assert.ok(
        !JSON.stringify(saved).includes(SECRET),
        'cookie value must not appear in the reply'
      );
      const stateFile = (saved.files ?? []).find(f =>
        f.endsWith('/saved/storage-state.json')
      );
      assert.ok(stateFile, JSON.stringify(saved.files));
      assert.equal(statSync(stateFile).mode & 0o777, 0o600);
      const state = JSON.parse(readFileSync(stateFile, 'utf8'));
      assert.ok(
        state.cookies.some(c => c.name === 'sid' && c.value === SECRET)
      );
      const lsFile = (saved.files ?? []).find(f =>
        f.endsWith('/saved/local-storage-state.json')
      );
      assert.ok(lsFile);
      assert.ok(
        JSON.parse(readFileSync(lsFile, 'utf8')).origins[0].localStorage.some(
          i => i.name === 'theme' && i.value === 'dark'
        )
      );
      try {
        const opened = await chrome.open({
          port: port2,
          headless: true,
          url: `${origin}/whoami`,
          cookies: {
            domains: ['127.0.0.1'],
            from: { storageState: stateFile },
          },
          acknowledge: true,
        });
        assert.equal(opened.ok, true, JSON.stringify(opened));
        const who = json(
          await chrome.run({
            connection: { port: port2 },
            plan: {
              steps: [
                { op: 'goto', url: `${origin}/whoami` },
                { op: 'evaluate', expression: 'document.body.innerText' },
              ],
            },
          })
        );
        assert.match(JSON.stringify(who), new RegExp(`sid=${SECRET}`));
      } finally {
        await chrome.cleanup({ port: port2 }).catch(() => {});
      }

      // 3. Clipboard round trip (text with quotes and script syntax).
      const text = 'he said "hi"\n`${1+1}` \'x\'';
      const written = json(
        await chrome.flow({
          action: 'run',
          name: 'clipboard-write',
          params: { text, origin, acknowledge: true },
          connection: { port },
        })
      );
      assert.equal(written.ok, true, JSON.stringify(written));
      const writeFile = (written.files ?? []).find(f =>
        f.endsWith('clipboard-write.json')
      );
      assert.equal(
        JSON.parse(readFileSync(writeFile, 'utf8')).result.value.writtenChars,
        text.length
      );
      const read = json(
        await chrome.flow({
          action: 'run',
          name: 'clipboard-read',
          params: { origin, acknowledge: true },
          connection: { port },
        })
      );
      assert.equal(read.ok, true, JSON.stringify(read));
      assert.ok(
        JSON.stringify(read).includes(JSON.stringify(text).slice(1, -1))
      );

      // 4. web-vitals-a11y
      const audit = json(
        await chrome.flow({
          action: 'run',
          name: 'web-vitals-a11y',
          params: { url: `${origin}/audit` },
          connection: { port },
        })
      );
      assert.equal(audit.ok, true, JSON.stringify(audit));
      const auditFile = (audit.files ?? []).find(f =>
        f.endsWith('web-vitals-a11y.json')
      );
      const report = JSON.parse(readFileSync(auditFile, 'utf8'));
      assert.ok('lcpMs' in report.vitals && 'cls' in report.vitals);
      assert.equal(typeof report.vitals.loadMs, 'number');
      const codes = report.a11y.findings.map(f => f.code);
      assert.ok(codes.includes('IMG_MISSING_ALT'), codes.join());
      assert.ok(codes.includes('CONTROL_UNLABELED'));
      assert.ok(codes.includes('BUTTON_UNNAMED'));
      assert.equal(
        report.a11y.findings.filter(f => f.code === 'CONTROL_UNLABELED').length,
        1,
        'the labelled input is not reported'
      );
      assert.ok(
        JSON.parse(
          readFileSync(
            audit.files.find(f => f.endsWith('web-vitals-metrics.json')),
            'utf8'
          )
        ).metrics.length > 0
      );

      // 5. Typed playbook
      const playbook = json(
        await chrome.flow({
          action: 'save',
          name: 'env-visit',
          plan: {
            description: 'Visit a page',
            params: {
              env: {
                kind: 'string',
                enum: ['staging', 'prod'],
                default: 'staging',
              },
            },
            plan: {
              steps: [{ op: 'goto', url: `${origin}/{{page}}?env={{env}}` }],
            },
          },
        })
      );
      assert.equal(playbook.ok !== false, true, JSON.stringify(playbook));
      const shown = json(
        await chrome.flow({
          action: 'show',
          name: 'env-visit',
          params: { page: 'whoami' },
        })
      );
      assert.match(JSON.stringify(shown), /"enum":\["staging","prod"\]/);
      const run = json(
        await chrome.flow({
          action: 'run',
          name: 'env-visit',
          params: { page: 'whoami' },
          connection: { port },
        })
      );
      assert.equal(run.ok, true, JSON.stringify(run));
      assert.match(JSON.stringify(run), /env=staging/);
      await assert.rejects(
        chrome.flow({
          action: 'run',
          name: 'env-visit',
          params: { page: 'whoami', env: 'dev' },
          connection: { port },
        }),
        /one of/
      );
    } finally {
      await chrome.cleanup({ port }).catch(() => {});
      closeChrome();
      process.chdir(prevCwd);
      await new Promise(r => server.close(r));
      rmSync(root, { recursive: true, force: true });
    }
  }
);
