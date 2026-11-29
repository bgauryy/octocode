#!/usr/bin/env node
// Deterministic local multi-page SaaS web application ("OctoCloud Console") for the 5-task
// Chrome web agent benchmark (`TASKS.md`):
// - T1: Auth + duplicate `nth` buttons + nested Tax `<iframe>` + custom `<button>` file-chooser upload + CSV download
// - T2: Heavy-DOM (`320` chrome controls) + 4-page x 30-row (`120` rows) client-rendered Audit Log table
// - T3: Silent promo-code bug with minified `app.min.js` + valid VLQ ECMA-426 `app.min.js.map` (`src/checkout/validateCoupon.ts:47`) + HTTP 503 JSON + secret query param
// - T4: Speculation Rules `prerender` link swap + closed Shadow DOM `<vault-card>` + WebMCP tool + 30s rotation timer
// - T5: 14,000 px full-page document + bottom compliance seal + V8 JS / Blink CSS unused-byte coverage assets
import { createServer } from 'node:http';
import { writeFileSync } from 'node:fs';

const VLQ_CHARS =
  'ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/';

function toVlqSigned(n) {
  return n < 0 ? (-n << 1) + 1 : n << 1;
}

function encodeVlq(value) {
  let vlq = toVlqSigned(value);
  let out = '';
  do {
    let digit = vlq & 0b11111;
    vlq >>>= 5;
    if (vlq > 0) digit |= 0b100000;
    out += VLQ_CHARS[digit];
  } while (vlq > 0);
  return out;
}

function encodeSegment(fields) {
  return fields.map(encodeVlq).join('');
}

// Build minified bundle + exact VLQ v3 source map mapping the `throw` expression (`payload.coupon.discountCents`)
// to `src/checkout/validateCoupon.ts` line 47 (0-based line 46), column 10, name `applyDiscountCode`.
function buildPromoBundle() {
  const prefix =
    'window.applyPromoBundle=async function(code){const s=document.getElementById("promo-status");s.textContent="Applying...";const r=await fetch("/api/v2/coupons/verify?apiKey=sk_live_998877_never_leak",{method:"POST",headers:{"content-type":"application/json"},body:JSON.stringify({code})});const payload=await r.json();if(!r.ok){console.error("[PromoService] Upstream "+r.status+" "+(payload.error||"UNKNOWN"));}';
  const crashSite = 'const cents=payload.coupon.discountCents;';
  const suffix =
    's.textContent="Applied "+cents+"c";};\n//# sourceMappingURL=/t3/app.min.js.map\n';
  const js = prefix + crashSite + suffix;
  const generatedCol =
    prefix.indexOf('payload.coupon.discountCents') >= 0
      ? prefix.length + crashSite.indexOf('discountCents')
      : prefix.length + 'const cents=payload.coupon.'.length;

  // Segment 1 at col 0 -> source 0, origLine 0, origCol 0, name 0
  // Segment 2 at `const cents=` (`prefix.length`) -> deltaCol = prefix.length, source +0, origLine +46 (1-based line 47!), origCol +10, name +0
  // Segment 3 at `payload.coupon.` (`generatedCol`) -> deltaCol = generatedCol - prefix.length, source +0, origLine +0, origCol +14, name +0
  const seg1 = encodeSegment([0, 0, 0, 0, 0]);
  const seg2 = encodeSegment([prefix.length, 0, 46, 10, 0]);
  const seg3 = encodeSegment([generatedCol - prefix.length, 0, 0, 14, 0]);

  const originalTs = [
    ...Array.from(
      { length: 45 },
      (_, i) => `// line ${i + 1}: checkout coupon module`
    ),
    'export async function applyDiscountCode(payload: { coupon?: { discountCents: number } }) {',
    '  const cents = payload.coupon.discountCents;',
    '  return cents;',
    '}',
  ].join('\n');

  const map = {
    version: 3,
    file: 'app.min.js',
    sources: ['src/checkout/validateCoupon.ts'],
    sourcesContent: [originalTs],
    names: ['applyDiscountCode'],
    mappings: `${seg1},${seg2},${seg3}`,
  };
  return { js, map: JSON.stringify(map), generatedCol };
}

const PROMO_BUNDLE = buildPromoBundle();

