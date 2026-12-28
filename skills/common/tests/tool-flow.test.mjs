import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { buildToolFlow, PRESENTATION, PROVE_HEADING, RESEARCH_LOOP, RESEARCH_SKILL, researchLoop, withRoutingHint, ROUTE_HEADING, routeTable, THINK_HEADING, TOOL_FLOW, withRouteTable } from '../tool-flow.mjs';

const routes = [
  { needs: ['localFetch'], text: '- known file → localFetch\n' },
  { needs: [], text: '- command output, git state → shell (§5)\n' },
  { needs: ['a', 'b'], text: '- x | y → a → b\n' },
];

test('renders one row per served route with the tools it needs listed', () => {
  assert.deepEqual(routeTable(routes), [
    '| Route (server instructions) | Served when listed |',
    '|---|---|',
    '| known file → localFetch | `localFetch` |',
    '| command output, git state → shell (§5) | always |',
    '| x \\| y → a → b | `a`, `b` |',
  ]);
});

test('replaces only the first table under the route heading, idempotently', () => {
  const guide = ['intro', '', ROUTE_HEADING, '', 'Prose.', '', '| old | table |', '|---|---|', '| a | b |', '', 'After.', '', '## Shape', '', '| keep | me |'].join('\n');
  const once = withRouteTable(guide, routes);
  assert.equal(withRouteTable(once, routes), once);
  assert.match(once, /Prose\.\n\n\| Route \(server instructions\)/);
  assert.match(once, /\| x \\\| y → a → b \| `a`, `b` \|\n\nAfter\./);
  assert.match(once, /## Shape\n\n\| keep \| me \|$/);
  assert.throws(() => withRouteTable('no heading', routes), /no "## Route/);
  assert.throws(() => withRouteTable(`${ROUTE_HEADING}\n\n## Next\n\n| t |`, routes), /No table/);
});

test('the skill offers exact names before discovery, once, with a safe regeneration boundary', () => {
  const { researchRouting: { lead: prefix, routes: hints }, tools } = JSON.parse(readFileSync(PRESENTATION, 'utf8'));
  const researchRouting = `${prefix} ${hints.map(route => route.text).join(', ')}.`;
  const skill = readFileSync(RESEARCH_SKILL, 'utf8');
  const lead = skill.split('## Research loop')[0];
  for (const { name } of tools) assert.ok(lead.includes(name), name);
  assert.equal(lead.split(researchRouting).length, 2);
  assert.equal(withRoutingHint(skill, researchRouting), skill);
  assert.throws(() => withRoutingHint('unmarked text', researchRouting));
  assert.throws(() => withRoutingHint(skill + skill, researchRouting));
  assert.throws(() => withRoutingHint(skill, ''));
});

test('the checked-in guide lists exactly the routes core serves', () => {
  const served = JSON.parse(readFileSync(PRESENTATION, 'utf8')).instructions.routes;
  const guide = readFileSync(TOOL_FLOW, 'utf8');
  for (const row of routeTable(served).slice(2)) assert.ok(guide.includes(`${row}\n`), row);
  assert.equal(buildToolFlow({ check: true }).stale, false);
});

test('the research loop carries the served lead, steps and Prove section, nothing else', () => {
  const head = 'Octocode: title.\nClaims come from replies.\n\n## Think before calling\n1. Frame.\n2. Stop.\n\n## Route\n';
  const body = '\n## Replies\n- Rows.\n\n## Prove\nRead the deciding span.';
  const loop = researchLoop({ head, body });
  assert.match(loop, /^Load before the first tool call /);
  assert.match(loop, /\n# Research loop\n\nClaims come from replies\.\n\n## Think before calling\n1\. Frame\.\n2\. Stop\.\n\n## Prove\nRead the deciding span\.\n$/);
  assert.doesNotMatch(loop, /## Route|## Replies|Octocode: title/);
  assert.throws(() => researchLoop({ head: 'Title.\nLead.', body }), /no "## Think before calling"/);
  assert.throws(() => researchLoop({ head: head.replace('Claims come from replies.', ''), body }), /no lead under its title/);
  assert.throws(() => researchLoop({ head, body: '## Replies' }), /no "## Prove"/);
});

test('the checked-in research loop is the one core serves', () => {
  const { instructions } = JSON.parse(readFileSync(PRESENTATION, 'utf8'));
  const loop = readFileSync(RESEARCH_LOOP, 'utf8');
  assert.equal(loop, researchLoop(instructions));
  for (const { text } of instructions.tips) assert.equal(loop.split(text.trim()).length, 2);
  for (const heading of [THINK_HEADING, PROVE_HEADING]) assert.ok(loop.includes(`\n${heading}\n`), heading);
});
