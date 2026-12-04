import { Simulator } from '../src/engine.mjs';
import { scenario, scenarios } from '../src/scenarios.mjs';
import { assess, sweep, runChecks } from '../src/workbench.mjs';
import { composeFlow } from '../src/flows.mjs';
import { workflowCatalog, workflow } from '../src/workflow-catalog.mjs';
import { permissionScenario } from '../src/permissions.mjs';
import { cacheLayers } from '../src/cache-layers.mjs';
import {
  compareOrchestrations,
  strategyNames,
  markOrchestrationFrontier,
} from '../src/orchestration.mjs';
import { runCampaign } from '../src/research.mjs';
import probes from '../fixtures/source-probes.json' with { type: 'json' };

const $ = id => document.getElementById(id);
const esc = value =>
  String(value)
    .replaceAll('&', '&amp;')
    .replaceAll('<', '&lt;')
    .replaceAll('>', '&gt;')
    .replaceAll('"', '&quot;');
const num = n => Math.round(n).toLocaleString('en-US');
const usd = n => `$${n.toFixed(5)}`;
const sec = n => `${(n / 1000).toFixed(2)}s`;
let flow = scenario(),
  sim = new Simulator(flow),
  selected = 'lead',
  timer = null;
let lastSweep = [],
  lastChecks = [],
  lastAlgorithms = [],
  lastCampaign = null;