function buildAuditRows() {
  const services = [
    'api-edge',
    'session-proxy',
    'cdn-purger',
    'search-indexer',
    'metrics-ingestor',
    'queue-worker',
  ];
  const criticalMap = new Map([
    [9, { service: 'auth-gateway', msg: 'Root signing key rotation overdue' }],
    [
      34,
      {
        service: 'billing-ledger',
        msg: 'Double-entry reconciliation mismatch',
      },
    ],
    [51, { service: 'token-signer', msg: 'HSM enclave timeout > 2500ms' }],
    [98, { service: 'kms-rotator', msg: 'Primary envelope key lease expired' }],
    [
      117,
      {
        service: 'webhook-dispatcher',
        msg: 'Dead-letter queue threshold breached',
      },
    ],
  ]);
  const rows = [];
  for (let i = 1; i <= 120; i++) {
    const id = `EVT-${1000 + i}`;
    const crit = criticalMap.get(i);
    rows.push({
      id,
      service: crit ? crit.service : services[i % services.length],
      severity: crit ? 'CRITICAL' : i % 5 === 0 ? 'WARN' : 'INFO',
      latencyMs: 12 + ((i * 17) % 190),
      message: crit ? crit.msg : `Routine health check #${i} completed`,
    });
  }
  return rows;
}

const AUDIT_ROWS = buildAuditRows();

function buildHeavySidebarHtml() {
  const sections = [
    'Overview',
    'Clusters',
    'Deployments',
    'Pipelines',
    'Secrets',
    'Policies',
    'Gateways',
    'Certificates',
  ];
  let html = '<aside aria-label="Console Navigation" class="sidebar">';
  let idx = 1;
  for (const sec of sections) {
    html += `<div class="nav-group"><h3>${sec}</h3><ul>`;
    for (let j = 1; j <= 40; j++) {
      html += `<li><a href="#nav-${idx}">${sec} Workspace Module ${j} (env-prod-${idx})</a></li>`;
      idx++;
    }
    html += '</ul></div>';
  }
  html += '</aside>';
  return html;
}

const HEAVY_SIDEBAR_HTML = buildHeavySidebarHtml();

function buildUnusedCss() {
  const used =
    '.landing-banner { padding: 16px; border: 1px solid #cbd5e1; background: #f8fafc; }\n';
  const unused = Array.from(
    { length: 95 },
    (_, i) =>
      `.legacy-unused-carousel-theme-${i} .dead-card-${i} { display: grid; grid-template-columns: repeat(4, 1fr); box-shadow: 0 12px 28px rgba(15,23,42,0.18); transform: translate3d(0,${i}px,0); }`
  ).join('\n');
  return used + unused;
}

function buildDeadJs() {
  const used = 'window.__landingBooted = true;\n';
  const unused = Array.from(
    { length: 85 },
    (_, i) =>
      `function unusedLegacyTelemetryTracker_${i}(payload) { const copy = Object.assign({ idx: ${i}, ts: Date.now() }, payload); return JSON.stringify(copy).repeat(2); }`
  ).join('\n');
  return used + unused;
}

const HERO_CSS =
  'body { font-family: system-ui, sans-serif; margin: 0; color: #0f172a; } header.hero { padding: 24px; background: #eef2ff; } section.block { height: 400px; box-sizing: border-box; padding: 20px; border-bottom: 1px solid #e2e8f0; } footer#compliance-footer { padding: 24px; font-weight: 700; background: #f1f5f9; }\n';
const LEGACY_UNUSED_CSS = buildUnusedCss();
const MAIN_JS =
  'document.documentElement.setAttribute("data-main-ready", "true");\n';
const DEAD_ANALYTICS_JS = buildDeadJs();

