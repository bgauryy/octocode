import test from 'node:test';
import assert from 'node:assert/strict';
import vm from 'node:vm';
import {
  buildKeyPressEvents,
  buildScrollEvents,
  buildTypingEvents,
} from '../../dist/engine/human-input.mjs';
import { readSteps } from '../../dist/engine/cdp-checks/dom-config.mjs';
import { validatePlan } from '../../dist/engine/cdp-checks/browser-execute.mjs';

test('keyboard aliases emit canonical DOM modifier key identities and editing commands', () => {
  for (const [alias, canonical] of [
    ['Ctrl', 'Control'],
    ['Cmd', 'Meta'],
  ]) {
    const events = buildKeyPressEvents(`${alias}+a`);
    assert.equal(events[0].params.key, canonical);
    assert.equal(events.at(-1).params.key, canonical);
    assert.deepEqual(events[1].params.commands, ['selectAll']);
  }
  assert.deepEqual(buildKeyPressEvents('Meta+c')[1].params.commands, ['copy']);
  assert.deepEqual(buildKeyPressEvents('Control+c')[1].params.commands, [
    'copy',
  ]);
  assert.deepEqual(buildKeyPressEvents('Meta+Shift+z')[2].params.commands, [
    'redo',
  ]);
  assert.equal(buildKeyPressEvents('Meta+k')[1].params.commands, undefined);
});

test('modifier masks follow each press and release rather than remaining latched', () => {
  const events = buildKeyPressEvents('Control+Shift+Tab');
  assert.deepEqual(
    events.map(event => [
      event.params.type,
      event.params.key,
      event.params.modifiers,
    ]),
    [
      ['rawKeyDown', 'Control', 2],
      ['rawKeyDown', 'Shift', 2 | 8],
      ['rawKeyDown', 'Tab', 2 | 8],
      ['keyUp', 'Tab', 2 | 8],
      ['keyUp', 'Shift', 2],
      ['keyUp', 'Control', 0],
    ]
  );
});

test('the plus character can be pressed alone or as the last key in a chord', () => {
  for (const combo of ['+', 'Control++']) {
    const events = buildKeyPressEvents(combo);
    const key = events.filter(event => event.params.key === '+');
    assert.equal(key.length, 2);
    assert.equal(key.at(-1).params.type, 'keyUp');
  }
  assert.throws(() => buildKeyPressEvents('Control+'), /Unknown key/);
});

test('wheel sequences preserve the requested signed distance even at random extremes', () => {
  for (const random of [0, 1]) {
    // Isolate the emitted function's random source without mutating process-global Math.
    const math = Object.create(Math);
    math.random = () => random;
    const scroll = vm.runInNewContext(`(${buildScrollEvents.toString()})`, {
      Math: math,
      rand: (min, max) => min + random * (max - min),
    });
    for (const distance of [-250, -1, 0, 1, 250]) {
      const events = scroll(10, 20, distance);
      const actual = events.reduce(
        (sum, event) => sum + event.params.deltaY,
        0
      );
      assert.equal(actual, distance);
      assert.ok(
        events.every(
          event => Math.sign(event.params.deltaY) === Math.sign(distance)
        )
      );
    }
  }
});

test('instant typing preserves Unicode text and pairs each key press with release', () => {
  const text = 'Aλ🙂';
  const events = buildTypingEvents(text, { instant: true });
  assert.equal(
    events
      .filter(event => event.params.type === 'keyDown')
      .map(event => event.params.text)
      .join(''),
    text
  );
  assert.equal(
    events.filter(event => event.params.type === 'keyDown').length,
    events.filter(event => event.params.type === 'keyUp').length
  );
  assert.ok(events.every(event => event.delayMs === 0));
});

test('invalid scroll distances fail before direct or plan browser execution', () => {
  for (const value of ['not-a-number', Infinity, -Infinity, NaN]) {
    const step = { action: 'scroll', selector: '#pane', value };
    assert.throws(() => readSteps({ steps: [step] }, ''), /scroll.*finite/i);
    assert.throws(
      () => validatePlan({ steps: [{ op: 'act', ...step }] }),
      typeof value === 'number'
        ? /value needs text, a number or boolean/
        : /scroll.*finite/i
    );
  }
});

test('a default wheel sequence has bounded work independent of requested distance', () => {
  for (const distance of [10000, Number.MAX_VALUE]) {
    const events = buildScrollEvents(0, 0, distance);
    assert.equal(events.length, 1);
    assert.equal(events[0].params.deltaY, distance);
  }
});
