// Minimal RFC 6455 server side: handshake, text frames out, masked frames in (fragmented, split across
// TCP reads, or several per read), ping/pong and close. No dependencies; local viewer traffic only.
import { createHash } from 'node:crypto';
import type { IncomingMessage } from 'node:http';
import type { Socket } from 'node:net';

const GUID = '258EAFA5-E914-47DA-95CA-C5AB0DC85B11';
export const MAX_WS_PAYLOAD = 8 * 1024 * 1024;
const OP = {
  continuation: 0,
  text: 1,
  binary: 2,
  close: 8,
  ping: 9,
  pong: 10,
} as const;
const KNOWN_OPCODES = new Set<number>(Object.values(OP));

/** One frame read from the start of a buffer: the unmasked payload and the bytes it took (`size`). */
export interface Frame {
  fin: boolean;
  opcode: number;
  masked: boolean;
  payload: Buffer;
  size: number;
}

export interface DecoderHandlers {
  onMessage: (text: string) => void;
  onControl: (frame: Frame) => void;
  onError: (error: Error) => void;
}

/** The server end of one socket: JSON text frames, binary frames, and the close handshake. */
export interface WsClient {
  readonly open: boolean;
  readonly writable: boolean;
  readonly byteTarget: number;
  send(value: unknown): boolean;
  sendBinary(buffer: Buffer): boolean;
  close(code?: number): void;
}

export interface AcceptHandlers {
  onMessage?: (text: string, client: WsClient) => void;
  onClose?: () => void;
  onDrain?: () => void;
}

export const acceptKey = (key: string) =>
  createHash('sha1')
    .update(key + GUID)
    .digest('base64');

/** Validates RFC 6455 client upgrade headers and returns the trimmed Sec-WebSocket-Key, or null when invalid. */
export function extractWebSocketKey(req: IncomingMessage): string | null {
  const upgrade = req.headers.upgrade;
  if (
    typeof upgrade !== 'string' ||
    upgrade.trim().toLowerCase() !== 'websocket'
  )
    return null;
  const version = req.headers['sec-websocket-version'];
  if (typeof version !== 'string' || version.trim() !== '13') return null;
  const rawKey = req.headers['sec-websocket-key'];
  if (typeof rawKey !== 'string') return null;
  const key = rawKey.trim();
  if (!key || key.length % 4 !== 0 || !/^[A-Za-z0-9+/]+={0,2}$/.test(key))
    return null;
  if (Buffer.from(key, 'base64').length !== 16) return null;
  return key;
}

// One unmasked server frame (servers never mask).
export function encode(
  payload: Buffer | string,
  opcode: number = OP.text
): Buffer {
  const body = Buffer.isBuffer(payload) ? payload : Buffer.from(payload);
  const n = body.length;
  let head: Buffer;
  if (n < 126) head = Buffer.from([0x80 | opcode, n]);
  else if (n < 65536) {
    head = Buffer.alloc(4);
    head.writeUInt16BE(n, 2);
  } else {
    head = Buffer.alloc(10);
    head.writeBigUInt64BE(BigInt(n), 2);
  }
  if (n >= 126) head.set([0x80 | opcode, n < 65536 ? 126 : 127], 0);
  return Buffer.concat([head, body]);
}

// The frame at the start of `buf`, or null when more bytes are needed.
export function parseFrame(buf: Buffer): Frame | null {
  if (buf.length < 2) return null;
  let n = buf[1] & 127,
    at = 2;
  if (n === 126) {
    if (buf.length < 4) return null;
    n = buf.readUInt16BE(2);
    at = 4;
  } else if (n === 127) {
    if (buf.length < 10) return null;
    const big = buf.readBigUInt64BE(2);
    if (big > BigInt(Number.MAX_SAFE_INTEGER))
      throw new RangeError('WebSocket frame length exceeds safe integer bound');
    n = Number(big);
    at = 10;
  }
  const masked = (buf[1] & 0x80) !== 0;
  const end = at + (masked ? 4 : 0) + n;
  if (buf.length < end) return null;
  const payload = Buffer.from(buf.subarray(end - n, end));
  if (masked) {
    const key = buf.subarray(at, at + 4);
    for (let i = 0; i < payload.length; i++) payload[i] ^= key[i & 3];
  }
  return {
    fin: (buf[0] & 0x80) !== 0,
    opcode: buf[0] & 15,
    masked,
    payload,
    size: end,
  };
}

