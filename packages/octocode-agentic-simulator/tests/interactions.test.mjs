import { test } from 'node:test';
import assert from 'node:assert/strict';
import { Simulator } from '../src/engine.mjs';

test('144 combinations preserve trust boundaries through memory and handoffs with exact costs', () => {
  let cases = 0;
  for (const cache of ['off', 'agent', 'shared'])
    for (const compact of ['off', 'mask', 'summary'])
      for (const modelBoundary of ['local', 'external'])
        for (const allowExternalContext of [false, true])
          for (const allowPrivateModel of [false, true])
            for (const mode of ['brief', 'full']) {
              const sim = new Simulator({
                version: 1,
                name: 'Interacting boundaries',
                agents: [
                  {
                    id: 'a',
                    grants: ['localRead', 'externalRead', 'write', 'egress'],
                  },
                  {
                    id: 'b',
                    modelBoundary,
                    grants: ['localRead', 'externalRead', 'write', 'egress'],
                  },
                ],
                policies: {
                  cache,
                  compact,
                  allowExternalContext,
                  allowPrivateModel,
                  memoryWriteFee: 0.002,
                  memoryReadFee: 0.001,
                },
                hooks: [
                  {
                    id: 'audit',
                    phase: 'beforeModel',
                    mode: 'observe',
                    decision: 'deny',
                    fee: 0.0003,
                  },
                ],
                nodes: [
                  {
                    id: 'read',
                    type: 'tool',
                    agent: 'a',
                    tokens: 1000,
                    source: 'external',
                    dataClass: 'private',
                    evidence: ['fact'],
                  },
                  {
                    id: 'store',
                    type: 'memoryWrite',
                    agent: 'a',
                    memoryKey: 'record',
                    tokens: 200,
                    after: ['read'],
                  },
                  {
                    id: 'recall',
                    type: 'memoryRead',
                    agent: 'b',
                    memoryKey: 'record',
                    after: ['store'],
                  },
                  {
                    id: 'send',
                    type: 'message',
                    agent: 'a',
                    to: 'b',
                    mode,
                    tokens: 200,
                    after: ['recall'],
                  },
                  {
                    id: 'model',
                    type: 'llm',
                    agent: 'b',
                    output: 100,
                    after: ['send'],
                  },
                  {
                    id: 'verify',
                    type: 'verify',
                    agent: 'b',
                    requires: ['fact'],
                    after: ['model'],
                  },
                ],
              }).run();
              const permitted =
                allowExternalContext &&
                (modelBoundary === 'local' || allowPrivateModel);
              assert.equal(sim.status, permitted ? 'complete' : 'blocked');
              assert.equal(sim.metrics.requests, permitted ? 1 : 0);
              assert.equal(sim.metrics.memoryHits, 1);
              assert.equal(sim.metrics.hookCalls, 1);
              const ledger = sim.events
                .filter(e => ['usage', 'service-cost', 'hook'].includes(e.type))
                .reduce((sum, e) => sum + e.cost, 0);
              assert.ok(Math.abs(ledger - sim.metrics.cost) < 1e-12);
              assert.ok(
                Math.abs(
                  sim.metrics.modelCost +
                    sim.metrics.memoryCost +
                    sim.metrics.toolCost +
                    sim.metrics.hookCost -
                    sim.metrics.cost
                ) < 1e-12
              );
              assert.equal(sim.active.length, 0);
              assert.equal(sim.reserved, 0);
              cases++;
            }
  assert.equal(cases, 144);
});
