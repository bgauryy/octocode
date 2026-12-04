import assert from 'node:assert/strict';
import { test } from 'node:test';
import { Simulator } from '../src/engine.mjs';

for (const [prefixLayout, operation, expected] of [
  ['toolsFirst', 'system', 800],
  ['systemFirst', 'tools', 1000],
  ['toolsFirst', 'tools', 0],
  ['systemFirst', 'system', 0],
]) {
  test(`${prefixLayout}: changing ${operation} invalidates only the matching suffix`, () => {
    const sim = new Simulator({
      version: 1,
      name: 'Prefix boundaries',
      agents: [{ id: 'a', prefixLayout, prefix: 1000, tools: 800 }],
      nodes: [
        { id: 'first', agent: 'a', type: 'llm' },
        { id: 'edit', agent: 'a', type: 'cache', operation, after: ['first'] },
        { id: 'second', agent: 'a', type: 'llm', after: ['edit'] },
      ],
    }).run();
    const first = sim.spans.find(span => span.task === 'first');
    const second = sim.spans.find(span => span.task === 'second');
    assert.equal(second.hit, expected);
    assert.equal(second.input, first.input + first.output);
  });
}

test('cache affinity uses a live prefix without overriding explicit priority', () => {
  for (const priority of [0, 5]) {
    const sim = new Simulator({
      version: 1,
      name: 'Cache affinity',
      policies: {
        cache: 'shared',
        cacheTtl: 1000,
        concurrency: 1,
        scheduler: 'cacheAffinity',
      },
      agents: [
        { id: 'seed', prefixLayout: 'toolsFirst' },
        { id: 'cold', prefixLayout: 'toolsFirst', toolKey: 'other' },
        { id: 'reuse', prefixLayout: 'toolsFirst' },
      ],
      nodes: [
        { id: 'seed', agent: 'seed', type: 'llm' },
        { id: 'cold', agent: 'cold', type: 'llm', after: ['seed'], priority },
        { id: 'reuse', agent: 'reuse', type: 'llm', after: ['seed'] },
      ],
    }).run();
    assert.deepEqual(
      sim.spans.map(span => span.task),
      priority ? ['seed', 'cold', 'reuse'] : ['seed', 'reuse', 'cold']
    );
    assert.equal(sim.metrics.cached, priority ? 0 : 1500);
  }
});