let taskPage = 0;
let comparisonGeneration = 0;
const inputs = [...document.querySelectorAll('[data-policy]')];
function pause() {
  clearInterval(timer);
  timer = null;
  $('play').textContent = '▶ Play';
}
function error(message) {
  $('error').hidden = false;
  $('error').textContent = message;
}
function execute(action) {
  try {
    action();
    $('error').hidden = true;
    render();
  } catch (e) {
    pause();
    error(e.message);
  }
}
function load(next) {
  comparisonGeneration++;
  $('compare-algorithms').disabled = false;
  const candidate = new Simulator(next.modules ? composeFlow(next) : next);
  pause();
  flow = candidate.flow;
  sim = candidate;
  selected = flow.agents[0].id;
  taskPage = 0;
  for (const input of inputs) {
    const value = flow.policies[input.dataset.policy];
    if (input.type === 'checkbox') input.checked = value;
    else input.value = value;
  }
  $('editor').value = JSON.stringify(flow, null, 2);
  $('description').textContent = flow.description;
  $('trace-agent').innerHTML =
    `<option value="">All agents</option>${flow.agents
      .map(a => `<option value="${esc(a.id)}">${esc(a.name)}</option>`)
      .join('')}`;
  $('dirty').textContent = 'Settings active';
  $('comparison').replaceChildren();
  $('check-results').innerHTML =
    '<p class="empty-state">Run the suite to check this workload.</p>';
  $('sweep-results').innerHTML =
    '<p class="empty-state">Run a sweep to compare this workload.</p>';
  $('sweep-chart').replaceChildren();
  lastSweep = [];
  lastChecks = [];
  lastAlgorithms = [];
  $('algorithm-results').innerHTML =
    '<p class="empty-state">Compare strategies for a fixed evidence workload.</p>';
  for (const id of [
    'inspect-agent',
    'node-agent',
    'node-to',
    'permission-agent',
    'profile-agent',
    'algorithm-profile',
  ])
    $(id).innerHTML = flow.agents
      .map(a => `<option value="${esc(a.id)}">${esc(a.name)}</option>`)
      .join('');
  $('algorithm-worker-profile').innerHTML =
    `<option value="">Use common profile</option>${flow.agents
      .map(a => `<option value="${esc(a.id)}">${esc(a.name)}</option>`)
      .join('')}`;
  $('flow-name').textContent = flow.name;
  permissionFields();
  profileFields();
  render();
}
function table(head, rows) {
  return `<div class="table-wrap"><table><thead><tr>${head.map(h => `<th>${esc(h)}</th>`).join('')}</tr></thead><tbody>${rows.map(row => `<tr>${row.map(cell => `<td>${esc(cell)}</td>`).join('')}</tr>`).join('')}</tbody></table></div>`;
}
function download(name, value) {
  const blob = new Blob([JSON.stringify(value, null, 2)], {
    type: 'application/json',
  });
  const url = URL.createObjectURL(blob);
  const a = document.createElement('a');
  a.href = url;
  a.download = name;
  a.click();
  setTimeout(() => URL.revokeObjectURL(url), 1000);
}
function color(block) {
  return block.pinned
    ? 'prefix'
    : ['tool', 'handle'].includes(block.kind)
      ? 'tool'
      : ['summary', 'reasoning'].includes(block.kind)
        ? 'summary'
        : 'history';
}
function visibleAgents() {
  const agents = [...sim.agents.values()];
  const page = Math.floor(
    Math.max(
      0,
      agents.findIndex(a => a.id === selected)
    ) / 24
  );
  return agents.slice(page * 24, (page + 1) * 24);
}
function renderAgents() {
  const visible = visibleAgents();
  $('inspect-agent').value = selected;
  $('agent-display').textContent =
    `${visible.length} of ${sim.agents.size} agent cards and timeline lanes displayed. Use the selector to inspect any agent.`;
  const blockedAgents = new Set(
    [...sim.tasks.values()]
      .filter(t => t.status === 'blocked')
      .map(t => t.agent)
  );
  $('agents').innerHTML = visible
    .map(a => {
      const used = sim.occupancy(a.id),
        full = used + a.reserve;
      const state = sim.busy(a.id)
        ? 'running'
        : blockedAgents.has(a.id)
          ? 'blocked'
          : 'idle';
      const blocks = [...a.blocks, { tokens: a.reserve, kind: 'reserve' }];
      const bars = blocks
        .map(
          b =>
            `<span class="${b.kind === 'reserve' ? 'reserve' : color(b)}" style="width:${(b.tokens / a.window) * 100}%"></span>`
        )
        .join('');
      return `<button class="agent-card" data-agent="${esc(a.id)}" aria-pressed="${selected === a.id}"><span class="agent-head"><strong>${esc(a.name)}</strong><small>${state}</small></span><span class="small muted">${esc(a.model)} · ${esc(a.effort)} effort</span><span class="meter" role="img" aria-label="${esc(a.name)}: ${num(used)} input plus ${num(a.reserve)} output reserve, window ${num(a.window)}">${bars}</span><span class="agent-meta">${num(used)} + ${num(a.reserve)} / ${num(a.window)}</span><span class="small ${full > a.window ? 'danger' : 'muted'}">${full > a.window ? `${num(full - a.window)} over window` : `${num(a.window - full)} headroom`} · ${a.blocks.length} blocks</span></button>`;
    })
    .join('');
  const agent = sim.agents.get(selected);
  $('inspector-title').textContent = `${agent.name} · context blocks`;
  $('context-inspector').innerHTML = table(
    ['Kind', 'Tokens', 'Facts', 'Locators', 'Trust labels'],
    agent.blocks.map(b => [
      b.kind,
      num(b.tokens),
      b.evidence.join(', ') || '—',
      b.refs.join(', ') || '—',
      [b.labels?.external ? 'external' : '', b.labels?.private ? 'private' : '']
        .filter(Boolean)
        .join(', ') || 'no protected labels',
    ])
  );
  $('steer').disabled = sim.busy(selected) || sim.status === 'crashed';
}
function timeline() {
  const width = Math.max(
    260,
    $('timeline').clientWidth || document.querySelector('article').clientWidth
  );
  const label = 90,
    plot = width - label - 8,
    row = 38,
    agents = visibleAgents();
  const events = [
    ...sim.spans,
    ...sim.active.map(e => ({ ...e, status: 'running' })),
  ];
  const horizon = events.reduce(
    (max, event) => Math.max(max, event.end),
    Math.max(1000, sim.time)
  );
  const lanes = new Map(agents.map((agent, index) => [agent.id, index]));
  const height = agents.length * row + 42;
  let svg = `<svg width="${width}" height="${height}" role="img" aria-label="Virtual request timeline for ${agents.length} agents"><title>Request and tool durations in virtual seconds</title>`;
  for (let i = 0; i < 5; i++) {
    const x = label + (plot * i) / 4;
    svg += `<line class="grid" x1="${x}" x2="${x}" y1="20" y2="${height - 22}"/><text x="${x}" y="${height - 5}" text-anchor="${i === 4 ? 'end' : 'middle'}">${((horizon * i) / 4000).toFixed(1)}s</text>`;
  }
  agents.forEach((a, i) => {
    svg += `<text x="0" y="${i * row + 40}">${esc(a.name.slice(0, 11))}</text>`;
  });
  for (const e of events) {
    if (!lanes.has(e.agent)) continue;
    const y = lanes.get(e.agent) * row + 25;
    const x = label + (e.start / horizon) * plot;
    const w = Math.max(2, ((e.end - e.start) / horizon) * plot);
    const cls = ['retry', 'cancelled', 'crashed'].includes(e.status)
      ? 'failed'
      : ['llm', 'tool', 'summary'].includes(e.kind)
        ? e.kind
        : 'other';
    svg += `<rect tabindex="0" aria-label="${esc(e.task)} ${esc(e.kind)} ${sec(e.start)} to ${sec(e.end)}" class="${cls}" x="${x}" y="${y}" width="${w}" height="22" rx="3" opacity="${e.status === 'running' ? '.5' : '.85'}"><title>${esc(e.task)} · ${esc(e.kind)} · ${sec(e.start)}–${sec(e.end)} · ${esc(e.status)}</title></rect>`;
  }
  $('timeline').innerHTML = `${svg}</svg>`;
}
function render() {
  if (sim.status !== 'ready') pause();
  const m = sim.metrics,
    done = [...sim.tasks.values()].filter(t => t.status === 'done').length;
  $('state').textContent =
    `${sim.status.toUpperCase()} · ${sim.active.length} active`;
  $('notice').textContent = sim.events.at(-1)?.message ?? '';
  $('elapsed').textContent = sec(sim.time);
  $('tasks').textContent = `${done} / ${sim.tasks.size} tasks done`;
  $('cost').textContent = usd(m.cost);
  $('reserved').textContent =
    `${usd(sim.reserved)} reserved · cap ${usd(sim.p.budget)}`;
  $('tokens').textContent = num(m.input);
  $('cached').textContent =
    `${num(m.cached)} cached · ${num(m.output)} output · ${num(m.reasoning)} reasoning`;
  $('facts').textContent = String(sim.verified.size);
  $('findings-count').textContent =
    `${sim.findings.length} findings · ${m.memoHits} tool memo hits`;
  for (const id of ['step', 'run', 'play'])
    $(id).disabled = sim.status !== 'ready';
  $('resume').disabled = sim.status !== 'crashed';
  $('crash').disabled = ['complete', 'crashed', 'cancelled'].includes(
    sim.status
  );
  $('checkpoint').disabled = sim.active.length > 0 || sim.status === 'crashed';
  $('approve').disabled = sim.status !== 'approval';
  $('cancel').disabled = ['cancelled', 'complete'].includes(sim.status);
  renderAgents();
  timeline();
  renderWorkbench();
  const tasks = [...sim.tasks.values()];
  taskPage = Math.min(taskPage, Math.max(0, Math.ceil(tasks.length / 100) - 1));
  $('task-page').textContent =
    `${taskPage * 100 + 1}–${Math.min(tasks.length, (taskPage + 1) * 100)} of ${tasks.length} tasks. Every task is available through these pages.`;
  $('tasks-prev').disabled = taskPage === 0;
  $('tasks-next').disabled = (taskPage + 1) * 100 >= tasks.length;
  $('graph').innerHTML = `<div class="task-grid">${tasks
    .slice(taskPage * 100, (taskPage + 1) * 100)
    .map(
      t =>
        `<div class="task-node" data-state="${t.status}"><strong>${esc(t.id)} · ${t.status}</strong>${esc(t.type)} / ${esc(t.agent)}${t.to ? ` → ${esc(t.to)}` : ''}<small>After: ${esc(t.after.join(', ') || 'start')}</small>${t.reason ? `<small>${esc(t.reason)}</small>` : ''}</div>`
    )
    .join('')}</div>`;
  $('findings').innerHTML = sim.findings.length
    ? sim.findings
        .map(
          f =>
            `<div class="finding"><strong>${esc(f.code)}</strong>${esc(f.message)}</div>`
        )
        .join('')
    : '<p class="muted">No detected violations yet. Absence of findings is not proof of real-world correctness.</p>';
  $('deliveries').innerHTML = sim.deliveries.size
    ? table(
        [
          'Message',
          'From → to',
          'Required outcome',
          'Status',
          'Acknowledged',
          'Replied',
          'Reply outcome',
        ],
        [...sim.deliveries.values()].map(d => [
          d.message,
          `${d.from} → ${d.to}`,
          d.replyRequired ? 'reply' : 'acknowledgement',
          d.status,
          d.acknowledged ? 'yes' : 'no',
          d.replied ? 'yes' : 'no',
          d.replyOutcome ?? '—',
        ])
      )
    : '<p class="muted">No delivery outcomes were declared.</p>';
  $('artifacts').innerHTML = table(
    ['Artifact', 'Capture', 'Saved / source', 'Recoverable facts'],
    [...sim.artifacts.values()].map(a => [
      a.id,
      a.status,
      `${num(a.saved)} / ${num(a.size)}`,
      a.evidence.join(', ') || 'none',
    ])
  );
  const agent = $('trace-agent').value;
  const events = sim.events
    .filter(e => !agent || e.agent === agent)
    .slice(-120);
  $('trace').innerHTML = `${table(
    ['Virtual time', 'Agent', 'Event', 'Detail'],
    events.map(e => [sec(e.time), e.agent ?? 'system', e.type, e.message])
  )}<p class="small muted">Latest 120 matching events. Export includes the complete run.</p>`;
}
$('scenario').innerHTML = scenarios
  .map(([id, name]) => `<option value="${id}">${name}</option>`)
  .join('');
