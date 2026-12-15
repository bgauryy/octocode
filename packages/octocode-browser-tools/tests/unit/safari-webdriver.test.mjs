// Safari engine against a fake W3C WebDriver server (a stand-in safaridriver named by OCTOCODE_SAFARIDRIVER_PATH).
// Hermetic: no real safaridriver is ever started, so no Safari window or Remote Automation prompt appears.
import test from 'node:test';
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { createServer } from 'node:http';
import {
  chmodSync,
  existsSync,
  mkdtempSync,
  readFileSync,
  rmSync,
  statSync,
  writeFileSync,
} from 'node:fs';
import { tmpdir } from 'node:os';
import { join, resolve as resolvePath } from 'node:path';

const dist = new URL('../../dist/engine/safari/', import.meta.url);
const refusal = await import(new URL('refusal.mjs', dist));
const registry = await import(new URL('registry.mjs', dist));
const webdriver = await import(new URL('webdriver.mjs', dist));
const bin = join(import.meta.dirname, '../../bin/octocode-browser-tools.mjs');
const openBrowser = join(
  import.meta.dirname,
  '../../dist/engine/open-browser.mjs'
);
const skip = process.platform === 'win32' && 'needs a POSIX shell';

/** The fake safaridriver: serialised into an executable script; keeps a tiny page model and speaks W3C WebDriver. */
function fakeDriver() {
  const http = process.getBuiltinModule('node:http');
  const vm = process.getBuiltinModule('node:vm');
  const fs = process.getBuiltinModule('node:fs');
  const port = Number(process.argv[process.argv.indexOf('-p') + 1]);
  const mode = process.env.FAKE_SAFARIDRIVER_MODE || 'ok';
  const logFile = process.env.FAKE_SAFARIDRIVER_LOG;
  const log = line => logFile && fs.appendFileSync(logFile, `${line}\n`);
  const EL = 'element-6066-11e4-a52e-4f735466cecf';
  const els = {
    save: { tag: 'button', role: 'button', name: 'Save', sel: '#save' },
    email: {
      tag: 'input',
      role: 'textbox',
      name: 'Email',
      sel: '#email',
      type: 'text',
      value: '',
    },
    alert: { tag: 'button', role: 'button', name: 'Alert', sel: '#alert' },
    docs: { tag: 'a', role: 'link', name: 'Docs', sel: 'a' },
    file: {
      tag: 'input',
      role: 'textbox',
      name: 'Upload',
      sel: '#file',
      type: 'file',
      hidden: true,
    },
    status: { tag: 'p', role: '', name: '', sel: '#status', text: '' },
    row1: {
      tag: 'li',
      role: 'listitem',
      name: 'One',
      sel: '.i',
      text: 'One',
      hidden: true,
    },
    row2: {
      tag: 'li',
      role: 'listitem',
      name: 'Two',
      sel: '.i',
      text: 'Two',
      hidden: true,
    },
  };
  const state = {
    windows: {},
    cur: null,
    alert: null,
    focus: null,
    uploaded: null,
    actions: [],
    alertLog: [],
    created: false,
  };
  const ref = id => ({ [EL]: id });
  const win = () => state.windows[state.cur];
  const body = () => `Fixture ${els.status.text}`;
  const titleOf = url => `Fake ${new URL(url, 'http://x').pathname}`;
  const navigate = (w, url) => {
    w.hist = w.hist.slice(0, w.i + 1).concat(url);
    w.i = w.hist.length - 1;
    w.url = url;
  };
  const fail = (code, error, message) => ({ code, value: { error, message } });
  const idOf = v => (v && typeof v === 'object' ? v[EL] : undefined);

  const named = (name, args) => {
    const el = idOf(args[0]);
    const P = typeof args.at(-1) === 'string' ? JSON.parse(args.at(-1)) : {};
    switch (name) {
      case 'FIND_BY_ROLE_NAME': {
        const all = Object.entries(els).filter(
          ([, e]) => e.role && !e.hidden && (!P.role || e.role === P.role)
        );
        const exact = all.filter(
          ([, e]) => P.name == null || e.name === P.name
        );
        if (exact.length || P.exact || P.name == null)
          return { matches: exact.map(([id]) => ref(id)), how: 'exact' };
        return {
          matches: all
            .filter(([, e]) =>
              e.name.toLowerCase().includes(String(P.name).toLowerCase())
            )
            .map(([id]) => ref(id)),
          how: 'substring',
        };
      }
      case 'ELEMENT_STATE': {
        const e = els[el];
        return {
          connected: true,
          visible: !e.hidden,
          disabled: false,
          tag: e.tag,
          role: e.role,
          name: e.name,
          checked: null,
        };
      }
      case 'SCROLL_INTO_VIEW':
        return true;
      case 'FOCUS':
        state.focus = el;
        return true;
      case 'FILL':
        els[el].value = P.value;
        return P.value;
      case 'PAGE_STATE':
        return {
          url: win().url,
          path: new URL(win().url, 'http://x').pathname,
          ready: 'complete',
          textHit: P.text == null ? null : body().includes(P.text),
          selector: P.selector
            ? Object.values(els).some(e => e.sel === P.selector && !e.hidden)
            : undefined,
        };
      case 'SNAPSHOT_VIEW':
        return {
          rows: Object.entries(els)
            .filter(([, e]) => e.role && e.role !== 'listitem' && !e.hidden)
            .map(([id, e]) => ({
              el: ref(id),
              role: e.role,
              name: e.name,
              tag: e.tag,
              href: null,
              state: [],
            })),
          title: titleOf(win().url),
          url: win().url,
          viewport: { w: 800, h: 600 },
          text: P.text > 0 ? body() : null,
        };
      case 'EXTRACT': {
        const rows = Object.values(els)
          .filter(e => e.sel === P.selector)
          .map(e =>
            Object.fromEntries(
              P.fields.map(f => [f, f === 'text' ? (e.text ?? e.name) : null])
            )
          );
        return { rows, url: win().url, title: titleOf(win().url) };
      }
      case 'ELEMENT_PREVIEW':
        return {
          bounds: { x: 1, y: 2, width: 3, height: 4 },
          formFields: [
            {
              name: 'email',
              label: 'Email',
              type: 'text',
              value: els.email.value,
            },
            {
              name: 'pw',
              label: 'Password',
              type: 'password',
              value: '[REDACTED]',
            },
          ],
        };
      case 'INPUT_KIND':
        return els[el].tag === 'input' ? els[el].type : '';
      case 'DESCRIBE_ELEMENT':
        return { selector: els[el].sel, tag: els[el].tag };
      case 'ELEMENT_TEXT':
        return els[el].text ?? els[el].name;
      case 'SCROLL_PAGE':
        return { scrollY: 0 };
      default:
        throw new Error(`fake driver: unknown page script ${name}`);
    }
  };

  const execute = (script, args, async) => {
    const name = /^\/\*octo:(\w+)\*\//.exec(script)?.[1];
    if (name !== 'evaluate') return named(name, args);
    const context = vm.createContext({
      location: {
        get href() {
          return win().url;
        },
      },
      document: {
        get title() {
          return titleOf(win().url);
        },
      },
      Promise,
    });
    const fn = vm.runInContext(`(function(){${script}})`, context);
    if (!async) return Reflect.apply(fn, null, args);
    return new Promise(resolveDone =>
      Reflect.apply(fn, null, [...args, resolveDone])
    );
  };

  const handle = async (method, path, payload) => {
    const parts = path.split('/').filter(Boolean);
    if (path === '/__state') return { value: { ...state, els } };
    if (method === 'GET' && path === '/status')
      return { value: { ready: true, message: '' } };
    if (method === 'POST' && path === '/session') {
      log('POST /session');
      if (mode === 'no-remote-automation')
        return fail(
          500,
          'session not created',
          "Could not create a session: You must enable the 'Allow Remote Automation' option in Safari's Develop menu to control Safari via WebDriver."
        );
      state.windows = {
        w1: { url: 'about:blank', hist: ['about:blank'], i: 0 },
      };
      state.cur = 'w1';
      return {
        value: {
          sessionId: 'sess-1',
          capabilities: { browserName: 'safari', browserVersion: '99.0-fake' },
        },
      };
    }
    if (parts[0] !== 'session' || parts[1] !== 'sess-1')
      return fail(404, 'invalid session id', 'no such session');
    const rest = `/${parts.slice(2).join('/')}`;
    if (method === 'DELETE' && parts.length === 2) {
      log('DELETE session');
      return { value: null };
    }
    const alertCmd = rest.startsWith('/alert/');
    if (state.alert && !alertCmd)
      return fail(500, 'unexpected alert open', 'A modal dialog was open');
    const w = win();
    const key = `${method} ${rest.replace(/\/element\/[^/]+/, '/element/:id')}`;
    switch (key) {
      case 'POST /url':
        navigate(w, payload.url);
        return { value: null };
      case 'GET /url':
        return { value: w.url };
      case 'GET /title':
        return { value: titleOf(w.url) };
      case 'POST /back':
        w.i = Math.max(0, w.i - 1);
        w.url = w.hist[w.i];
        return { value: null };
      case 'POST /forward':
        w.i = Math.min(w.hist.length - 1, w.i + 1);
        w.url = w.hist[w.i];
        return { value: null };
      case 'POST /refresh':
        return { value: null };
      case 'GET /window/handles':
        return { value: Object.keys(state.windows) };
      case 'GET /window':
        return { value: state.cur };
      case 'POST /window':
        if (!state.windows[payload.handle])
          return fail(404, 'no such window', 'no such window');
        state.cur = payload.handle;
        return { value: null };
      case 'POST /window/new': {
        const handleId = `w${Object.keys(state.windows).length + 1}`;
        state.windows[handleId] = {
          url: 'about:blank',
          hist: ['about:blank'],
          i: 0,
        };
        return { value: { handle: handleId, type: 'tab' } };
      }
      case 'POST /elements':
        return {
          value: Object.entries(els)
            .filter(([, e]) => e.sel === payload.value)
            .map(([id]) => ref(id)),
        };
      case 'POST /element/:id/click': {
        const id = /\/element\/([^/]+)/.exec(rest)[1];
        if (id === 'save') els.status.text = 'Saved';
        if (id === 'alert') state.alert = { text: 'Really?', prompt: null };
        if (id === 'docs') navigate(w, '/docs');
        return { value: null };
      }
      case 'POST /element/:id/value': {
        const id = /\/element\/([^/]+)/.exec(rest)[1];
        if (id === 'file') state.uploaded = payload.text;
        else els[id].value = (els[id].value ?? '') + payload.text;
        return { value: null };
      }
      case 'GET /element/:id/screenshot':
      case 'GET /screenshot':
        return {
          value: Buffer.from(
            '\x89PNG fake screenshot bytes '.repeat(8)
          ).toString('base64'),
        };
      case 'POST /actions': {
        state.actions.push(payload.actions);
        for (const source of payload.actions)
          if (source.type === 'key')
            for (const a of source.actions) {
              if (a.type !== 'keyDown') continue;
              if (a.value === '\uE007' && state.focus === 'email')
                els.status.text = `Submitted:${els.email.value}`;
              else if (
                a.value.length === 1 &&
                state.focus &&
                els[state.focus].value !== undefined
              )
                els[state.focus].value += a.value;
            }
        return { value: null };
      }
      case 'DELETE /actions':
        return { value: null };
      case 'POST /print':
        if (mode === 'no-print')
          return fail(404, 'unknown command', 'print is not implemented');
        return {
          value: Buffer.from(`%PDF-1.4 fake pdf ${'x'.repeat(200)}`).toString(
            'base64'
          ),
        };
      case 'POST /execute/sync':
      case 'POST /execute/async': {
        try {
          return {
            value:
              (await execute(
                payload.script,
                payload.args,
                key.endsWith('async')
              )) ?? null,
          };
        } catch (error) {
          return fail(500, 'javascript error', String(error.message));
        }
      }
      case 'GET /alert/text':
        return state.alert
          ? { value: state.alert.text }
          : fail(404, 'no such alert', 'no alert');
      case 'POST /alert/text':
        if (!state.alert) return fail(404, 'no such alert', 'no alert');
        state.alert.prompt = payload.text;
        return { value: null };
      case 'POST /alert/accept':
      case 'POST /alert/dismiss':
        if (!state.alert) return fail(404, 'no such alert', 'no alert');
        state.alertLog.push({
          action: key.endsWith('accept') ? 'accept' : 'dismiss',
          text: state.alert.text,
          prompt: state.alert.prompt,
        });
        state.alert = null;
        return { value: null };
      default:
        return fail(404, 'unknown command', key);
    }
  };

  http
    .createServer((req, res) => {
      let data = '';
      req.on('data', c => (data += c));
      req.on('end', async () => {
        let result;
        try {
          result = await handle(
            req.method,
            req.url,
            data ? JSON.parse(data) : {}
          );
        } catch (error) {
          result = fail(500, 'unknown error', String(error.message));
        }
        res.writeHead(result.code ?? 200, {
          'content-type': 'application/json',
        });
        res.end(JSON.stringify(result.code ? { value: result.value } : result));
      });
    })
    .listen(port, '127.0.0.1');
}