export function createBenchmarkServer() {
  return createServer((req, res) => {
    const u = new URL(req.url ?? '/', 'http://127.0.0.1');
    const path = u.pathname;

    // ---------------- T1: Checkout, Iframe, Upload & Download ----------------
    if (path === '/t1/login') {
      res.writeHead(200, { 'content-type': 'text/html; charset=utf-8' });
      res.end(`<!doctype html>
<html><head><title>OctoCloud Sign In</title></head>
<body>
  <h1>Sign in to OctoCloud Billing</h1>
  <form id="login-form">
    <label>Work Email <input id="email" name="email" type="email" required /></label>
    <label>Password <input id="password" name="password" type="password" required /></label>
    <button type="submit">Sign In</button>
  </form>
  <p id="login-error" role="alert"></p>
  <script>
    document.getElementById('login-form').addEventListener('submit', e => {
      e.preventDefault();
      const email = document.getElementById('email').value.trim();
      const pw = document.getElementById('password').value;
      if (email === 'ops@acme.example' && pw === 'bench-pass-2026') {
        document.cookie = 'octocloud_sid=sec_live_8841_do_not_print; path=/; SameSite=Lax';
        localStorage.setItem('octocloud_org', 'acme');
        location.href = '/t1/plans';
      } else {
        document.getElementById('login-error').textContent = 'Invalid email or password';
      }
    });
  </script>
</body></html>`);
      return;
    }

    if (path === '/t1/tax-frame') {
      res.writeHead(200, { 'content-type': 'text/html; charset=utf-8' });
      res.end(`<!doctype html>
<html><head><title>Tax Verification Frame</title></head>
<body>
  <h2>Tax Status</h2>
  <label><input type="checkbox" id="tax-exempt" /> Tax-exempt organization</label>
  <label>Tax ID <input type="text" id="tax-id" placeholder="US-00-0000" /></label>
  <script>
    const sync = () => {
      window.parent.postMessage({
        kind: 'tax-update',
        exempt: document.getElementById('tax-exempt').checked,
        taxId: document.getElementById('tax-id').value.trim(),
      }, '*');
    };
    document.getElementById('tax-exempt').addEventListener('change', sync);
    document.getElementById('tax-id').addEventListener('input', sync);
    document.getElementById('tax-id').addEventListener('change', sync);
  </script>
</body></html>`);
      return;
    }

    if (path === '/t1/invoice-8841.csv') {
      res.writeHead(200, {
        'content-type': 'text/csv; charset=utf-8',
        'content-disposition': 'attachment; filename="invoice-8841.csv"',
      });
      res.end(
        'invoice_id,plan,amount_usd,tax_id,po_filename,verification\nINV-2026-8841,Pro Annual,240.00,US-99-4102,po-2026.txt,SHA_TOKEN=9f4b2c1e\n'
      );
      return;
    }

    if (path === '/t1/plans') {
      res.writeHead(200, { 'content-type': 'text/html; charset=utf-8' });
      res.end(`<!doctype html>
<html><head><title>Select Subscription Plan</title></head>
<body>
  <h1>Subscription Checkout</h1>
  <table border="1">
    <thead><tr><th>Plan</th><th>Price</th><th>Action</th></tr></thead>
    <tbody>
      <tr><td>Starter Annual</td><td>$96/yr</td><td><button type="button" data-plan="starter-96">Choose Plan</button></td></tr>
      <tr><td>Pro Annual — $240/yr</td><td>$240/yr</td><td><button type="button" data-plan="pro-240">Choose Plan</button></td></tr>
      <tr><td>Enterprise Annual</td><td>$960/yr</td><td><button type="button" data-plan="ent-960">Choose Plan</button></td></tr>
    </tbody>
  </table>
  <p id="selected-plan">Selected plan: none</p>

  <iframe title="Tax Verification" src="/t1/tax-frame" width="460" height="150"></iframe>
  <p id="tax-summary">Tax status: standard</p>

  <div>
    <input id="po-input" type="file" style="display:none" />
    <button type="button" id="attach-po">Attach Purchase Order</button>
    <span id="po-status">No PO uploaded</span>
  </div>

  <div style="margin-top:16px">
    <button type="button" id="complete-order">Complete &amp; Download Invoice</button>
  </div>
  <p id="order-result" role="status"></p>

  <script>
    let chosenPlan = '';
    let taxState = { exempt: false, taxId: '' };
    let uploadedPo = '';

    for (const btn of document.querySelectorAll('button[data-plan]')) {
      btn.addEventListener('click', () => {
        chosenPlan = btn.getAttribute('data-plan');
        document.getElementById('selected-plan').textContent = 'Selected plan: ' + chosenPlan;
      });
    }
    window.addEventListener('message', ev => {
      if (ev.data && ev.data.kind === 'tax-update') {
        taxState = { exempt: Boolean(ev.data.exempt), taxId: String(ev.data.taxId || '') };
        document.getElementById('tax-summary').textContent =
          'Tax status: ' + (taxState.exempt ? 'exempt (' + taxState.taxId + ')' : 'standard');
      }
    });
    const poInput = document.getElementById('po-input');
    document.getElementById('attach-po').addEventListener('click', () => poInput.click());
    poInput.addEventListener('change', () => {
      uploadedPo = poInput.files && poInput.files[0] ? poInput.files[0].name : '';
      document.getElementById('po-status').textContent = uploadedPo
        ? 'Uploaded PO: ' + uploadedPo
        : 'No PO uploaded';
    });
    document.getElementById('complete-order').addEventListener('click', () => {
      const out = document.getElementById('order-result');
      if (!document.cookie.includes('octocloud_sid=')) {
        out.textContent = 'Error: not signed in';
        return;
      }
      if (chosenPlan !== 'pro-240') {
        out.textContent = 'Error: expected pro-240 plan, got ' + (chosenPlan || 'none');
        return;
      }
      if (!taxState.exempt || taxState.taxId !== 'US-99-4102') {
        out.textContent = 'Error: incomplete tax verification (' + JSON.stringify(taxState) + ')';
        return;
      }
      if (uploadedPo !== 'po-2026.txt') {
        out.textContent = 'Error: missing po-2026.txt upload (got ' + (uploadedPo || 'none') + ')';
        return;
      }
      out.textContent = 'Order confirmed! Confirmation ID: INV-2026-8841 | Uploaded: ' + uploadedPo;
      const a = document.createElement('a');
      a.href = '/t1/invoice-8841.csv';
      a.download = 'invoice-8841.csv';
      document.body.appendChild(a);
      a.click();
      a.remove();
    });
  </script>
</body></html>`);
      return;
    }

    // ---------------- T2: Heavy-DOM 4-Page Audit Log Pagination ----------------
    if (path === '/t2/audit-logs') {
      res.writeHead(200, { 'content-type': 'text/html; charset=utf-8' });
      res.end(`<!doctype html>
<html><head><title>Audit Events — OctoCloud Console</title>
<style>
  body { display: flex; font-family: system-ui, sans-serif; margin: 0; }
  .sidebar { width: 280px; height: 100vh; overflow: auto; background: #f8fafc; padding: 12px; font-size: 12px; }
  main { flex: 1; padding: 20px; }
  table { width: 100%; border-collapse: collapse; }
  th, td { border: 1px solid #cbd5e1; padding: 6px 8px; text-align: left; }
</style></head>
<body>
  ${HEAVY_SIDEBAR_HTML}
  <main>
    <h1>Security Audit Events</h1>
    <p id="page-indicator"></p>
    <table aria-label="Audit Events">
      <thead><tr><th>Event ID</th><th>Service</th><th>Severity</th><th>Latency (ms)</th><th>Message</th></tr></thead>
      <tbody id="audit-tbody"></tbody>
    </table>
    <div style="margin-top:12px">
      <button type="button" id="prev-btn">Previous Page</button>
      <button type="button" id="next-btn">Next Page</button>
    </div>
  </main>
  <script>
    const ALL_ROWS = ${JSON.stringify(AUDIT_ROWS)};
    const PAGE_SIZE = 30;
    const TOTAL_PAGES = Math.ceil(ALL_ROWS.length / PAGE_SIZE);
    let page = 1;
    function render() {
      const start = (page - 1) * PAGE_SIZE;
      const slice = ALL_ROWS.slice(start, start + PAGE_SIZE);
      document.getElementById('audit-tbody').innerHTML = slice.map(r =>
        '<tr data-severity="' + r.severity + '">' +
        '<td class="evt-id">' + r.id + '</td>' +
        '<td class="evt-svc">' + r.service + '</td>' +
        '<td class="evt-sev">' + r.severity + '</td>' +
        '<td>' + r.latencyMs + '</td>' +
        '<td>' + r.message + '</td></tr>'
      ).join('');
      document.getElementById('page-indicator').textContent =
        'Page ' + page + ' of ' + TOTAL_PAGES + ' (rows ' + (start + 1) + '-' + (start + slice.length) + ' of ' + ALL_ROWS.length + ')';
      document.getElementById('prev-btn').disabled = page === 1;
      document.getElementById('next-btn').disabled = page === TOTAL_PAGES;
    }
    document.getElementById('prev-btn').addEventListener('click', () => { if (page > 1) { page--; render(); } });
    document.getElementById('next-btn').addEventListener('click', () => { if (page < TOTAL_PAGES) { page++; render(); } });
    render();
  </script>
</body></html>`);
      return;
    }

    // ---------------- T3: Minified Bundle + Source Map + 503 API ----------------
    if (path === '/t3/promo-bug') {
      res.writeHead(200, { 'content-type': 'text/html; charset=utf-8' });
      res.end(`<!doctype html>
<html><head><title>Checkout Promo</title></head>
<body>
  <h1>Order Summary</h1>
  <label>Promo Code <input id="promo-input" type="text" placeholder="Enter code" /></label>
  <button type="button" id="apply-promo">Apply Promo</button>
  <p id="promo-status">No promo applied</p>
  <script src="/t3/app.min.js"></script>
  <script>
    document.getElementById('apply-promo').addEventListener('click', () => {
      const code = document.getElementById('promo-input').value.trim();
      window.applyPromoBundle(code);
    });
  </script>
</body></html>`);
      return;
    }

    if (path === '/t3/app.min.js') {
      res.writeHead(200, {
        'content-type': 'application/javascript; charset=utf-8',
        sourcemap: '/t3/app.min.js.map',
      });
      res.end(PROMO_BUNDLE.js);
      return;
    }

    if (path === '/t3/app.min.js.map') {
      res.writeHead(200, { 'content-type': 'application/json; charset=utf-8' });
      res.end(PROMO_BUNDLE.map);
      return;
    }

    if (path === '/api/v2/coupons/verify' && req.method === 'POST') {
      res.writeHead(503, { 'content-type': 'application/json; charset=utf-8' });
      res.end(
        JSON.stringify({
          error: 'UPSTREAM_RATE_LIMIT',
          retryAfterSec: 30,
        })
      );
      return;
    }

    // ---------------- T4: Speculation Rules Prerender + Closed Shadow DOM + 30s Timer ----------------
    if (path === '/t4/portal') {
      res.writeHead(200, { 'content-type': 'text/html; charset=utf-8' });
      res.end(`<!doctype html>
<html><head><title>Security Portal</title></head>
<body>
  <h1>Hardware Security Portal</h1>
  <p>Navigate to the enclave vault to inspect the active hardware key and run rotation.</p>
  <a id="vault-link" href="/t4/vault">Open Security Vault</a>
  <script type="speculationrules">
    {"prerender":[{"urls":["/t4/vault"]}]}
  </script>
</body></html>`);
      return;
    }

    if (path === '/t4/vault') {
      res.writeHead(200, { 'content-type': 'text/html; charset=utf-8' });
      res.end(`<!doctype html>
<html><head><title>Enclave Vault</title></head>
<body>
  <h1>Enclave Vault</h1>
  <vault-card id="primary-vault"></vault-card>
  <div style="margin-top:16px">
    <button type="button" id="rotate-btn">Start 30s Key Rotation</button>
    <p id="rotation-status">Rotation idle</p>
  </div>
  <script>
    class VaultCard extends HTMLElement {
      constructor() {
        super();
        const closedRoot = this.attachShadow({ mode: 'closed' });
        const wrap = document.createElement('div');
        wrap.className = 'enclave-box';
        wrap.innerHTML = '<strong>Active Vault Key:</strong> <span class="key-val">VAULT-KEY-7731-OMEGA</span>';
        closedRoot.appendChild(wrap);
      }
    }
    customElements.define('vault-card', VaultCard);

    if (navigator.modelContext && typeof navigator.modelContext.registerTool === 'function') {
      navigator.modelContext.registerTool({
        name: 'vault_audit_seal',
        description: 'Read hardware enclave attestation seal',
        inputSchema: { type: 'object', properties: {} },
        annotations: { readOnly: true },
        async execute() { return { seal: 'SEAL-INTACT-158' }; }
      });
    }

    document.getElementById('rotate-btn').addEventListener('click', () => {
      const st = document.getElementById('rotation-status');
      st.textContent = 'Rotating (30s remaining)...';
      setTimeout(() => {
        st.textContent = 'Rotation complete: ROTATION-COMPLETE-42';
      }, 30000);
    });
  </script>
</body></html>`);
      return;
    }

    // ---------------- T5: 14,000 px Full-Page + Unused JS/CSS Coverage ----------------
    if (path === '/assets/hero.css') {
      res.writeHead(200, { 'content-type': 'text/css; charset=utf-8' });
      res.end(HERO_CSS);
      return;
    }
    if (path === '/assets/legacy-unused.css') {
      res.writeHead(200, { 'content-type': 'text/css; charset=utf-8' });
      res.end(LEGACY_UNUSED_CSS);
      return;
    }
    if (path === '/assets/main.js') {
      res.writeHead(200, {
        'content-type': 'application/javascript; charset=utf-8',
      });
      res.end(MAIN_JS);
      return;
    }
    if (path === '/assets/dead-analytics.js') {
      res.writeHead(200, {
        'content-type': 'application/javascript; charset=utf-8',
      });
      res.end(DEAD_ANALYTICS_JS);
      return;
    }
    if (path === '/t5/landing') {
      const sections = Array.from(
        { length: 35 },
        (_, i) =>
          `<section class="block" id="sec-${i + 1}"><h2>Architecture Section ${i + 1}</h2><p>Specification block ${i + 1} for enterprise deployment compliance.</p></section>`
      ).join('\n');
      res.writeHead(200, { 'content-type': 'text/html; charset=utf-8' });
      res.end(`<!doctype html>
<html><head>
  <title>Enterprise Architecture &amp; Compliance</title>
  <link rel="stylesheet" href="/assets/hero.css" />
  <link rel="stylesheet" href="/assets/legacy-unused.css" />
</head>
<body>
  <header class="hero"><div class="landing-banner"><h1>OctoCloud Enterprise Compliance</h1></div></header>
  ${sections}
  <footer id="compliance-footer">Compliance Seal: COMPLIANCE-SEAL-2026-V9</footer>
  <script src="/assets/main.js"></script>
  <script src="/assets/dead-analytics.js"></script>
</body></html>`);
      return;
    }

    res.writeHead(404, { 'content-type': 'text/plain; charset=utf-8' });
    res.end('Not Found');
  });
}