function generate() {
  const options = {};
  for (const key of ['workers', 'rounds', 'window', 'toolTokens']) {
    const el = $(key);
    if (!el.checkValidity()) throw new Error(`Invalid ${key}`);
    options[key] = Number(el.value);
  }
  load(scenario($('scenario').value, options));
}
$('scenario').addEventListener('change', () => execute(generate));
$('generate').addEventListener('click', () => execute(generate));
for (const input of inputs)
  input.addEventListener('input', () => {
    $('dirty').textContent = 'Unapplied policy changes';
  });
$('apply').addEventListener('click', () =>
  execute(() => {
    const p = { ...flow.policies };
    for (const input of inputs)
      p[input.dataset.policy] =
        input.type === 'checkbox'
          ? input.checked
          : input.type === 'number'
            ? Number(input.value)
            : input.value;
    load({ ...flow, policies: p });
  })
);
const actions = {
  step: () => sim.step(),
  run: () => sim.run(),
  restart: () => load(flow),
  checkpoint: () => sim.checkpoint(),
  crash: () => sim.crash(),
  resume: () => sim.resume(),
  expire: () => sim.expireCache(),
  approve: () => sim.approve(),
  cancel: () => sim.stop(),
  steer: () => sim.steer(selected),
};
for (const [id, action] of Object.entries(actions))
  $(id).addEventListener('click', () => execute(action));
$('play').addEventListener('click', () => {
  if (timer) {
    pause();
    return;
  }
  timer = setInterval(() => execute(() => sim.step()), 220);
  $('play').textContent = 'Ⅱ Pause';
});
$('agents').addEventListener('click', event => {
  const button = event.target.closest('[data-agent]');
  if (button) {
    selected = button.dataset.agent;
    $('inspector').open = true;
    render();
  }
});
$('trace-agent').addEventListener('change', render);
$('inspect-agent').addEventListener('change', () => {
  selected = $('inspect-agent').value;
  render();
});
$('tasks-prev').addEventListener('click', () => {
  taskPage--;
  render();
});
$('tasks-next').addEventListener('click', () => {
  taskPage++;
  render();
});
function showTab(name, focus = false) {
  for (const b of document.querySelectorAll('[data-tab]')) {
    const active = b.dataset.tab === name;
    b.setAttribute('aria-selected', String(active));
    b.tabIndex = active ? 0 : -1;
    $(`${b.dataset.tab}-panel`).hidden = !active;
    if (active && focus) b.focus();
  }
  timeline();
  contextChart();
}
const tabs = [...document.querySelectorAll('[data-tab]')];
for (const button of tabs) {
  button.addEventListener('click', () => showTab(button.dataset.tab));
  button.addEventListener('keydown', event => {
    const index = tabs.indexOf(button);
    let next = index;
    if (event.key === 'ArrowRight') next = (index + 1) % tabs.length;
    else if (event.key === 'ArrowLeft')
      next = (index - 1 + tabs.length) % tabs.length;
    else if (event.key === 'Home') next = 0;
    else if (event.key === 'End') next = tabs.length - 1;
    else return;
    event.preventDefault();
    showTab(tabs[next].dataset.tab, true);
  });
}
$('theme').addEventListener('click', () => {
  document.documentElement.dataset.theme =
    document.documentElement.dataset.theme === 'dark' ? 'light' : 'dark';
});
$('compare').addEventListener('click', () =>
  execute(() => {
    const key = $('ab-policy').value,
      p = flow.policies;
    const changes = {
      cache: 'off',
      offload: !p.offload,
      compact: 'off',
      concurrency: 1,
      warmBarrier: !p.warmBarrier,
      budgetMode: p.budgetMode === 'reserve' ? 'postpaid' : 'reserve',
      memoize: !p.memoize,
    };
    const a = new Simulator(flow).run(),
      b = new Simulator({
        ...flow,
        policies: { ...p, [key]: changes[key] },
      }).run();
    const aAudit = assess(a);
    const bAudit = assess(b);
    const outcome = (run, audit) =>
      audit.accepted ? 'Accepted' : `${run.status} · acceptance failed`;
    $('comparison').innerHTML = `${table(
      ['Run', 'Outcome', 'Virtual time', 'Cost', 'Input', 'Cached', 'Verified'],
      [
        [
          'A · current',
          outcome(a, aAudit),
          sec(a.time),
          usd(a.metrics.cost),
          num(a.metrics.input),
          num(a.metrics.cached),
          a.verified.size,
        ],
        [
          `B · ${key}=${changes[key]}`,
          outcome(b, bAudit),
          sec(b.time),
          usd(b.metrics.cost),
          num(b.metrics.input),
          num(b.metrics.cached),
          b.verified.size,
        ],
      ]
    )}<p class="small ${!aAudit.accepted || !bAudit.accepted ? 'danger' : 'muted'}">${!aAudit.accepted || !bAudit.accepted ? 'At least one run failed acceptance. Check the failed requirements before comparing cost.' : 'Both runs passed acceptance. Inspect the verified evidence and findings before comparing cost.'}</p>`;
  })
);
$('load-json').addEventListener('click', () =>
  execute(() => {
    const text = $('editor').value;
    if (text.length > 32 * 1024 * 1024) throw new Error('Flow exceeds 32 MB');
    load(JSON.parse(text));
  })
);
$('import-flow').addEventListener('change', async event => {
  const file = event.target.files[0];
  if (!file) return;
  if (file.size > 32 * 1024 * 1024) {
    error('Flow exceeds 32 MB');
    return;
  }
  try {
    load(JSON.parse(await file.text()));
    $('error').hidden = true;
  } catch (e) {
    error(e.message);
  }
});
$('export-flow').addEventListener('click', () =>
  download('agentic-flow.json', flow)
);
$('export-trace').addEventListener('click', () =>
  download('agentic-run.json', sim.export())
);
$('source-results').innerHTML = `${table(
  ['Hypothesis', 'Actual module observation', 'Verdict'],
  probes.results.map(r => [r.hypothesis, r.observed, r.verdict])
)}<p class="small muted">Commit ${probes.commit.slice(0, 7)} · ${esc(probes.scope)}</p>`;
window.addEventListener('resize', () => {
  timeline();
  contextChart();
});
window.addEventListener('pagehide', pause);
$('scenario').value = 'research';
load(flow);
showTab('overview');