// Inspects the leading frame header before waiting for its body so oversized, unmasked, or malformed frames fail immediately.
function checkClientHeader(buf: Buffer, maxPayload: number): string | null {
  if (buf.length < 2) return null;
  if ((buf[0] & 0x70) !== 0) return 'reserved WebSocket bits are unsupported';
  const opcode = buf[0] & 15;
  if (!KNOWN_OPCODES.has(opcode))
    return `unsupported WebSocket opcode ${opcode}`;
  if ((buf[1] & 0x80) === 0) return 'client frames must be masked';
  const len7 = buf[1] & 127;
  if (opcode >= OP.close) {
    if ((buf[0] & 0x80) === 0) return 'control frames must not be fragmented';
    if (len7 > 125) return 'control frame payload exceeds 125 bytes';
  }
  if (len7 === 126) {
    if (buf.length < 4) return null;
    if (buf.readUInt16BE(2) > maxPayload)
      return 'WebSocket payload exceeds limit';
  } else if (len7 === 127) {
    if (buf.length < 10) return null;
    if (buf.readBigUInt64BE(2) > BigInt(maxPayload))
      return 'WebSocket payload exceeds limit';
  } else if (len7 > maxPayload) {
    return 'WebSocket payload exceeds limit';
  }
  return null;
}

function frameTotalSize(header: Buffer): number | null {
  if (header.length < 2) return null;
  let n = header[1] & 127;
  let at = 2;
  if (n === 126) {
    if (header.length < 4) return null;
    n = header.readUInt16BE(2);
    at = 4;
  } else if (n === 127) {
    if (header.length < 10) return null;
    const big = header.readBigUInt64BE(2);
    if (big > BigInt(Number.MAX_SAFE_INTEGER))
      throw new RangeError('WebSocket frame length exceeds safe integer bound');
    n = Number(big);
    at = 10;
  }
  const masked = (header[1] & 0x80) !== 0;
  return at + (masked ? 4 : 0) + n;
}

// Feeds TCP chunks; calls onMessage(text) per complete message and onControl(frame) for control frames.
export function decoder(
  { onMessage, onControl, onError }: DecoderHandlers,
  maxPayload: number = MAX_WS_PAYLOAD
) {
  let queue: Buffer[] = [];
  let queueHead = 0;
  let headOffset = 0;
  let buffered = 0;
  let parts: Buffer[] = [];
  let partBytes = 0;
  let failed = false;
  const fail = (message: string) => {
    failed = true;
    queue = [];
    queueHead = 0;
    headOffset = 0;
    buffered = 0;
    parts = [];
    partBytes = 0;
    onError(new Error(message));
  };
  const peekHeader = (want: number): Buffer => {
    const n = Math.min(buffered, want);
    const first = queue[queueHead];
    if (first && first.length - headOffset >= n) {
      return first.subarray(headOffset, headOffset + n);
    }
    const out = Buffer.allocUnsafe(n);
    let copied = 0;
    let qi = queueHead;
    let off = headOffset;
    while (copied < n && qi < queue.length) {
      const chunk = queue[qi];
      const avail = chunk.length - off;
      const take = Math.min(avail, n - copied);
      chunk.copy(out, copied, off, off + take);
      copied += take;
      qi++;
      off = 0;
    }
    return out;
  };
  const takeBytes = (n: number): Buffer => {
    const first = queue[queueHead];
    if (first && first.length - headOffset >= n) {
      const slice = first.subarray(headOffset, headOffset + n);
      headOffset += n;
      if (headOffset >= first.length) {
        queueHead++;
        headOffset = 0;
        if (queueHead === queue.length) {
          queue = [];
          queueHead = 0;
        } else if (queueHead >= 64 && queueHead * 2 >= queue.length) {
          queue = queue.slice(queueHead);
          queueHead = 0;
        }
      }
      return slice;
    }
    const out = Buffer.allocUnsafe(n);
    let copied = 0;
    while (copied < n) {
      const chunk = queue[queueHead];
      const avail = chunk.length - headOffset;
      const take = Math.min(avail, n - copied);
      chunk.copy(out, copied, headOffset, headOffset + take);
      copied += take;
      headOffset += take;
      if (headOffset >= chunk.length) {
        queueHead++;
        headOffset = 0;
      }
    }
    if (queueHead === queue.length) {
      queue = [];
      queueHead = 0;
    } else if (queueHead >= 64 && queueHead * 2 >= queue.length) {
      queue = queue.slice(queueHead);
      queueHead = 0;
    }
    return out;
  };
  const data = (f: Frame) => {
    if (f.opcode === OP.continuation && parts.length === 0)
      return fail('unexpected continuation frame');
    if (f.opcode !== OP.continuation && parts.length > 0)
      return fail('new data frame before fragmented message completed');
    partBytes += f.payload.length;
    if (partBytes > maxPayload) return fail('WebSocket payload exceeds limit');
    parts.push(f.payload);
    if (!f.fin) return;
    const text = Buffer.concat(parts).toString('utf8');
    parts = [];
    partBytes = 0;
    onMessage(text);
  };
  return (chunk: Buffer) => {
    if (failed || chunk.length === 0) return;
    queue.push(chunk);
    buffered += chunk.length;
    while (buffered >= 2) {
      const header = peekHeader(10);
      const headerErr = checkClientHeader(header, maxPayload);
      if (headerErr) return fail(headerErr);
      let needed: number | null;
      try {
        needed = frameTotalSize(header);
      } catch (err) {
        return fail(err instanceof Error ? err.message : String(err));
      }
      if (needed === null || buffered < needed) break;
      const frameBuf = takeBytes(needed);
      buffered -= needed;
      let f: Frame | null;
      try {
        f = parseFrame(frameBuf);
      } catch (err) {
        return fail(err instanceof Error ? err.message : String(err));
      }
      if (!f) break;
      if (f.opcode >= OP.close) onControl(f);
      else data(f);
      if (failed) return;
    }
  };
}

