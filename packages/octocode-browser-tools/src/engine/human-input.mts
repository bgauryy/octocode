import type { Session } from './cdp-connection.mjs';
import type {
  InputEvent,
  KeyDefinition,
  ScrollOptions,
  TypingOptions,
} from './human-input-types.mjs';

// Trusted CDP keyboard and scroll sequences with configurable timing.
function rand(min: number, max: number) {
  return min + Math.random() * (max - min);
}
function randInt(min: number, max: number) {
  return Math.floor(rand(min, max + 1));
}

const NAMED_KEYS: Partial<Record<string, [number, string, string?]>> = {
  Enter: [13, 'Enter', '\r'],
  Tab: [9, 'Tab'],
  Escape: [27, 'Escape'],
  Backspace: [8, 'Backspace'],
  Insert: [45, 'Insert'],
  Delete: [46, 'Delete'],
  Space: [32, 'Space', ' '],
  ArrowUp: [38, 'ArrowUp'],
  ArrowDown: [40, 'ArrowDown'],
  ArrowLeft: [37, 'ArrowLeft'],
  ArrowRight: [39, 'ArrowRight'],
  Home: [36, 'Home'],
  End: [35, 'End'],
  PageUp: [33, 'PageUp'],
  PageDown: [34, 'PageDown'],
  ContextMenu: [93, 'ContextMenu'],
  F1: [112, 'F1'],
  F2: [113, 'F2'],
  F3: [114, 'F3'],
  F4: [115, 'F4'],
  F5: [116, 'F5'],
  F6: [117, 'F6'],
  F7: [118, 'F7'],
  F8: [119, 'F8'],
  F9: [120, 'F9'],
  F10: [121, 'F10'],
  F11: [122, 'F11'],
  F12: [123, 'F12'],
};
const MODIFIERS: Partial<Record<string, [number, number, string]>> = {
  Alt: [1, 18, 'AltLeft'],
  Control: [2, 17, 'ControlLeft'],
  Meta: [4, 91, 'MetaLeft'],
  Shift: [8, 16, 'ShiftLeft'],
};

/** CDP key fields for a named key (Enter, ArrowDown…) or one character. */
function keyDefinition(key: string): KeyDefinition {
  const named =
    NAMED_KEYS[
      key === ' '
        ? 'Space'
        : key === '\n'
          ? 'Enter'
          : key === '\t'
            ? 'Tab'
            : key
    ];
  if (named)
    return {
      key: named[1] === 'Space' ? ' ' : named[1],
      code: named[1],
      windowsVirtualKeyCode: named[0],
      text: named[2],
    };
  // One key event per code point, as the typing loops below iterate text.
  if (Array.from(key).length !== 1)
    throw new Error(
      `Unknown key ${JSON.stringify(key)}; use a character or one of ${Object.keys(NAMED_KEYS).join(', ')}`
    );
  const up = key.toUpperCase();
  const code =
    /[A-Z]/.test(up) && up.length === 1
      ? `Key${up}`
      : /\d/.test(key)
        ? `Digit${key}`
        : '';
  const vk = /[A-Z0-9]/.test(up) && up.length === 1 ? up.charCodeAt(0) : 0;
  return { key, code, windowsVirtualKeyCode: vk, text: key };
}

/** The key identity fields every key event repeats. */
function keyFields(def: KeyDefinition) {
  return {
    key: def.key,
    code: def.code,
    windowsVirtualKeyCode: def.windowsVirtualKeyCode,
  };
}

const EDITING_COMMANDS: Partial<Record<string, string>> = {
  a: 'selectAll',
  c: 'copy',
  x: 'cut',
  v: 'paste',
  z: 'undo',
  y: 'redo',
};

/** Press a key or combo ("Enter", "Control+A", "Shift+Tab"): array of {method, params, delayMs}. */
export function buildKeyPressEvents(combo: unknown): InputEvent[] {
  const text = String(combo);
  const parts =
    text === '+'
      ? ['+']
      : text.endsWith('++')
        ? [...text.slice(0, -2).split('+'), '+']
        : text.split('+');
  const main = parts.pop() ?? '';
  const mods = parts.map(m => {
    const key = m === 'Ctrl' ? 'Control' : m === 'Cmd' ? 'Meta' : m;
    const d = MODIFIERS[key];
    if (!d) throw new Error(`Unknown modifier ${m}`);
    return [key, d] as const;
  });
  let modifiers = 0;
  const heldModifiers = mods.reduce((s, [, d]) => s | d[0], 0);
  const def = keyDefinition(main);
  const printable = def.text && !(heldModifiers & (1 | 2 | 4));
  const lower = main.toLowerCase();
  const editingCommand =
    heldModifiers === 2 || heldModifiers === 4
      ? EDITING_COMMANDS[lower]
      : (heldModifiers === (2 | 8) || heldModifiers === (4 | 8)) &&
          lower === 'z'
        ? 'redo'
        : undefined;
  const ev = (type: string, p: Record<string, unknown>, delayMs = 15) => ({
    method: 'Input.dispatchKeyEvent',
    params: { type, modifiers, ...p },
    delayMs,
  });
  return [
    ...mods.map(([m, d]) => {
      modifiers |= d[0];
      return ev('rawKeyDown', {
        key: m,
        code: d[2],
        windowsVirtualKeyCode: d[1],
      });
    }),
    ev(
      printable ? 'keyDown' : 'rawKeyDown',
      {
        ...keyFields(def),
        ...(printable ? { text: def.text, unmodifiedText: def.text } : {}),
        ...(editingCommand ? { commands: [editingCommand] } : {}),
      },
      40
    ),
    ev('keyUp', keyFields(def)),
    ...mods.reverse().map(([m, d]) => {
      modifiers &= ~d[0];
      return ev('keyUp', { key: m, code: d[2], windowsVirtualKeyCode: d[1] });
    }),
  ];
}