const driverScript = `#!/usr/bin/env node\n(${fakeDriver.toString()})();\n`;

const alive = pid => {
  try {
    process.kill(pid, 0);
    return true;
  } catch {
    return false;
  }
};
const withWorkspace = async (mode, body) => {
  const cwd = mkdtempSync(join(tmpdir(), 'octo-safari-'));
  const driver = join(cwd, 'fake-safaridriver.mjs');
  const driverLog = join(cwd, 'driver.log');
  writeFileSync(driver, driverScript);
  chmodSync(driver, 0o755);
  const env = {
    ...process.env,
    OCTOCODE_SAFARIDRIVER_PATH: driver,
    FAKE_SAFARIDRIVER_MODE: mode,
    FAKE_SAFARIDRIVER_LOG: driverLog,
  };
  const cli = (command, input) => {
    writeFileSync(join(cwd, 'in.json'), JSON.stringify(input));
    const r = spawnSync(
      process.execPath,
      [bin, '/cli', command, '--input', 'in.json', '--json'],
      { cwd, encoding: 'utf8', env }
    );
    const parsed = JSON.parse(r.stdout || r.stderr);
    return {
      ...(parsed.structuredContent ?? parsed),
      raw: r.stdout + r.stderr,
    };
  };
  const stateDir = join(
    cwd,
    '.octocode/octocode-browser-tools/tmp/browser-state'
  );
  try {
    await body({ cwd, cli, env, driver, driverLog, stateDir });
  } finally {
    cli('cleanup', {});
    rmSync(cwd, { recursive: true, force: true });
  }
};

