// Cross-origin iframe refs, shadow-root cache healing, per-step dialogs, popup target ids and
// act previews, on a real headless Chrome.
import { spawnPageServer } from '../fixtures/page-server.mjs';
import test from 'node:test';
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import {
  existsSync,
  mkdtempSync,
  readFileSync,
  rmSync,
  writeFileSync,
} from 'node:fs';
import { tmpdir } from 'node:os';
import { delimiter, join } from 'node:path';
import { freePort } from '../fixtures/free-port.mjs';

const bin = join(import.meta.dirname, '../../bin/octocode-browser-tools.mjs');
const chromeCandidates = [
  '/Applications/Google Chrome.app',
  ...process.env.PATH.split(delimiter).flatMap(dir =>
    ['google-chrome', 'chromium', 'chrome'].map(name => join(dir, name))
  ),
];
const skip = !chromeCandidates.some(existsSync) && 'no Chrome installed';

const serve = async page => {
  const child = spawnPageServer(page);
  const port = await new Promise(resolve =>
    child.stdout.once('data', chunk => resolve(Number(chunk)))
  );
  return { child, port };
};

/** Opens headless Chrome on `url(ports)` of the served pages; body gets `run(plan)` and helpers. */
const withBrowser = async (pages, url, body) => {
  const cwd = mkdtempSync(join(tmpdir(), 'octo-oopif-'));
  const servers = [];
  for (const page of pages)
    servers.push(
      await serve(typeof page === 'function' ? page(servers) : page)
    );
  const port = await freePort();
  const cli = (command, input) => {
    writeFileSync(join(cwd, 'in.json'), JSON.stringify(input));
    const r = spawnSync(
      process.execPath,
      [bin, '/cli', command, '--input', 'in.json', '--json'],
      { cwd, encoding: 'utf8' }
    );
    const parsed = JSON.parse(r.stdout || r.stderr);
    return {
      ...(parsed.structuredContent ?? parsed),
      raw: r.stdout + r.stderr,
    };
  };
  const run = plan =>
    cli('run', { connection: { port }, plan: { waitMs: 15000, ...plan } });
  const evaluate = expression => {
    const r = run({ steps: [{ op: 'evaluate', expression }] });
    assert.equal(r.ok, true, r.raw);
    return r.flow.steps.at(-1).data.result;
  };
  try {
    assert.equal(
      cli('open', { port, headless: true, url: url(servers) }).ok,
      true
    );
    return await body({ cli, run, evaluate, servers, cwd });
  } finally {
    cli('cleanup', { port });
    for (const s of servers) s.child.kill();
    rmSync(cwd, { recursive: true, force: true });
  }
};

/** The refs of the newest page-snapshot.json under cwd. */
const latestRefs = cwd => {
  const files = spawnSync('find', [cwd, '-name', 'page-snapshot.json'], {
    encoding: 'utf8',
  })
    .stdout.trim()
    .split('\n')
    .filter(Boolean)
    .sort();
  assert.ok(files.length, 'page-snapshot.json written');
  return JSON.parse(readFileSync(files.at(-1), 'utf8')).refs;
};

const refNamed = (refs, name) =>
  Object.entries(refs).find(([, ref]) => ref.name.startsWith(name));

test(
  'snapshot inlines cross-origin iframe refs; act fills and clicks inside them by ref',
  { skip, timeout: 240000 },
  () =>
    withBrowser(
      [
        `<!doctype html><title>Child</title><input id=card aria-label=Card>
<button id=pay onclick="this.textContent='Paid ' + document.getElementById('card').value">Pay now</button>`,
        ([child]) =>
          `<!doctype html><title>Parent</title><iframe src="http://localhost:${child.port}/" width=400 height=200></iframe>`,
      ],
      ([, parent]) => `http://127.0.0.1:${parent.port}/`,
      ({ run, cwd }) => {
        const snap = run({ steps: [{ op: 'snapshot' }] });
        assert.equal(snap.ok, true, snap.raw);
        const refs = latestRefs(cwd);
        const [payRef, pay] = refNamed(refs, 'Pay now') ?? [];
        const [cardRef] = refNamed(refs, 'Card') ?? [];
        assert.ok(payRef && cardRef, JSON.stringify(refs));
        assert.match(pay.frameTargetId, /^[0-9A-F]+$/i);
        const done = run({
          steps: [
            { op: 'act', action: 'fill', ref: cardRef, value: '4242' },
            { op: 'act', action: 'click', ref: payRef },
          ],
        });
        assert.equal(done.ok, true, done.raw);
        // The child page rewrote its button: a fresh snapshot names it.
        const after = run({ steps: [{ op: 'snapshot' }] });
        assert.equal(after.ok, true, after.raw);
        assert.ok(refNamed(latestRefs(cwd), 'Paid 4242'), after.raw);
      }
    )
);

const shadowPage = `<!doctype html><title>Shadow</title><script>
window.hits = [];
customElements.define('x-card', class extends HTMLElement {
  connectedCallback() {
    const root = this.attachShadow({ mode: 'open' });
    root.innerHTML = '<div><button class=buy>Buy v1</button></div>';
    root.querySelector('button').addEventListener('click', () => hits.push('buy'));
  }
});
</script><x-card></x-card>`;

