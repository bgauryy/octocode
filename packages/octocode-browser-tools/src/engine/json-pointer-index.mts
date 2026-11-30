// Disk-backed JSON pointer rendering. Pages preserve JSON.stringify(value, null, 2)
// while memory follows nesting and object keys, rather than selected string/value bytes.
import {
  closeSync,
  createReadStream,
  existsSync,
  fstatSync,
  mkdirSync,
  openSync,
  readFileSync,
  readSync,
  renameSync,
  rmSync,
  writeFileSync,
  writeSync,
} from 'node:fs';
import { createHash, randomUUID } from 'node:crypto';
import { join } from 'node:path';
import {
  jsonEvents,
  selectedRange,
  type ValueRange,
} from './json-array-stream.mjs';
import { packageTmpDir } from './engine-io.mjs';

export const JSON_INDEX_BLOCK_BYTES = 65536;
const hash = (value: string | Buffer) =>
  createHash('sha256').update(value).digest('hex');
export async function fileDigest(file: string) {
  const digest = createHash('sha256');
  for await (const block of createReadStream(file)) digest.update(block);
  return digest.digest('hex');
}
type Identity = {
  version: number;
  file: string;
  pointer: string;
  sha256: string;
};
type Metadata = Identity & {
  units: number;
  bytes: number;
  blocksSha256: string;
};

function writeAll(fd: number, bytes: Buffer) {
  for (let at = 0; at < bytes.length;)
    at += writeSync(fd, bytes, at, bytes.length - at);
}
function readAt(fd: number, offset: number, length: number) {
  const bytes = Buffer.alloc(length);
  for (let at = 0; at < length;) {
    const n = readSync(fd, bytes, at, length - at, offset + at);
    if (!n) throw new Error('JSON pointer index changed; restart the query');
    at += n;
  }
  return bytes;
}

class Writer {
  private block = Buffer.alloc(JSON_INDEX_BLOCK_BYTES);
  private used = 0;
  private digest = createHash('sha256');
  bytes = 0;
  constructor(
    private value: number,
    private blocks: number
  ) {}
  write(text: string) {
    // Keys can be large too; encode them in bounded pieces without changing UTF-16 units.
    for (let at = 0; at < text.length; at += JSON_INDEX_BLOCK_BYTES / 2) {
      const bytes = Buffer.from(
        text.slice(at, at + JSON_INDEX_BLOCK_BYTES / 2),
        'utf16le'
      );
      for (let offset = 0; offset < bytes.length;) {
        const size = Math.min(
          bytes.length - offset,
          this.block.length - this.used
        );
        bytes.copy(this.block, this.used, offset, offset + size);
        this.used += size;
        offset += size;
        if (this.used === this.block.length) this.flush();
      }
    }
  }
  private flush() {
    if (!this.used) return;
    const value = this.block.subarray(0, this.used);
    writeAll(this.value, value);
    const digest = Buffer.from(hash(value), 'hex');
    writeAll(this.blocks, digest);
    this.digest.update(digest);
    this.bytes += this.used;
    this.used = 0;
  }
  finish() {
    this.flush();
    return this.digest.digest('hex');
  }
}

function* sourceText(fd: number, range: { offset: number; length: number }) {
  const decoder = new TextDecoder('utf-8', { ignoreBOM: true });
  const buffer = Buffer.alloc(Math.min(JSON_INDEX_BLOCK_BYTES, range.length));
  for (let at = 0; at < range.length;) {
    const n = readSync(
      fd,
      buffer,
      0,
      Math.min(buffer.length, range.length - at),
      range.offset + at
    );
    if (!n) throw new Error('Capture changed while rendering JSON');
    at += n;
    yield decoder.decode(buffer.subarray(0, n), { stream: true });
  }
  yield decoder.decode();
}