test('refusal: supported lists, open flags and plans', () => {
  assert.equal(refusal.refuseCommand('targets'), undefined);
  for (const command of [
    'cdp',
    'protocol',
    'script',
    'proxy',
    'flow',
    'check',
    'group',
    'dev-check',
  ])
    assert.match(
      refusal.refuseCommand(command),
      /needs Chrome.*Safari supports/s,
      command
    );
  assert.match(refusal.refuseOpenFlags(['--headless']), /visible window only/);
  assert.match(
    refusal.refuseOpenFlags(['--headless', 'true']),
    /visible window only/
  );
  assert.equal(
    refusal.refuseOpenFlags(['--headless', 'false', '--port', '9']),
    undefined
  );
  assert.equal(
    refusal.refuseOpenFlags(['--no-headless', '--url', 'http://x']),
    undefined
  );
  assert.match(refusal.refuseOpenFlags(['--profile', 'x']), /Chrome-only/);
  for (const op of ['cdp', 'listen', 'waitEvent', 'readStream', 'webmcp'])
    assert.match(refusal.refusePlan({ steps: [{ op }] }), /needs Chrome/, op);
  assert.match(
    refusal.refusePlan({ steps: [{ op: 'wait', loadState: 'networkIdle' }] }),
    /networkIdle/
  );
  assert.match(
    refusal.refusePlan({
      steps: [{ op: 'act', action: 'click', frame: { url: 'x' } }],
    }),
    /needs Chrome/
  );
  assert.equal(
    refusal.refusePlan({
      steps: [
        ...refusal.SAFARI_ACTIONS.map(action => ({
          op: 'act',
          action,
          ref: 'e1',
        })),
        ...refusal.SAFARI_PLAN_OPS.filter(op => op !== 'act').map(op => ({
          op,
        })),
      ],
    }),
    undefined
  );
});

