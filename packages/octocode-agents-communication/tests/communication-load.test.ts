import { test } from 'node:test';
import { handoffs } from './quality/handoffs.ts';

test('concurrent MCP pairs deliver, correlate and acknowledge every request exactly once', async t => {
  t.diagnostic(JSON.stringify(await handoffs(t, 4, 25)));
});
