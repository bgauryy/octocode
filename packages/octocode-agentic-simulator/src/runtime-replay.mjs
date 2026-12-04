import { Simulator } from './engine.mjs';

/**
 * Replay captured, normalized transitions on a declared graph. Runtime IDs
 * must be mapped to graph task and agent IDs by the capture adapter.
 * @param {any} flow
 * @param {{types: string[], transitions: {type: string, task?: string, agent?: string}[]}} capture
 */
export function replayRuntime(flow, capture) {
  if (
    !Array.isArray(capture?.types) ||
    !capture.types.length ||
    !Array.isArray(capture.transitions) ||
    !capture.transitions.length
  )
    throw new Error(
      'Replay requires selected event types and captured transitions'
    );
  const types = new Set(capture.types);
  for (const event of capture.transitions)
    if (!event || !types.has(event.type))
      throw new Error('Captured transition must use a selected event type');

  const sim = new Simulator(flow).run();
  const actual = sim.events
    .filter(event => types.has(event.type))
    .map(({ type, task, agent }) => ({
      type,
      task: task ?? null,
      agent: agent ?? null,
    }));
  const expected = capture.transitions;
  for (
    let index = 0;
    index < Math.max(actual.length, expected.length);
    index++
  ) {
    const a = actual[index],
      e = expected[index];
    if (
      !a ||
      !e ||
      a.type !== e.type ||
      a.task !== (e.task ?? null) ||
      a.agent !== (e.agent ?? null)
    )
      return {
        match: false,
        status: sim.status,
        index,
        expected: e ?? null,
        actual: a ?? null,
      };
  }
  return { match: true, status: sim.status, compared: actual.length };
}