test('host and driver command checks need the recorded port, state folder and executable', () => {
  const session = {
    port: '9490',
    driverPath: '/usr/bin/safaridriver',
    driverPort: 51234,
  };
  assert.equal(
    registry.hostCommandMatches(
      'node /pkg/dist/engine/safari/host.mjs /w/cfg.json --safari-port=9490 /w/state',
      session,
      '/w/state'
    ),
    true
  );
  assert.equal(
    registry.hostCommandMatches(
      'node /pkg/dist/engine/safari/host.mjs /w/cfg.json --safari-port=9491 /w/state',
      session,
      '/w/state'
    ),
    false
  );
  assert.equal(
    registry.hostCommandMatches(
      'node /pkg/other.mjs --safari-port=9490 /w/state',
      session,
      '/w/state'
    ),
    false
  );
  assert.equal(
    registry.hostCommandMatches(
      'node host.mjs --safari-port=9490 /elsewhere',
      session,
      '/w/state'
    ),
    false
  );
  assert.equal(
    registry.driverCommandMatches('/usr/bin/safaridriver -p 51234', session),
    true
  );
  assert.equal(
    registry.driverCommandMatches('/usr/bin/safaridriver -p 51235', session),
    false
  );
  assert.equal(
    registry.driverCommandMatches('/usr/bin/sleep 300', session),
    false
  );
  assert.equal(registry.driverCommandMatches('', session), false);
});