function contextChart() {
  const width = Math.max(
      260,
      $('context-chart').clientWidth ||
        document.querySelector('article').clientWidth
    ),
    height = 190,
    left = 42,
    right = 18,
    top = 18,
    bottom = 28;
  const samples = sim.contextSamples
    .map(s => ({ time: s.time, value: s.values.find(a => a.id === selected) }))
    .filter(s => s.value);
  const horizon = Math.max(1, sim.time),
    peak = samples.reduce(
      (max, s) =>
        Math.max(max, (s.value.tokens + s.value.reserve) / s.value.window),
      1.15
    );
  const x = t => left + (t / horizon) * (width - left - right),
    y = r => height - bottom - (r / peak) * (height - top - bottom);
  let svg = `<svg width="${width}" height="${height}" role="img" aria-label="Context pressure for ${esc(selected)}"><title>Input plus output reserve as a percentage of the context window</title>`;
  for (const value of [0, 0.5, 1])
    svg += `<line class="${value === 1 ? 'limit' : 'grid'}" x1="${left}" x2="${width - right}" y1="${y(value)}" y2="${y(value)}"/><text x="${left - 8}" y="${y(value) + 4}" text-anchor="end">${value * 100}%</text>`;
  let points = '';
  for (const [index, s] of samples.entries()) {
    const ratio = (s.value.tokens + s.value.reserve) / s.value.window;
    if (index)
      points += `${x(s.time)},${y((samples[index - 1].value.tokens + samples[index - 1].value.reserve) / samples[index - 1].value.window)} `;
    points += `${x(s.time)},${y(ratio)} `;
  }
  if (samples.length) {
    const last = samples.at(-1).value;
    points += `${x(sim.time)},${y((last.tokens + last.reserve) / last.window)} `;
  }
  svg += `<polyline points="${points}" fill="none" class="pressure-line"/><text x="${left}" y="${height - 5}">0s</text><text x="${width - right}" y="${height - 5}" text-anchor="end">${sec(sim.time)}</text></svg>`;
  $('context-chart').innerHTML = svg;
}
function dependencyDiagram() {
  const tasks = [...sim.tasks.values()];
  if (tasks.length > 80) {
    $('dag').innerHTML =
      `<p class="empty-state">${tasks.length} tasks. Use the complete task-state list below for this large graph; all dependencies remain inspectable.</p>`;
    return;
  }
  const depth = new Map();
  const rank = id => {
    if (depth.has(id)) return depth.get(id);
    const t = sim.tasks.get(id);
    const value = t.after.length ? Math.max(...t.after.map(rank)) + 1 : 0;
    depth.set(id, value);
    return value;
  };
  const rows = new Map(),
    positions = new Map();
  for (const t of tasks) {
    const d = rank(t.id),
      row = rows.get(d) ?? 0;
    rows.set(d, row + 1);
    positions.set(t.id, { x: 20 + d * 172, y: 20 + row * 82 });
  }
  const width = 172 * (Math.max(...depth.values()) + 1) + 20,
    height = Math.max(...rows.values()) * 82 + 20;
  let svg = `<svg width="${width}" height="${height}" role="img" aria-label="Task dependency graph"><title>Declared task dependencies and current execution state</title>`;
  for (const t of tasks) {
    const to = positions.get(t.id);
    for (const dep of t.after) {
      const from = positions.get(dep);
      svg += `<path class="edge" fill="none" d="M ${from.x + 150} ${from.y + 26} C ${from.x + 164} ${from.y + 26}, ${to.x - 14} ${to.y + 26}, ${to.x} ${to.y + 26}"/>`;
    }
  }
  for (const t of tasks) {
    const p = positions.get(t.id);
    svg += `<g class="dag-node ${t.status}" tabindex="0" role="button" data-task="${esc(t.id)}" aria-label="${esc(t.id)} ${t.status}, ${esc(t.type)}, agent ${esc(t.agent)}"><title>${esc(t.id)} · ${t.status}${t.reason ? ` · ${esc(t.reason)}` : ''}</title><rect x="${p.x}" y="${p.y}" width="150" height="58" rx="7"/><text x="${p.x + 10}" y="${p.y + 22}">${esc(t.id.length > 19 ? `${t.id.slice(0, 18)}…` : t.id)}</text><text class="secondary" x="${p.x + 10}" y="${p.y + 42}">${esc(t.agent)} · ${esc(t.type)}</text></g>`;
  }
  $('dag').innerHTML = `${svg}</svg>`;
}
function renderWorkbench() {
  const audit = assess(sim),
    m = sim.metrics;
  $('audit').innerHTML = audit.checks
    .map(
      c =>
        `<details class="audit-item ${esc(c.status)}"><summary><span class="status-dot" aria-hidden="true"></span><strong>${esc(c.name)}</strong><span class="badge">${esc(c.status)}</span></summary><p>${esc(c.detail)}</p><div class="next-check">${esc(c.next)}</div></details>`
    )
    .join('');
  $('advice').innerHTML = audit.advice.map(s => `<p>${esc(s)}</p>`).join('');
  $('cost-ledger').innerHTML = table(
    ['Cost center', 'Modeled spend', 'What is included'],
    [
      [
        'Model requests',
        usd(m.modelCost),
        'Input, cached reads, output, reasoning, cache-write premium and paid summaries',
      ],
      [
        '↳ Cache-write premium',
        usd(m.cacheWriteCost),
        'Already included above; eligible uncached tokens × configured premium',
      ],
      [
        'Memory services',
        usd(m.memoryCost),
        `${m.memoryReads} reads / ${m.memoryWrites} writes; fees and per-unit service prices`,
      ],
      [
        'Tool services',
        usd(m.toolCost),
        `${m.tools} executions; memo hits avoid the configured execution fee`,
      ],
      [
        'Hook execution',
        usd(m.hookCost),
        `${m.hookCalls} invocations; configured per-hook fees`,
      ],
      ['Total', usd(m.cost), 'Model + memory + tools + hooks'],
    ]
  );
  $('cache-layers').innerHTML = table(
    ['Layer', 'Entries', 'State', 'Scope', 'Invalidation', 'Economics'],
    cacheLayers(sim).map(layer => [
      layer.name,
      layer.entries,
      layer.state,
      layer.scope,
      layer.invalidation,
      layer.economics,
    ])
  );
  $('memory-summary').textContent =
    `${m.memoryHits} stored hits / ${m.memoryReads} reads`;
  $('memory-store').innerHTML = sim.memory.size
    ? table(
        [
          'Key',
          'Scope',
          'Visibility',
          'Owner',
          'Memory version',
          'Units',
          'Source revision',
          'Freshness',
        ],
        [...sim.memory.values()].map(r => [
          r.key,
          r.scope,
          r.visibility,
          r.owner,
          r.version,
          num(r.tokens),
          r.revision,
          r.revision !== sim.worldVersion
            ? 'stale source'
            : sim.time - r.time >= sim.p.memoryTtl
              ? 'expired'
              : 'fresh',
        ])
      )
    : '<p class="empty-state">No stored memory yet. Add memoryWrite and memoryRead events or try the memory lifecycle.</p>';
  $('handoff-summary').textContent =
    `${num(m.handoffTokens)} handoff tokens · ${sim.agents.size} agents`;
  contextChart();
  dependencyDiagram();
  renderPermissions();
}
const areas = [
  [
    'Context',
    'context-settings',
    'timeline',
    'Window pressure, offload, compaction and preserved evidence.',
    'Modeled',
  ],
  [
    'Prompt cache',
    'cache-settings',
    'compare',
    'Cold fan-out, exact-prefix reuse, expiry and write premiums.',
    'Modeled',
  ],
  [
    'Memory',
    'memory-settings',
    'memory',
    'Read/write service costs, stale recalls and later input cost.',
    'Modeled',
  ],
  [
    'Swarms & tools',
    'orchestration-settings',
    'flow',
    'Dependencies, handoffs, tool permits and coordination overhead.',
    'Modeled',
  ],
  [
    'Recovery',
    null,
    'overview',
    'Checkpoint, action journal, cancellation and outstanding work.',
    'Modeled',
  ],
  [
    'Permissions & hooks',
    null,
    'permissions',
    'Declared grants, tagged context, hook decisions and boundary costs.',
    'Modeled · real enforcement not modeled',
  ],
];
$('areas').innerHTML = areas
  .map(
    ([name, _settings, _tab, description, coverage], i) =>
      `<button class="area-card" data-area="${i}"><span class="area-top"><strong>${name}</strong><span aria-hidden="true">↗</span></span><span>${description}</span><small>${coverage}</small></button>`
  )
  .join('');
