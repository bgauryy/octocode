// Key names and combos as WebDriver key actions. Pure.
import type { Key } from './page.mjs';

const NAMED: Record<string, string> = {
  Enter: '\uE007',
  Tab: '\uE004',
  Escape: '\uE00C',
  Esc: '\uE00C',
  Backspace: '\uE003',
  Delete: '\uE017',
  ArrowUp: '\uE013',
  ArrowDown: '\uE015',
  ArrowLeft: '\uE012',
  ArrowRight: '\uE014',
  Home: '\uE011',
  End: '\uE010',
  PageUp: '\uE00E',
  PageDown: '\uE00F',
  Insert: '\uE016',
  Space: ' ',
  Shift: '\uE008',
  Control: '\uE009',
  Ctrl: '\uE009',
  Alt: '\uE00A',
  Meta: '\uE03D',
  Command: '\uE03D',
};
const MODIFIERS = new Set([
  'Shift',
  'Control',
  'Ctrl',
  'Alt',
  'Meta',
  'Command',
]);

function keyValue(name: string): string {
  if (NAMED[name]) return NAMED[name];
  const fn = /^F([1-9]|1[0-2])$/.exec(name);
  if (fn) return String.fromCodePoint(0xe031 + Number(fn[1]) - 1);
  if (Array.from(name).length === 1) return name;
  throw new Error(
    `Unknown key ${JSON.stringify(name)}; use a single character, ${Object.keys(NAMED).join(', ')} or F1-F12, joined with + for combos (Control+A)`
  );
}

/** "Control+A" -> modifiers down, key down/up, modifiers up. */
export function keyCombo(combo: string): Key[] {
  const parts = combo.length > 1 ? combo.split('+').filter(Boolean) : [combo];
  if (!parts.length) throw new Error('press needs a key');
  const main = parts.at(-1) as string;
  const mods = parts.slice(0, -1);
  for (const mod of mods)
    if (!MODIFIERS.has(mod))
      throw new Error(
        `${JSON.stringify(mod)} is not a modifier (Shift, Control, Alt, Meta) in ${JSON.stringify(combo)}`
      );
  const down = mods.map(mod => ({
    type: 'keyDown' as const,
    value: keyValue(mod),
  }));
  const up = mods
    .toReversed()
    .map(mod => ({ type: 'keyUp' as const, value: keyValue(mod) }));
  return [
    ...down,
    { type: 'keyDown', value: keyValue(main) },
    { type: 'keyUp', value: keyValue(main) },
    ...up,
  ];
}

/** Text as key presses, one per code point. */
export const typeKeys = (text: string): Key[] =>
  Array.from(text).flatMap(char => [
    { type: 'keyDown' as const, value: char },
    { type: 'keyUp' as const, value: char },
  ]);