test('the WebDriver client explains Remote Automation, print support and alerts', async () => {
  const server = createServer((req, res) => {
    let data = '';
    req.on('data', c => (data += c));
    req.on('end', () => {
      const send = (code, value) => {
        res.writeHead(code, { 'content-type': 'application/json' });
        res.end(JSON.stringify({ value }));
      };
      if (req.url === '/session')
        return send(500, {
          error: 'session not created',
          message: 'Could not create a session',
        });
      if (req.url.endsWith('/print'))
        return send(404, { error: 'unknown command', message: 'nope' });
      if (req.url.endsWith('/alert/text') && req.method === 'GET')
        return send(404, { error: 'no such alert', message: 'none' });
      return send(200, null);
    });
  });
  await new Promise(resolve => server.listen(0, '127.0.0.1', resolve));
  const port = server.address().port;
  try {
    await assert.rejects(
      webdriver.WebDriverSession.create(port, 5000),
      /safaridriver --enable.*Developer Settings.*Allow Remote Automation/s
    );
    const wd = new webdriver.WebDriverSession(port, 's');
    await assert.rejects(wd.printPage({}, 5000), /cannot print to PDF/);
    assert.equal(await wd.handleAlert('accept', 5000), undefined);
    await assert.rejects(
      new webdriver.WebDriverSession(1, 's').getUrl(500),
      /did not answer/
    );
  } finally {
    server.close();
  }
});

