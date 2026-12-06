import { closeSync, fstatSync, openSync, readSync } from 'node:fs';

export type ValueRange = {
  offset: number;
  length: number;
  type: 'array' | 'object' | 'string' | 'primitive';
};
export type JsonEvent = ValueRange & {
  kind: 'start' | 'end';
  path: string;
  depth: number;
  key?: string;
};
type Frame = Omit<JsonEvent, 'kind'> & {
  index: number;
  expect: string;
  member: string;
};
export type RowRange = { offset: number; length: number; index: number | null };
const encode = (key: string) => key.replace(/~/g, '~0').replace(/\//g, '~1');
export function validatePointer(pointer: string) {
  if (pointer && (!pointer.startsWith('/') || /~(?![01])/u.test(pointer)))
    throw new Error('Invalid JSON pointer');
}

// Validate a JSON value and emit its structural ranges. Values never accumulate in memory;
// only open containers and object keys do. Positional reads let nested scans share one fd.
export function* jsonEvents(
  fd: number,
  range = { offset: 0, length: fstatSync(fd).size }
): Generator<JsonEvent> {
  const stack: Frame[] = [],
    ready: JsonEvent[] = [];
  let rootDone = false,
    mode = '',
    start = range.offset,
    position = range.offset;
  let keyBytes: number[] | null = null,
    escaped = false,
    hex = 0;
  let primitiveState = '',
    literal = '',
    literalAt = 0;
  const fail: () => never = () => {
    throw new Error(`Invalid JSON near byte ${position}`);
  };
  const finish = (value: Omit<JsonEvent, 'kind'>, end: number) => {
    const parent = stack.at(-1);
    if (parent) {
      parent.expect = 'comma';
      if (parent.type === 'array') parent.index++;
    } else rootDone = true;
    ready.push({ ...value, kind: 'end', length: end - value.offset });
  };
  const token = (type: string, end: number, key?: string) => {
    const parent = stack.at(-1);
    if (type === '}' || type === ']') {
      if (
        !parent ||
        (parent.type === 'array' ? type !== ']' : type !== '}') ||
        !['comma', 'first'].includes(parent.expect)
      )
        fail();
      const value = stack.pop()!;
      finish(value, end);
      return;
    }
    if (type === ',') {
      if (!parent || parent.expect !== 'comma') fail();
      parent.expect = parent.type === 'array' ? 'value' : 'key';
      return;
    }
    if (type === ':') {
      if (!parent || parent.expect !== 'colon') fail();
      parent.expect = 'value';
      return;
    }
    if (parent?.type === 'object' && ['key', 'first'].includes(parent.expect)) {
      if (type !== 'string' || key === undefined) fail();
      parent.member = key;
      parent.expect = 'colon';
      return;
    }
    if (parent ? !['value', 'first'].includes(parent.expect) : rootDone) fail();
    const value: Omit<JsonEvent, 'kind'> = {
      offset: start,
      length: 0,
      type:
        type === '['
          ? 'array'
          : type === '{'
            ? 'object'
            : (type as 'string' | 'primitive'),
      path: parent
        ? `${parent.path}/${parent.type === 'array' ? parent.index : encode(parent.member)}`
        : '',
      depth: stack.length,
      ...(parent?.type === 'object' ? { key: parent.member } : {}),
    };
    ready.push({ ...value, kind: 'start' });
    if (type === '[' || type === '{')
      stack.push({ ...value, index: 0, expect: 'first', member: '' });
    else finish(value, end);
  };
  const primitiveByte = (b: number) => {
    const char = String.fromCharCode(b);
    if (literal) {
      if (literal[literalAt++] !== char) fail();
      return;
    }
    if (!primitiveState && 'tfn'.includes(char)) {
      literal = char === 't' ? 'true' : char === 'f' ? 'false' : 'null';
      literalAt = 1;
      return;
    }
    const digit = b >= 48 && b <= 57;
    if (!primitiveState && char === '-') {
      primitiveState = 'sign';
      return;
    }
    if (!primitiveState || primitiveState === 'sign') {
      if (!digit) fail();
      primitiveState = char === '0' ? 'zero' : 'integer';
      return;
    }
    if (primitiveState === 'integer' && digit) return;
    if (primitiveState === 'integer' || primitiveState === 'zero') {
      if (char === '.') {
        primitiveState = 'dot';
        return;
      }
      if (char === 'e' || char === 'E') {
        primitiveState = 'exponent';
        return;
      }
      fail();
    }
    if (primitiveState === 'dot') {
      if (!digit) fail();
      primitiveState = 'fraction';
      return;
    }
    if (primitiveState === 'fraction') {
      if (digit) return;
      if (char === 'e' || char === 'E') {
        primitiveState = 'exponent';
        return;
      }
      fail();
    }
    if (primitiveState === 'exponent' && (char === '+' || char === '-')) {
      primitiveState = 'exponentSign';
      return;
    }
    if (primitiveState === 'exponent' || primitiveState === 'exponentSign') {
      if (!digit) fail();
      primitiveState = 'exponentDigits';
      return;
    }
    if (primitiveState === 'exponentDigits' && digit) return;
    fail();
  };
  const endPrimitive = () => {
    if (
      literal
        ? literalAt !== literal.length
        : !['zero', 'integer', 'fraction', 'exponentDigits'].includes(
            primitiveState
          )
    )
      fail();
    mode = '';
    token('primitive', position);
  };
  const buffer = Buffer.alloc(Math.min(65536, range.length));
  const end = range.offset + range.length;
  while (position < end) {
    const n = readSync(
      fd,
      buffer,
      0,
      Math.min(buffer.length, end - position),
      position
    );
    if (!n) throw new Error('Capture changed while scanning JSON');
    for (let i = 0; i < n; i++, position++) {
      const b = buffer[i];
      if (mode === 'string') {
        if (keyBytes) keyBytes.push(b);
        if (hex) {
          if (!(
            (b >= 48 && b <= 57) ||
            (b >= 65 && b <= 70) ||
            (b >= 97 && b <= 102)
          ))
            fail();
          hex--;
          continue;
        }
        if (escaped) {
          escaped = false;
          if (b === 117) hex = 4;
          else if (![34, 92, 47, 98, 102, 110, 114, 116].includes(b)) fail();
          continue;
        }
        if (b === 92) {
          escaped = true;
          continue;
        }
        if (b < 32) fail();
        if (b === 34) {
          mode = '';
          token(
            'string',
            position + 1,
            keyBytes
              ? JSON.parse(Buffer.from(keyBytes).toString('utf8'))
              : undefined
          );
          keyBytes = null;
        }
      } else {
        if (mode === 'primitive') {
          if (![9, 10, 13, 32, 44, 93, 125].includes(b)) {
            primitiveByte(b);
            continue;
          }
          endPrimitive();
        }
        if (![9, 10, 13, 32].includes(b)) {
          start = position;
          if (b === 34) {
            mode = 'string';
            const parent = stack.at(-1);
            keyBytes =
              parent?.type === 'object' &&
              ['key', 'first'].includes(parent.expect)
                ? [34]
                : null;
          } else if ([123, 125, 91, 93, 44, 58].includes(b))
            token(String.fromCharCode(b), position + 1);
          else {
            mode = 'primitive';
            primitiveState = '';
            literal = '';
            literalAt = 0;
            primitiveByte(b);
          }
        }
      }
      while (ready.length) yield ready.shift()!;
    }
  }
  if (mode === 'primitive') endPrimitive();
  if (mode === 'string' || stack.length || !rootDone) fail();
  while (ready.length) yield ready.shift()!;
}

/** Array members are rows; other selections are one row. Ambiguous selected paths are refused. */
export async function* rowRanges(
  file: string,
  pointer = ''
): AsyncGenerator<RowRange> {
  validatePointer(pointer);
  const fd = openSync(file, 'r');
  let selected: JsonEvent | undefined,
    found = false;
  // The document's top level, named in a miss so the next pointer is not a guess.
  let rootType: string | undefined,
    members = 0;
  const names: string[] = [];
  try {
    for (const event of jsonEvents(fd)) {
      if (event.kind === 'start' && event.depth === 0) rootType = event.type;
      if (event.kind === 'start' && event.depth === 1) {
        members++;
        if (names.length < 10) names.push(event.path);
      }
      if (event.kind === 'start' && event.path === pointer) {
        if (found)
          throw new Error(
            'Select exactly one value with --pointer; duplicate selected paths are ambiguous'
          );
        selected = event;
        found = true;
      }
      if (event.kind === 'end' && selected) {
        if (
          selected.type === 'array' &&
          event.depth === selected.depth + 1 &&
          event.path.startsWith(`${pointer}/`)
        )
          yield {
            offset: event.offset,
            length: event.length,
            index: Number(event.path.slice(pointer.length + 1)),
          };
        else if (selected.type !== 'array' && event.path === pointer)
          yield { offset: event.offset, length: event.length, index: null };
      }
    }
    if (!found)
      throw new Error(
        `JSON pointer not found; the top level is ${
          rootType === 'array'
            ? `an array of ${members} rows: use pointer ""`
            : rootType === 'object'
              ? `an object with ${members} members: ${names.join(', ')}${members > names.length ? ', …' : ''}`
              : `a ${rootType ?? 'empty'} value: use pointer ""`
        }`
      );
  } finally {
    closeSync(fd);
  }
}

/** JSON.parse keeps the last duplicate object member, including a replaced ancestor of the pointer. */
export function selectedRange(fd: number, pointer: string): ValueRange {
  validatePointer(pointer);
  let selected: ValueRange | undefined;
  for (const event of jsonEvents(fd)) {
    if (
      event.kind === 'start' &&
      (event.path === pointer || pointer.startsWith(`${event.path}/`))
    )
      selected = undefined;
    if (event.kind === 'end' && event.path === pointer) selected = event;
  }
  if (!selected) throw new Error('JSON pointer not found');
  return selected;
}