/** Decode JSON escapes incrementally, then apply well-formed JSON.stringify string escaping. */
function renderString(fd: number, range: ValueRange, writer: Writer) {
  writer.write('"');
  let escaped = false,
    unicode = '',
    digits = 0,
    high = '',
    output = '';
  const append = (text: string) => {
    output += text;
    if (output.length >= JSON_INDEX_BLOCK_BYTES / 2) {
      writer.write(output);
      output = '';
    }
  };
  const emit = (unit: string) => {
    const code = unit.charCodeAt(0);
    if (high) {
      if (code >= 0xdc00 && code <= 0xdfff) {
        append(high + unit);
        high = '';
        return;
      }
      append(`\\u${high.charCodeAt(0).toString(16).padStart(4, '0')}`);
      high = '';
    }
    if (code >= 0xd800 && code <= 0xdbff) high = unit;
    else if ((code >= 0xdc00 && code <= 0xdfff) || code < 32) {
      const short: Record<number, string> = {
        8: '\\b',
        9: '\\t',
        10: '\\n',
        12: '\\f',
        13: '\\r',
      };
      append(short[code] ?? `\\u${code.toString(16).padStart(4, '0')}`);
    } else append(unit === '"' || unit === '\\' ? `\\${unit}` : unit);
  };
  for (const text of sourceText(fd, {
    offset: range.offset + 1,
    length: range.length - 2,
  })) {
    for (let i = 0; i < text.length; i++) {
      const unit = text[i];
      if (digits) {
        unicode += unit;
        if (!--digits) emit(String.fromCharCode(parseInt(unicode, 16)));
      } else if (escaped) {
        escaped = false;
        if (unit === 'u') {
          digits = 4;
          unicode = '';
        } else
          emit(
            (
              { b: '\b', f: '\f', n: '\n', r: '\r', t: '\t' } as Record<
                string,
                string
              >
            )[unit] ?? unit
          );
      } else if (unit === '\\') escaped = true;
      else emit(unit);
    }
  }
  if (high) append(`\\u${high.charCodeAt(0).toString(16).padStart(4, '0')}`);
  writer.write(output);
  writer.write('"');
}

function* children(fd: number, range: ValueRange) {
  for (const event of jsonEvents(fd, range))
    if (event.kind === 'end' && event.depth === 1) yield event;
}
const integerKey = (key: string) => {
  const n = Number(key);
  return Number.isInteger(n) && n >= 0 && n < 2 ** 32 - 1 && String(n) === key
    ? n
    : undefined;
};
function render(fd: number, range: ValueRange, writer: Writer, depth = 0) {
  if (range.type === 'string') {
    renderString(fd, range, writer);
    return;
  }
  if (range.type === 'primitive') {
    for (const text of sourceText(fd, range)) writer.write(text);
    return;
  }
  const object = range.type === 'object';
  const members = new Map<string, ValueRange>();
  if (object)
    for (const child of children(fd, range)) members.set(child.key!, child);
  // Updating a duplicate retains its first insertion position, as JSON.parse does.
  const keys = [...members.keys()];
  keys.sort((a, b) => {
    const an = integerKey(a),
      bn = integerKey(b);
    return an === undefined
      ? bn === undefined
        ? 0
        : 1
      : bn === undefined
        ? -1
        : an - bn;
  });
  writer.write(object ? '{' : '[');
  let count = 0;
  function* objectRows() {
    for (const key of keys) yield { ...members.get(key)!, key };
  }
  const rows = object ? objectRows() : children(fd, range);
  for (const child of rows) {
    writer.write(`${count++ ? ',' : ''}\n${'  '.repeat(depth + 1)}`);
    if (object) writer.write(`${JSON.stringify(child.key)}: `);
    render(fd, child, writer, depth + 1);
  }
  if (count) writer.write(`\n${'  '.repeat(depth)}`);
  writer.write(object ? '}' : ']');
}

function metadata(index: string, identity: Identity): Metadata | undefined {
  try {
    const saved = JSON.parse(readFileSync(join(index, 'index.json'), 'utf8'));
    const { checksum, ...value } = saved;
    if (checksum !== hash(JSON.stringify(value))) return undefined;
    for (const [key, expected] of Object.entries(identity))
      if (value[key] !== expected) return undefined;
    if (
      !Number.isSafeInteger(value.units) ||
      value.units < 0 ||
      value.bytes !== value.units * 2 ||
      !/^[a-f0-9]{64}$/.test(value.blocksSha256)
    )
      return undefined;
    const fd = openSync(join(index, 'value.utf16'), 'r');
    try {
      if (fstatSync(fd).size !== value.bytes) return undefined;
    } finally {
      closeSync(fd);
    }
    return value;
  } catch {
    return undefined;
  }
}