// Completes the upgrade and returns a client: send(object) writes one JSON text frame, sendBinary(buffer) one binary frame.
export function accept(
  req: IncomingMessage,
  socket: Socket,
  {
    onMessage = () => {},
    onClose = () => {},
    onDrain = () => {},
  }: AcceptHandlers = {}
): WsClient {
  const wsKey = extractWebSocketKey(req);
  if (!wsKey) {
    socket.end('HTTP/1.1 400 Bad Request\r\nConnection: close\r\n\r\n', () =>
      socket.destroy()
    );
    return {
      get open() {
        return false;
      },
      get writable() {
        return false;
      },
      get byteTarget() {
        return 0;
      },
      send: () => false,
      sendBinary: () => false,
      close: () => {},
    };
  }
  socket.write(
    [
      'HTTP/1.1 101 Switching Protocols',
      'Upgrade: websocket',
      'Connection: Upgrade',
      `Sec-WebSocket-Accept: ${acceptKey(wsKey)}`,
      '',
      '',
    ].join('\r\n')
  );
  socket.setNoDelay(true);
  let open = true;
  const close = (code = 1000) => {
    if (!open) return;
    open = false;
    const body = Buffer.alloc(2);
    body.writeUInt16BE(code);
    socket.end(encode(body, OP.close));
    onClose();
  };
  const client: WsClient = {
    get open() {
      return open;
    },
    get writable() {
      return open && !socket.writableNeedDrain;
    },
    get byteTarget() {
      return socket.writableHighWaterMark;
    },
    send: value => open && socket.write(encode(JSON.stringify(value))),
    sendBinary: buffer => open && socket.write(encode(buffer, OP.binary)),
    close,
  };
  const onControl = (f: Frame) => {
    if (f.opcode === OP.ping) {
      if (open) socket.write(encode(f.payload, OP.pong));
    } else if (f.opcode === OP.close) close();
  };
  socket.on('drain', onDrain);
  socket.on(
    'data',
    decoder({
      onMessage: text => onMessage(text, client),
      onControl,
      onError: () => close(1002),
    })
  );
  socket.on('close', () => {
    if (open) {
      open = false;
      onClose();
    }
  });
  socket.on('error', () => socket.destroy());
  return client;
}