test(
  'open, tabs, run (goto, snapshot, act, wait, extract, evaluate, screenshot, pdf) and omitted-port cleanup stop host and driver',
  { skip, timeout: 120000 },
  () =>
    withWorkspace('ok', ({ cwd, cli, driverLog, stateDir }) => {
      const port = 9560 + (process.pid % 300);
      const opened = cli('open', {
        browser: 'safari',
        port,
        url: 'http://127.0.0.1:9/start',
      });
      assert.equal(opened.ok, true, opened.raw);
      assert.equal(opened.data.engine, 'safari');
      assert.equal(opened.data.headless, false);
      const { hostPid, driverPid } = opened.data;
      assert.ok(alive(hostPid) && alive(driverPid), 'host and driver run');
      const sessionFile = join(stateDir, `safari-session-${port}.json`);
      assert.equal(statSync(sessionFile).mode & 0o777, 0o600);
      const session = JSON.parse(readFileSync(sessionFile, 'utf8'));
      assert.equal(session.browser, 'safari');
      assert.equal(
        JSON.parse(readFileSync(join(stateDir, 'active-session.json'), 'utf8'))
          .port,
        String(port)
      );
      const state = async () =>
        (
          await (
            await fetch(`http://127.0.0.1:${session.driverPort}/__state`)
          ).json()
        ).value;

      // Omitted port: the active Safari session is found.
      const tabs = cli('tabs', {});
      assert.equal(tabs.ok, true, tabs.raw);
      assert.equal(tabs.data.browser, 'safari');
      assert.equal(tabs.data.targets[0].url, 'http://127.0.0.1:9/start');
      assert.equal(tabs.data.targets[0].title, 'Fake /start');

      const run = (steps, extra = {}) =>
        cli('run', { connection: { port }, plan: { steps, ...extra } });
      const shot = run([
        {
          op: 'goto',
          url: 'http://127.0.0.1:9/page',
          after: { text: 'Fixture' },
        },
        { op: 'snapshot' },
      ]);
      assert.equal(shot.ok, true, shot.raw);
      assert.match(shot.snapshot, /\[e\d+\] textbox "Email"/);
      const found = run([
        { op: 'snapshot', options: { SNAPSHOT_FIND: 'Save' } },
      ]);
      assert.equal(found.ok, true, found.raw);
      assert.match(found.snapshot, /» \[e\d+\] button "Save"/);
      const ref = name =>
        /\[(e\d+)\] [a-z]+ "/.exec(
          shot.snapshot.split('\n').find(l => l.includes(`"${name}"`))
        )[1];

      const acted = run([
        {
          op: 'act',
          action: 'click',
          ref: ref('Save'),
          after: { text: 'Saved' },
        },
        {
          op: 'act',
          action: 'fill',
          role: 'textbox',
          name: 'Email',
          value: 'Ada',
        },
        {
          op: 'act',
          action: 'press',
          selector: '#email',
          key: 'Enter',
          after: { text: 'Submitted:Ada' },
        },
      ]);
      assert.equal(acted.ok, true, acted.raw);

      // preview locates and describes without changing anything or leaking content.
      const previewed = run([
        {
          op: 'act',
          action: 'fill',
          selector: '#email',
          value: 'Grace',
          preview: true,
        },
      ]);
      assert.equal(previewed.ok, true, previewed.raw);
      const previewStep = previewed.flow.steps[0];
      assert.equal(previewStep.done, 'previewed');
      assert.equal(previewStep.preview.tag, 'input');
      assert.deepEqual(
        previewStep.preview.formFields.map(f => f.value),
        ['Ada', '[REDACTED]']
      );
      assert.ok(
        !previewed.raw.includes('Grace'),
        'the previewed value is never echoed'
      );

      // dialogs: default dismiss, and accept with prompt text.
      const dialogs = run([
        { op: 'act', action: 'click', role: 'button', name: 'Alert' },
        {
          op: 'act',
          action: 'click',
          role: 'button',
          name: 'Alert',
          dialog: { accept: true, promptText: 'yes' },
        },
      ]);
      assert.equal(dialogs.ok, true, dialogs.raw);
      assert.equal(dialogs.flow.steps[0].dialog.accepted, false);
      assert.equal(dialogs.flow.steps[1].dialog.accepted, true);
      assert.equal(dialogs.flow.steps[1].dialog.message, 'Really?');

      const uploadPath = join(cwd, 'upload.txt');
      writeFileSync(uploadPath, 'hello');
      const upload = run([
        { op: 'act', action: 'upload', selector: '#file', value: uploadPath },
      ]);
      assert.equal(upload.ok, true, upload.raw);

      const cached = run([
        { op: 'act', action: 'click', selector: '#save', cache: 'save-btn' },
      ]);
      assert.equal(cached.ok, true, cached.raw);
      assert.ok(
        existsSync(
          join(cwd, '.octocode/octocode-browser-tools/action-cache.json')
        ),
        'cache file written'
      );

      const rows = run([
        { op: 'extract', selector: '.i', fields: ['text'] },
        { op: 'evaluate', expression: '1 + 1' },
        { op: 'evaluate', expression: 'document.title' },
      ]);
      assert.equal(rows.ok, true, rows.raw);
      assert.deepEqual(
        rows.flow.steps[0].data.rows.map(r => r.value),
        [{ text: 'One' }, { text: 'Two' }]
      );
      assert.equal(rows.flow.steps[1].data.result, 2);
      assert.equal(rows.flow.steps[2].data.result, 'Fake /page');

      const captured = run([{ op: 'screenshot' }, { op: 'pdf' }]);
      assert.equal(captured.ok, true, captured.raw);
      for (const suffix of ['.png', '.pdf']) {
        const file = captured.flow.steps
          .map(s => s.next?.query.file)
          .find(f => f?.endsWith(suffix));
        assert.ok(file && statSync(resolvePath(cwd, file)).size > 100, suffix);
      }

      assert.equal(run([{ op: 'wait', text: 'Saved' }]).ok, true);
      const timeout = run([
        { op: 'wait', text: 'never on this page', timeoutMs: 700 },
      ]);
      assert.equal(timeout.ok, false);
      assert.match(timeout.error, /WAIT_TIMEOUT/);
      const history = run([
        { op: 'history', direction: 'back' },
        { op: 'reload' },
      ]);
      assert.equal(history.ok, true, history.raw);

      return state().then(final => {
        assert.equal(final.uploaded, uploadPath);
        assert.equal(final.alertLog[1].prompt, 'yes');
        assert.equal(final.els.email.value, 'Ada', 'preview did not fill');

        // Chrome-only commands are refused and name what Safari supports.
        const cdp = cli('cdp', {
          method: 'Page.getNavigationHistory',
          connection: { port },
        });
        assert.notEqual(cdp.ok, true, cdp.raw);
        assert.match(cdp.raw, /needs Chrome/);
        assert.match(cdp.raw, /Safari supports/);
        const protocol = cli('protocol', {
          member: 'Page',
          connection: { port },
        });
        assert.notEqual(protocol.ok, true, protocol.raw);
        assert.match(protocol.raw, /needs Chrome/);
        const cdpStep = run([{ op: 'cdp', method: 'Page.enable' }]);
        assert.notEqual(cdpStep.ok, true, cdpStep.raw);
        assert.match(cdpStep.raw, /needs Chrome/);

        // Cleanup with no port finds the active Safari session, deletes the WebDriver session and stops both processes.
        const cleaned = cli('cleanup', {});
        assert.equal(cleaned.ok, true, cleaned.raw);
        assert.equal(String(cleaned.data.port), String(port));
        for (const pid of [hostPid, driverPid])
          assert.equal(alive(pid), false, `process ${pid} stopped`);
        assert.match(readFileSync(driverLog, 'utf8'), /DELETE session/);
        assert.equal(existsSync(sessionFile), false);
        assert.equal(existsSync(join(stateDir, 'active-session.json')), false);
        assert.equal(
          existsSync(join(stateDir, `safari-refs-${port}.json`)),
          false
        );
      });
    })
);