$('areas').addEventListener('click', event => {
  const b = event.target.closest('[data-area]');
  if (!b) return;
  const [, settings, tab] = areas[Number(b.dataset.area)];
  if (settings) $(settings).open = true;
  showTab(tab);
  if (!settings && tab === 'overview')
    document
      .querySelector('.faults')
      .scrollIntoView({ behavior: 'smooth', block: 'center' });
});
function checkHarness() {
  pause();
  lastChecks = runChecks(flow);
  $('check-results').innerHTML = table(
    ['Experiment', 'Expected boundary', 'Result', 'Observed'],
    lastChecks.map(r => [r.name, r.expected, r.status, r.actual])
  );
  showTab('overview');
}
$('run-checks').addEventListener('click', () => execute(checkHarness));
$('quick-check').addEventListener('click', () => execute(checkHarness));
$('try-memory').addEventListener('click', () =>
  execute(() => {
    $('scenario').value = 'memory';
    generate();
    showTab('memory');
  })
);
$('sweep').addEventListener('click', () =>
  execute(() => {
    pause();
    lastSweep = sweep(flow);
    $('sweep-results').innerHTML =
      `<div class="table-wrap"><table><thead><tr><th>Policy</th><th>Outcome</th><th>Cost</th><th>Time</th><th>Peak window</th><th>Trade-off</th><th></th></tr></thead><tbody>${lastSweep.map((r, i) => `<tr><td>${esc(r.name)}</td><td>${esc(r.status)}</td><td>${usd(r.cost)}</td><td>${sec(r.time)}</td><td>${(r.peak * 100).toFixed(1)}%</td><td>${r.frontier ? 'Frontier' : r.eligible ? 'Dominated' : 'Ineligible'}</td><td><button data-variant="${i}" aria-label="Use ${esc(r.name)} policy">Use</button></td></tr>`).join('')}</tbody></table></div><p class="small muted">Frontier: no eligible run achieves the same verified evidence with both lower/equal cost and shorter/equal time, and at least one strict improvement. Ties remain visible.</p>`;
    const width = 640,
      height = 220,
      l = 65,
      r = 20,
      t = 20,
      b = 38,
      maxTime = Math.max(1, ...lastSweep.map(x => x.time)),
      maxCost = Math.max(0.000001, ...lastSweep.map(x => x.cost));
    let svg = `<svg viewBox="0 0 ${width} ${height}" role="img" aria-label="Policy cost versus virtual time"><title>Lower and farther left is cheaper and faster; only complete runs qualify for the frontier.</title><line class="grid" x1="${l}" x2="${width - r}" y1="${height - b}" y2="${height - b}"/><line class="grid" x1="${l}" x2="${l}" y1="${t}" y2="${height - b}"/><text x="${l}" y="${height - 8}">0s</text><text x="${width - r}" y="${height - 8}" text-anchor="end">${sec(maxTime)}</text><text x="${l - 8}" y="${t + 4}" text-anchor="end">${usd(maxCost)}</text><text x="${l - 8}" y="${height - b}" text-anchor="end">$0</text>`;
    const groups = new Map();
    for (const run of lastSweep) {
      const key = `${run.time}:${run.cost}`;
      if (!groups.has(key)) groups.set(key, []);
      groups.get(key).push(run);
    }
    for (const group of groups.values()) {
      const x = group[0];
      const label = group
        .map(q => `${q.name}: ${q.status}${q.frontier ? ', frontier' : ''}`)
        .join('; ');
      svg += `<circle tabindex="0" aria-label="${esc(label)}; ${usd(x.cost)}; ${sec(x.time)}" cx="${l + (x.time / maxTime) * (width - l - r)}" cy="${height - b - (x.cost / maxCost) * (height - t - b)}" r="${group.length > 1 ? 7 : 5}" class="${x.frontier ? 'frontier' : x.eligible ? 'candidate' : 'failed'}"><title>${esc(label)} · ${usd(x.cost)} · ${sec(x.time)}</title></circle>`;
    }
    $('sweep-chart').innerHTML =
      `${svg}</svg><p class="small muted">Horizontal: virtual time · vertical: total modeled cost · grouped points share cost/time. Full details remain in the table.</p>`;
  })
);
$('sweep-results').addEventListener('click', event => {
  const b = event.target.closest('[data-variant]');
  if (!b) return;
  const variant = lastSweep[Number(b.dataset.variant)];
  execute(() =>
    load({ ...flow, policies: { ...flow.policies, ...variant.patch } })
  );
});
$('export-report').addEventListener('click', () =>
  download('harness-assessment.json', {
    flow,
    audit: assess(sim),
    checks: lastChecks,
    sweep: lastSweep,
    orchestration: lastAlgorithms,
    campaign: lastCampaign,
    run: sim.export(),
    scope: 'Deterministic model; not a production certification',
  })
);
function builderFields() {
  const type = $('node-type').value;
  for (const field of document.querySelectorAll('[data-node-field]'))
    field.hidden = !(
      {
        output: ['llm'],
        to: ['message'],
        memory: ['memoryRead', 'memoryWrite'],
        memoryWrite: ['memoryWrite'],
        evidence: ['tool', 'verify'],
      }[field.dataset.nodeField] ?? []
    ).includes(type);
}
$('node-type').addEventListener('change', builderFields);
builderFields();
$('node-form').addEventListener('submit', event => {
  event.preventDefault();
  execute(() => {
    const type = $('node-type').value;
    const node = {
      id: $('node-id').value,
      type,
      agent: $('node-agent').value,
      after: $('node-after')
        .value.split(',')
        .map(s => s.trim())
        .filter(Boolean),
      tokens: Number($('node-tokens').value),
      duration: Number($('node-duration').value),
      source: $('node-source').value,
      dataClass: $('node-class').value,
      operation: $('node-operation').value,
    };
    if (type === 'llm') node.output = Number($('node-output').value);
    if (type === 'message') node.to = $('node-to').value;
    if (['memoryRead', 'memoryWrite'].includes(type)) {
      node.memoryKey = $('node-memory').value;
      node.memoryScope = $('node-memory-scope').value;
    }
    if (type === 'memoryWrite' && $('node-memory-version').value !== '')
      node.expectedMemoryVersion = Number($('node-memory-version').value);
    const facts = $('node-evidence')
      .value.split(',')
      .map(s => s.trim())
      .filter(Boolean);
    if (type === 'tool') node.evidence = facts;
    if (type === 'verify') node.requires = facts;
    if (type === 'cache') node.operation = 'evict';
    load({ ...flow, nodes: [...flow.nodes, node] });
    $('node-id').value = '';
  });
});
$('dag').addEventListener('click', event => {
  const node = event.target.closest('[data-task]');
  if (!node) return;
  const task = sim.tasks.get(node.dataset.task);
  selected = task.agent;
  showTab('timeline');
  $('inspector').open = true;
  render();
});
$('dag').addEventListener('keydown', event => {
  if (['Enter', ' '].includes(event.key)) {
    const node = event.target.closest('[data-task]');
    if (node) {
      event.preventDefault();
      node.dispatchEvent(new MouseEvent('click', { bubbles: true }));
    }
  }
});