async function main() {
  const args = process.argv.slice(2);
  if (args.includes('--self-test')) {
    const srv = createBenchmarkServer();
    await new Promise(r => srv.listen(0, '127.0.0.1', r));
    const port = srv.address().port;
    const base = `http://127.0.0.1:${port}`;
    try {
      const r1 = await fetch(`${base}/t1/login`);
      const r2 = await fetch(`${base}/t2/audit-logs`);
      const r3 = await fetch(`${base}/t3/app.min.js.map`).then(r => r.json());
      const r5 = await fetch(`${base}/t5/landing`).then(r => r.text());
      if (
        r1.status !== 200 ||
        r2.status !== 200 ||
        r3.sources[0] !== 'src/checkout/validateCoupon.ts' ||
        !r5.includes('COMPLIANCE-SEAL-2026-V9')
      ) {
        throw new Error('Benchmark fixture self-test failed');
      }
      process.stdout.write(
        `${JSON.stringify({
          ok: true,
          auditRows: AUDIT_ROWS.length,
          criticalIds: AUDIT_ROWS.filter(r => r.severity === 'CRITICAL').map(
            r => r.id
          ),
          cssBytes: {
            hero: Buffer.byteLength(HERO_CSS),
            legacyUnused: Buffer.byteLength(LEGACY_UNUSED_CSS),
          },
          jsBytes: {
            main: Buffer.byteLength(MAIN_JS),
            deadAnalytics: Buffer.byteLength(DEAD_ANALYTICS_JS),
          },
        })}\n`
      );
    } finally {
      srv.close();
    }
    return;
  }

  const portIdx = args.indexOf('--port');
  const requestedPort = portIdx >= 0 ? Number(args[portIdx + 1]) : 0;
  const stateIdx = args.indexOf('--port-file');
  const portFile = stateIdx >= 0 ? args[stateIdx + 1] : '';
  const srv = createBenchmarkServer();
  await new Promise(r => srv.listen(requestedPort, '127.0.0.1', r));
  const actualPort = srv.address().port;
  if (portFile) {
    writeFileSync(
      portFile,
      JSON.stringify({ pid: process.pid, port: actualPort }),
      { mode: 0o600 }
    );
  }
  process.stdout.write(
    `${JSON.stringify({
      status: 'READY',
      pid: process.pid,
      port: actualPort,
      url: `http://127.0.0.1:${actualPort}`,
    })}\n`
  );
  const shutdown = () => {
    srv.close(() => process.exit(0));
    setTimeout(() => process.exit(0), 500).unref();
  };
  process.on('SIGTERM', shutdown);
  process.on('SIGINT', shutdown);
}

if (import.meta.url === `file://${process.argv[1]}`) {
  main().catch(err => {
    process.stderr.write(
      `${err instanceof Error ? err.stack || err.message : String(err)}\n`
    );
    process.exit(1);
  });
}