test(
  'open reuses a live Safari session and cleanup --dry-run changes nothing',
  { skip, timeout: 60000 },
  () =>
    withWorkspace('ok', ({ cli, stateDir }) => {
      const port = 9870 + (process.pid % 100);
      const first = cli('open', { browser: 'safari', port });
      assert.equal(first.ok, true, first.raw);
      const second = cli('open', {
        browser: 'safari',
        port,
        url: 'http://127.0.0.1:9/again',
      });
      assert.equal(second.ok, true, second.raw);
      assert.equal(second.data.reused, true);
      assert.equal(second.data.hostPid, first.data.hostPid);
      const dry = cli('cleanup', { port, dryRun: true });
      assert.equal(dry.ok, true, dry.raw);
      assert.equal(alive(first.data.hostPid), true);
      assert.equal(
        existsSync(join(stateDir, `safari-session-${port}.json`)),
        true
      );
      const cleaned = cli('cleanup', { port, pruneDays: 7 });
      assert.equal(cleaned.ok, true, cleaned.raw);
      assert.ok(cleaned.data.pruned, 'prune-days reports pruned');
      assert.equal(alive(first.data.hostPid), false);
    })
);

test(
  'headless safari is refused at the contract and at the engine',
  { skip },
  () =>
    withWorkspace('ok', ({ cli, cwd, env }) => {
      const refused = cli('open', { browser: 'safari', headless: true });
      assert.notEqual(refused.ok, true, refused.raw);
      assert.match(refused.raw, /visible window only/);
      for (const flags of [['--headless'], ['--headless', 'true']]) {
        const r = spawnSync(
          process.execPath,
          [openBrowser, '--browser', 'safari', '--port', '9871', ...flags],
          { cwd, encoding: 'utf8', env }
        );
        assert.equal(r.status, 1, r.stdout + r.stderr);
        assert.match(JSON.parse(r.stdout).message, /visible window only/);
      }
      const chromeOnly = cli('open', { browser: 'safari', noSandbox: true });
      assert.notEqual(chromeOnly.ok, true, chromeOnly.raw);
      assert.match(chromeOnly.raw, /not supported with browser/);
    })
);