$('configure').addEventListener('click', () => {
  const closed = $('lab').classList.toggle('configuration-collapsed');
  $('configure').setAttribute('aria-expanded', String(!closed));
  $('configure').textContent = closed
    ? 'Configure harness settings'
    : 'Hide harness settings';
});
for (const button of document.querySelectorAll('[data-pattern]'))
  button.addEventListener('click', () =>
    execute(() => {
      $('scenario').value = button.dataset.pattern;
      generate();
    })
  );

function permissionFields() {
  const agent = flow.agents.find(a => a.id === $('permission-agent').value);
  if (!agent) return;
  $('permission-boundary').value = agent.modelBoundary;
  for (const input of document.querySelectorAll('[data-grant]'))
    input.checked = agent.grants.includes(input.dataset.grant);
}
function renderPermissions() {
  $('hook-summary').textContent =
    `${sim.metrics.hookCalls} invocations · ${usd(sim.metrics.hookCost)} spent`;
  $('hook-list').innerHTML = flow.hooks.length
    ? `<div class="table-wrap"><table><thead><tr><th>Hook</th><th>Phase</th><th>Match</th><th>Decision / mode</th><th>Fee</th><th></th></tr></thead><tbody>${flow.hooks.map(h => `<tr><td>${esc(h.id)}</td><td>${esc(h.phase)}</td><td>${esc(h.source)} / ${esc(h.dataClass)}</td><td>${esc(h.decision)} / ${esc(h.mode)}</td><td>${usd(h.fee)}</td><td><button data-remove-hook="${esc(h.id)}" aria-label="Remove ${esc(h.id)} hook">Remove</button></td></tr>`).join('')}</tbody></table></div>`
    : '<p class="empty-state">No hooks declared. Permissions and model context policies still apply.</p>';
  const events = sim.events
    .filter(
      e =>
        e.type === 'blocked' ||
        /permission|hook|gate|trust|redact/i.test(e.type) ||
        /permission|hook|context-policy/.test(e.message)
    )
    .slice(-80);
  $('permission-events').innerHTML = events.length
    ? table(
        ['Time', 'Agent', 'Event', 'Detail'],
        events.map(e => [sec(e.time), e.agent ?? 'system', e.type, e.message])
      )
    : '<p class="empty-state">No boundary events yet. Load the permission fixture or add labeled inputs and run the graph.</p>';
}
$('permission-agent').addEventListener('change', permissionFields);
$('permission-form').addEventListener('submit', event => {
  event.preventDefault();
  execute(() => {
    const id = $('permission-agent').value,
      grants = [...document.querySelectorAll('[data-grant]')]
        .filter(i => i.checked)
        .map(i => i.dataset.grant);
    load({
      ...flow,
      agents: flow.agents.map(a =>
        a.id === id
          ? { ...a, grants, modelBoundary: $('permission-boundary').value }
          : a
      ),
    });
    $('permission-agent').value = id;
    permissionFields();
  });
});
$('apply-trust').addEventListener('click', () => $('apply').click());
$('hook-form').addEventListener('submit', event => {
  event.preventDefault();
  execute(() => {
    const hook = {
      id: $('hook-id').value,
      phase: $('hook-phase').value,
      decision: $('hook-decision').value,
      source: $('hook-source').value,
      dataClass: $('hook-class').value,
      fee: Number($('hook-fee').value),
      replacementTokens: Number($('hook-tokens').value),
      mode: $('hook-mode').value,
      failurePolicy: $('hook-failure').value,
    };
    load({ ...flow, hooks: [...flow.hooks, hook] });
    $('hook-id').value = '';
  });
});
$('hook-list').addEventListener('click', event => {
  const button = event.target.closest('[data-remove-hook]');
  if (button)
    execute(() =>
      load({
        ...flow,
        hooks: flow.hooks.filter(h => h.id !== button.dataset.removeHook),
      })
    );
});
$('try-permissions').addEventListener('click', () =>
  execute(() => load(permissionScenario()))
);
function workflowDetail() {
  const item = workflowCatalog.find(w => w.id === $('workflow-select').value);
  if (!item) return;
  $('workflow-detail').innerHTML =
    `<h3>${esc(item.name)} · ${esc(item.coverage)}</h3><p>${esc(item.description)}</p><p><strong>Boundary:</strong> ${esc(item.limitation)}</p>`;
}
$('workflow-select').innerHTML = workflowCatalog
  .map(
    w =>
      `<option value="${esc(w.id)}">${esc(w.name)} · ${esc(w.coverage)}</option>`
  )
  .join('');