async function prepare(file: string, pointer: string, sha256: string) {
  const identity = { version: 1, file, pointer, sha256 };
  const parent = join(packageTmpDir(), 'json-pointer-index');
  const index = join(parent, hash(JSON.stringify(identity)));
  let info = metadata(index, identity);
  if (info) return { index, info };
  mkdirSync(parent, { recursive: true, mode: 0o700 });
  const staging = `${index}-${randomUUID()}`;
  mkdirSync(staging, { mode: 0o700 });
  try {
    const input = openSync(file, 'r'),
      output = openSync(join(staging, 'value.utf16'), 'wx', 0o600),
      blocks = openSync(join(staging, 'blocks.bin'), 'wx', 0o600);
    try {
      const writer = new Writer(output, blocks);
      render(input, selectedRange(input, pointer), writer);
      const blocksSha256 = writer.finish();
      info = {
        ...identity,
        units: writer.bytes / 2,
        bytes: writer.bytes,
        blocksSha256,
      };
    } finally {
      closeSync(input);
      closeSync(output);
      closeSync(blocks);
    }
    if ((await fileDigest(file)) !== sha256)
      throw new Error('Capture changed while rendering JSON');
    writeFileSync(
      join(staging, 'index.json'),
      JSON.stringify({ ...info, checksum: hash(JSON.stringify(info)) }),
      { mode: 0o600 }
    );
    // A broken final directory is not a published index. Keep competing builders' unique staging dirs intact.
    if (existsSync(index) && !metadata(index, identity))
      rmSync(index, { recursive: true, force: true });
    try {
      renameSync(staging, index);
    } catch (error) {
      const winner = metadata(index, identity);
      if (!winner) throw error;
      info = winner;
    }
    return { index, info };
  } finally {
    rmSync(staging, { recursive: true, force: true });
  }
}

/** Read only verified blocks around one UTF-16 page; the caller separately verifies the original source digest. */
export async function jsonPointerWindow(
  file: string,
  pointer: string,
  sha256: string,
  offset: number,
  length: number
) {
  const { index, info } = await prepare(file, pointer, sha256);
  if (offset > info.units) throw new Error('Offset exceeds selected value');
  const hashesFile = join(index, 'blocks.bin');
  if ((await fileDigest(hashesFile)) !== info.blocksSha256)
    throw new Error('JSON pointer offset index changed; restart the query');
  const start = Math.max(0, offset - 1),
    end = Math.min(info.units, offset + length + 1);
  const firstBlock = Math.floor((start * 2) / JSON_INDEX_BLOCK_BYTES),
    lastBlock = Math.floor(
      Math.max(start * 2, end * 2 - 1) / JSON_INDEX_BLOCK_BYTES
    );
  const chunks: Buffer[] = [];
  const fd = openSync(join(index, 'value.utf16'), 'r'),
    hashes = openSync(hashesFile, 'r');
  try {
    if (fstatSync(fd).size !== info.bytes)
      throw new Error('JSON pointer index changed; restart the query');
    if (
      fstatSync(hashes).size !==
      Math.ceil(info.bytes / JSON_INDEX_BLOCK_BYTES) * 32
    )
      throw new Error('JSON pointer offset index changed; restart the query');
    for (
      let block = firstBlock;
      block <= lastBlock && block * JSON_INDEX_BLOCK_BYTES < info.bytes;
      block++
    ) {
      const bytes = readAt(
        fd,
        block * JSON_INDEX_BLOCK_BYTES,
        Math.min(
          JSON_INDEX_BLOCK_BYTES,
          info.bytes - block * JSON_INDEX_BLOCK_BYTES
        )
      );
      if (hash(bytes) !== readAt(hashes, block * 32, 32).toString('hex'))
        throw new Error('JSON pointer index changed; restart the query');
      chunks.push(bytes);
    }
  } finally {
    closeSync(fd);
    closeSync(hashes);
  }
  const text = Buffer.concat(chunks)
    .subarray(
      start * 2 - firstBlock * JSON_INDEX_BLOCK_BYTES,
      end * 2 - firstBlock * JSON_INDEX_BLOCK_BYTES
    )
    .toString('utf16le');
  const at = offset - start;
  if (
    offset &&
    /[\uDC00-\uDFFF]/u.test(text[at] ?? '') &&
    /[\uD800-\uDBFF]/u.test(text[at - 1] ?? '')
  )
    throw new Error('Offset splits a Unicode surrogate pair');
  let finish = Math.min(at + length, text.length);
  if (
    /[\uD800-\uDBFF]/u.test(text[finish - 1] ?? '') &&
    /[\uDC00-\uDFFF]/u.test(text[finish] ?? '')
  )
    finish++;
  return { content: text.slice(at, finish), totalUnits: info.units };
}