test(
  'a missing safaridriver and disabled Remote Automation give actionable errors and leave no process',
  { skip, timeout: 60000 },
  async () => {
    await withWorkspace('ok', ({ cli, cwd, env }) => {
      const r = spawnSync(
        process.execPath,
        [openBrowser, '--browser', 'safari', '--port', '9872'],
        {
          cwd,
          encoding: 'utf8',
          env: {
            ...env,
            OCTOCODE_SAFARIDRIVER_PATH: join(cwd, 'does-not-exist'),
          },
        }
      );
      assert.equal(r.status, 1, r.stdout);
      assert.match(
        JSON.parse(r.stdout).message,
        /does not exist.*safaridriver --enable.*Developer Settings.*Allow Remote Automation/s
      );
      assert.ok(cli);
    });
    await withWorkspace('no-remote-automation', ({ cli, cwd, stateDir }) => {
      const opened = cli('open', { browser: 'safari', port: 9873 });
      assert.equal(opened.ok, false, opened.raw);
      assert.match(opened.error ?? opened.raw, /Safari did not start/);
      assert.match(opened.error ?? opened.raw, /safaridriver --enable/);
      assert.match(
        opened.error ?? opened.raw,
        /Develop > Developer Settings > Allow Remote Automation/
      );
      assert.equal(
        existsSync(join(stateDir, 'safari-session-9873.json')),
        false
      );
      const ps = spawnSync('ps', ['-axo', 'command'], {
        encoding: 'utf8',
      }).stdout;
      assert.ok(
        !ps.split('\n').some(line => line.includes(cwd)),
        'no host or driver left running'
      );
    });
    await withWorkspace('ok', ({ cli }) => {
      const none = cli('tabs', { port: 9874 });
      assert.equal(none.ok, false, none.raw);
    });
  }
);

test(
  'pdf says so when the Safari version has no print support',
  { skip, timeout: 60000 },
  () =>
    withWorkspace('no-print', ({ cli }) => {
      const port = 9875;
      assert.equal(cli('open', { browser: 'safari', port }).ok, true);
      const pdf = cli('run', {
        connection: { port },
        plan: { steps: [{ op: 'pdf' }] },
      });
      assert.equal(pdf.ok, false);
      assert.match(pdf.error ?? pdf.raw, /cannot print to PDF/);
    })
);