function charKeyEvents(ch: string, delayMs: number): InputEvent[] {
  let def: KeyDefinition | null;
  try {
    def = keyDefinition(ch);
  } catch {
    def = null;
  }
  // Characters with no key mapping (emoji, combining marks) still need text input.
  if (!def)
    return [{ method: 'Input.insertText', params: { text: ch }, delayMs }];
  return [
    {
      method: 'Input.dispatchKeyEvent',
      params: {
        type: 'keyDown',
        ...keyFields(def),
        text: def.text,
        unmodifiedText: def.text,
      },
      delayMs: 10,
    },
    {
      method: 'Input.dispatchKeyEvent',
      params: { type: 'keyUp', ...keyFields(def) },
      delayMs,
    },
  ];
}

/** WPM-paced typing with occasional typo+backspace correction: array of {method, params, delayMs}. */
export function buildTypingEvents(
  text: string,
  opts: TypingOptions = {}
): InputEvent[] {
  if (opts.instant)
    return Array.from(text).flatMap(ch =>
      charKeyEvents(ch, 0).map(event => ({ ...event, delayMs: 0 }))
    );
  const {
    wpmBase = 60,
    wpmVariance = 20,
    mistakeChance = 0.02,
    burstSize = [3, 7],
    burstPauseMs = [100, 300],
  } = opts;

  const msPerChar = () => {
    const wpm = wpmBase + rand(-wpmVariance, wpmVariance);
    return (60000 / wpm / 5) * rand(0.7, 1.5);
  };

  const events: InputEvent[] = [];
  let burst = 0;
  const burstMax = randInt(burstSize[0], burstSize[1]);

  for (const ch of text) {
    if (/[a-z]/i.test(ch) && Math.random() < mistakeChance) {
      const wrongChar = String.fromCharCode(
        ch.charCodeAt(0) + (ch.toLowerCase() === 'a' ? 1 : -1)
      );
      events.push(...charKeyEvents(wrongChar, msPerChar()));
      events.push(
        ...buildKeyPressEvents('Backspace').map(e => ({
          ...e,
          delayMs: rand(120, 300),
        }))
      );
    }
    events.push(...charKeyEvents(ch, msPerChar()));

    burst++;
    if (burst >= burstMax) {
      events[events.length - 1].delayMs += rand(
        burstPauseMs[0],
        burstPauseMs[1]
      );
      burst = 0;
    }
  }

  return events;
}

/** Wheel-based scroll at (x, y) by deltaY: array of {method, params, delayMs}. */
export function buildScrollEvents(
  x: number,
  y: number,
  deltaY: number,
  opts: ScrollOptions = {}
): InputEvent[] {
  if (!Number.isFinite(deltaY))
    throw new Error('scroll needs a finite numeric distance');
  // Chrome owns the scroll distance. Do not allocate work proportional to caller pixels.
  const { steps = 1, stepDelayMs = [30, 80] } = opts;
  if (!Number.isSafeInteger(steps) || steps < 1)
    throw new Error('scroll steps must be a positive safe integer');
  if (deltaY === 0) return [];
  const events: InputEvent[] = [];
  const perStep = deltaY / steps;
  let dispatched = 0;
  for (let i = 0; i < steps; i++) {
    const distance = i === steps - 1 ? deltaY - dispatched : perStep;
    dispatched += distance;
    events.push({
      method: 'Input.dispatchMouseEvent',
      params: { type: 'mouseWheel', x, y, deltaX: 0, deltaY: distance },
      delayMs: rand(stepDelayMs[0], stepDelayMs[1]),
    });
  }
  return events;
}

/** Execute a built event sequence against a live cdp session, awaiting each event's delay. */
export async function runEventSequence(cdp: Session, events: InputEvent[]) {
  for (const ev of events) {
    await cdp.send(ev.method, ev.params);
    if (ev.delayMs > 0) await new Promise(r => setTimeout(r, ev.delayMs));
  }
}