test(
  'act.cache remembers an element in an open shadow root and heals it after its label changes',
  { skip, timeout: 240000 },
  () =>
    withBrowser(
      [shadowPage],
      ([web]) => `http://127.0.0.1:${web.port}/`,
      ({ run, evaluate, cwd }) => {
        const buy = name => ({
          op: 'act',
          action: 'click',
          role: 'button',
          name,
          cache: 'buy',
        });
        const first = run({ steps: [buy('Buy v1')] });
        assert.equal(first.ok, true, first.raw);
        const cache = JSON.parse(
          readFileSync(
            join(cwd, '.octocode/octocode-browser-tools/action-cache.json'),
            'utf8'
          )
        );
        const [entry] = Object.values(Object.values(cache.origins)[0]);
        assert.match(entry.selector, / >>> /);
        evaluate(
          "document.querySelector('x-card').shadowRoot.querySelector('button').textContent = 'Buy v2'; true"
        );
        const healed = run({ steps: [buy('Buy v1')] });
        assert.equal(healed.ok, true, healed.raw);
        assert.equal(healed.flow.steps[0].healed?.via, 'selector', healed.raw);
        assert.equal(evaluate('JSON.stringify(hits)'), '["buy","buy"]');
      }
    )
);

test(
  'a per-step dialog answers window.prompt with its text and reports the dialog it handled',
  { skip, timeout: 240000 },
  () =>
    withBrowser(
      [
        `<!doctype html><title>Prompt</title><button onclick="document.getElementById('out').textContent = String(window.prompt('Code?'))">Ask</button><p id=out></p>`,
      ],
      ([web]) => `http://127.0.0.1:${web.port}/`,
      ({ run, evaluate }) => {
        const answered = run({
          steps: [
            {
              op: 'act',
              action: 'click',
              role: 'button',
              name: 'Ask',
              dialog: { accept: true, promptText: 'CONFIRM' },
            },
          ],
        });
        assert.equal(answered.ok, true, answered.raw);
        assert.deepEqual(answered.flow.steps[0].dialog, {
          type: 'prompt',
          message: 'Code?',
          accepted: true,
          promptText: 'CONFIRM',
        });
        assert.equal(
          evaluate("document.getElementById('out').textContent"),
          'CONFIRM'
        );
        // The step's policy beats the plan's.
        const dismissed = run({
          dialog: 'accept',
          steps: [
            {
              op: 'act',
              action: 'click',
              role: 'button',
              name: 'Ask',
              dialog: 'dismiss',
            },
          ],
        });
        assert.equal(
          dismissed.flow.steps[0].dialog.accepted,
          false,
          dismissed.raw
        );
        assert.equal(
          evaluate("document.getElementById('out').textContent"),
          'null'
        );
      }
    )
);

test(
  'a click that opens a window reports the popup url and target id',
  { skip, timeout: 240000 },
  () =>
    withBrowser(
      [
        `<!doctype html><title>Popup</title><p>Signed in</p>`,
        ([popup]) =>
          `<!doctype html><title>Opener</title><button onclick="window.open('http://127.0.0.1:${popup.port}/oauth')">Sign in with SSO</button>`,
      ],
      ([, opener]) => `http://127.0.0.1:${opener.port}/`,
      ({ run, servers }) => {
        const opened = run({
          steps: [
            {
              op: 'act',
              action: 'click',
              role: 'button',
              name: 'Sign in with SSO',
            },
          ],
        });
        assert.equal(opened.ok, true, opened.raw);
        const { popup } = opened.flow.steps[0];
        assert.match(popup.targetId, /^[0-9A-F]+$/i, opened.raw);
        assert.equal(popup.url, `http://127.0.0.1:${servers[0].port}/oauth`);
      }
    )
);

test(
  'act preview reports the target and its form with secrets masked, and dispatches nothing',
  { skip, timeout: 240000 },
  () =>
    withBrowser(
      [
        `<!doctype html><title>Pay</title><form onsubmit="window.submitted = true; return false">
<label>Name <input name=holder value="Ada"></label>
<label>Password <input type=password name=pw value="hunter2"></label>
<input name=cvv value="123">
<button type=submit>Pay $99</button></form>`,
      ],
      ([web]) => `http://127.0.0.1:${web.port}/`,
      ({ run, evaluate }) => {
        const previewed = run({
          steps: [
            {
              op: 'act',
              action: 'click',
              role: 'button',
              name: 'Pay $99',
              preview: true,
            },
          ],
        });
        assert.equal(previewed.ok, true, previewed.raw);
        const [step] = previewed.flow.steps;
        assert.equal(step.done, 'previewed');
        assert.equal(step.preview.action, 'click');
        assert.equal(step.preview.tag, 'button');
        const fields = Object.fromEntries(
          step.preview.formFields.map(f => [f.name, f.value])
        );
        assert.deepEqual(fields, {
          holder: 'Ada',
          pw: '[REDACTED]',
          cvv: '[REDACTED]',
        });
        assert.doesNotMatch(previewed.raw, /hunter2/);
        assert.equal(evaluate('String(window.submitted)'), 'undefined');
      }
    )
);

test(
  'a missed target on a login page is flagged as an auth handoff',
  { skip, timeout: 240000 },
  () =>
    withBrowser(
      [
        `<!doctype html><title>Sign in</title><form><input type=password aria-label=Secret></form>`,
      ],
      ([web]) => `http://127.0.0.1:${web.port}/`,
      ({ run }) => {
        const missed = run({
          waitMs: 1500,
          steps: [
            {
              op: 'act',
              action: 'click',
              role: 'button',
              name: 'Export report',
            },
          ],
        });
        assert.equal(missed.ok, false);
        assert.match(missed.raw, /AUTH_HANDOFF_REQUIRED/);
      }
    )
);