$('workflow-catalog').innerHTML = workflowCatalog
  .map(
    w =>
      `<section class="panel"><span class="eyebrow">${esc(w.coverage)}</span><h3>${esc(w.name)}</h3><p>${esc(w.description)}</p><p><strong>Not implied:</strong> ${esc(w.limitation)}</p>${typeof w.source === 'string' && w.source.startsWith('https://') ? `<a href="${esc(w.source)}" target="_blank" rel="noreferrer">Source or design reference ↗</a>` : `<p class="small muted">Repository reference: ${esc(w.source)}</p>`}<button data-workflow="${esc(w.id)}">Load ${esc(w.name)}</button></section>`
  )
  .join('');
$('workflow-select').addEventListener('change', workflowDetail);
workflowDetail();
$('load-workflow').addEventListener('click', () =>
  execute(() => load(workflow($('workflow-select').value)))
);
$('workflow-catalog').addEventListener('click', event => {
  const button = event.target.closest('[data-workflow]');
  if (!button) return;
  execute(() => {
    $('workflow-select').value = button.dataset.workflow;
    workflowDetail();
    load(workflow(button.dataset.workflow));
  });
});

function hookPhase() {
  const option = $('hook-decision').querySelector('option[value="redact"]');
  option.disabled = $('hook-phase').value === 'beforeTool';
  if (option.disabled && $('hook-decision').value === 'redact')
    $('hook-decision').value = 'deny';
}
$('hook-phase').addEventListener('change', hookPhase);
hookPhase();

function profileFields() {
  const agent = flow.agents.find(a => a.id === $('profile-agent').value);
  if (!agent) return;
  $('profile-model').value = agent.model;
  $('profile-effort').value = agent.effort;
  $('profile-window').value = agent.window;
  $('profile-reserve').value = agent.reserve;
  $('profile-reasoning').value = agent.reasoningTokens;
  $('profile-retention').value = agent.reasoningRetention;
  for (const input of document.querySelectorAll('[data-profile-price]'))
    input.value = agent.profile?.[input.dataset.profilePrice] ?? '';
}
$('profile-agent').addEventListener('change', profileFields);
$('profile-form').addEventListener('submit', event => {
  event.preventDefault();
  execute(() => {
    const id = $('profile-agent').value,
      profile = {};
    for (const input of document.querySelectorAll('[data-profile-price]'))
      if (input.value !== '')
        profile[input.dataset.profilePrice] = Number(input.value);
    const change = {
      model: $('profile-model').value,
      effort: $('profile-effort').value,
      window: Number($('profile-window').value),
      reserve: Number($('profile-reserve').value),
      reasoningTokens: Number($('profile-reasoning').value),
      reasoningRetention: Number($('profile-retention').value),
      profile,
    };
    load({
      ...flow,
      agents: flow.agents.map(a => (a.id === id ? { ...a, ...change } : a)),
    });
    $('profile-agent').value = id;
    profileFields();
  });
});
$('edit-algorithm-profile').addEventListener('click', () => {
  $('profile-agent').value = $('algorithm-profile').value;
  profileFields();
  showTab('timeline');
  $('profile-editor').open = true;
  $('profile-editor').scrollIntoView({ behavior: 'smooth', block: 'center' });
});
$('compare-algorithms').addEventListener('click', async () => {
  const generation = ++comparisonGeneration;
  try {
    for (const id of [
      'algorithm-items',
      'algorithm-workers',
      'algorithm-tool-tokens',
      'algorithm-team-size',
      'algorithm-batch-size',
    ])
      if (!$(id).checkValidity())
        throw new Error(`Invalid ${$(id).labels[0].textContent}`);
    const agent = flow.agents.find(a => a.id === $('algorithm-profile').value),
      agentOverrides = {};
    for (const key of [
      'window',
      'reserve',
      'prefix',
      'tools',
      'model',
      'effort',
      'reasoningTokens',
      'reasoningRetention',
      'profile',
    ])
      agentOverrides[key] = agent[key];
    const worker = flow.agents.find(
      a => a.id === $('algorithm-worker-profile').value
    );
    const workerProfile = worker
      ? Object.fromEntries(
          Object.keys(agentOverrides).map(key => [key, worker[key]])
        )
      : undefined;
    pause();
    const options = {
      workItems: Number($('algorithm-items').value),
      workers: Number($('algorithm-workers').value),
      toolTokens: Number($('algorithm-tool-tokens').value),
      teamSize: Number($('algorithm-team-size').value),
      batchSize: Number($('algorithm-batch-size').value),
      assignment: $('algorithm-assignment').value,
      itemDurations: Array.from(
        { length: Number($('algorithm-items').value) },
        (_, i) =>
          $('algorithm-durations').value === 'uneven' && i % 5 === 0
            ? 6000
            : 600
      ),
      policies: flow.policies,
      agentOverrides,
      workerProfile,
    };
    $('compare-algorithms').disabled = true;
    const rows = [];
    for (const strategy of Object.keys(strategyNames)) {
      $('algorithm-results').textContent =
        `Running ${strategyNames[strategy]} (${rows.length + 1} / ${Object.keys(strategyNames).length})…`;
      await new Promise(resolve => setTimeout(resolve, 0));
      if (generation !== comparisonGeneration) return;
      rows.push(
        ...compareOrchestrations({ ...options, strategies: [strategy] })
      );
    }
    lastAlgorithms = markOrchestrationFrontier(rows);
    $('error').hidden = true;
    $('algorithm-results').innerHTML =
      `<div class="table-wrap"><table><thead><tr><th>Strategy</th><th>Outcome</th><th>Agents</th><th>Model calls</th><th>Handoff tokens</th><th>Cost</th><th>Virtual time</th><th>Reasoning</th><th>Verified</th><th>Peak window</th><th>Trade-off</th><th></th></tr></thead><tbody>${lastAlgorithms.map((r, i) => `<tr><td>${esc(r.name)}</td><td>${esc(r.status)}</td><td>${num(r.agents)}</td><td>${num(r.requests)}</td><td>${num(r.handoffTokens)}</td><td>${usd(r.cost)}</td><td>${sec(r.time)}</td><td>${num(r.reasoning)}</td><td>${num(Array.isArray(r.verified) ? r.verified.length : r.verified)}</td><td>${(r.peak * 100).toFixed(1)}%</td><td>${r.frontier ? 'Frontier' : r.eligible ? 'Dominated' : 'Ineligible'}</td><td><button data-algorithm="${i}" aria-label="Adopt ${esc(r.name)}">Adopt</button></td></tr>`).join('')}</tbody></table></div><p class="small muted">The frontier compares eligible outcomes for the same declared evidence items. An optional worker override also applies to the single-actor strategy; coordinator and verifier retain the common profile. Adoption loads a candidate graph; it does not modify your production harness. Actual model quality and effort effects need independent evals.</p>`;
  } catch (e) {
    error(e.message);
  } finally {
    if (generation === comparisonGeneration)
      $('compare-algorithms').disabled = false;
  }
});
$('algorithm-results').addEventListener('click', event => {
  const button = event.target.closest('[data-algorithm]');
  if (!button) return;
  const candidate = lastAlgorithms[Number(button.dataset.algorithm)];
  execute(() => load(candidate.flow));
});

$('run-campaign').addEventListener('click', () =>
  execute(() => {
    pause();
    const campaign = runCampaign();
    lastCampaign = campaign;
    $('campaign-results').innerHTML = `${table(
      [
        'Candidate',
        'Completed cases',
        'Frontier cases',
        'Total spend',
        'Worst virtual time',
        'All cases completed',
      ],
      campaign.summary.map(row => [
        row.candidate,
        `${row.completed} / ${row.total}`,
        row.frontierCases,
        usd(row.totalCost),
        sec(row.worstTime),
        row.robust ? 'Yes' : 'No',
      ])
    )}${table(
      [
        'Workload',
        'Candidate',
        'Outcome',
        'Cost',
        'Time',
        'Evidence count',
        'Trade-off',
      ],
      campaign.runs.map(row => [
        row.workload,
        row.candidate,
        row.status,
        usd(row.cost),
        sec(row.time),
        row.verifiedCount,
        row.frontier ? 'Frontier' : row.eligible ? 'Dominated' : 'Ineligible',
      ])
    )}<p class="small muted">Failures stay in the report. Total spend includes incomplete work. Inspect individual workload results before choosing a harness.</p>`;
  })
);
