// Minimal RFC 6455 server side for the CDP proxy: the upgrade handshake and text frames, no dependency
// (the published package ships without `ws`). Clients are CDP tools, so only text messages are carried.
import { createHash } from 'node:crypto';
import type { IncomingMessage } from 'node:http';
import type { Duplex } from 'node:stream';

const GUID = '258EAFA5-E914-47DA-95CA-C5AB0DC85B11';
/** A CDP message (a screenshot, a DOM snapshot) can be large; a frame past this closes with 1009. */
export const MAX_MESSAGE_BYTES = 256 * 1024 * 1024;
const MAX_FRAME_HEADER_BYTES = 14;

/** One accepted WebSocket client. */
export type Peer = {
  send(text: string): void;
  close(code?: number): void;
  readonly closed: boolean;
};
export type PeerHandlers = {
  message(text: string): void;
  close(): void;
};

const frame = (opcode: number, payload: Buffer) => {
  const n = payload.length;
  const head =
    n < 126
      ? Buffer.from([0x80 | opcode, n])
      : n < 65536
        ? Buffer.from([0x80 | opcode, 126, n >> 8, n & 255])
        : (() => {
            const h = Buffer.alloc(10);
            h[0] = 0x80 | opcode;
            h[1] = 127;
            h.writeBigUInt64BE(BigInt(n), 2);
            return h;
          })();
  return Buffer.concat([head, payload]);
};

/**
 * $O(N)$ incoming chunk queue: avoids quadratic `Buffer.concat` on every socket `data` event
 * by keeping incoming `Buffer` chunks in a queue until a full frame is ready to consume.
 */
class ChunkQueue {
  private chunks: Buffer[] = [];
  private headIndex = 0;
  private headOffset = 0;
  public bufferedBytes = 0;

  push(chunk: Buffer): void {
    if (chunk.length === 0) return;
    this.chunks.push(chunk);
    this.bufferedBytes += chunk.length;
  }

  peek(length: number): Buffer | null {
    if (this.bufferedBytes < length) return null;
    const first = this.chunks[this.headIndex];
    if (first.length - this.headOffset >= length) {
      return first.subarray(this.headOffset, this.headOffset + length);
    }
    const out = Buffer.allocUnsafe(length);
    let written = 0;
    let idx = this.headIndex;
    let off = this.headOffset;
    while (written < length) {
      const buf = this.chunks[idx];
      const take = Math.min(length - written, buf.length - off);
      buf.copy(out, written, off, off + take);
      written += take;
      idx += 1;
      off = 0;
    }
    return out;
  }

  consume(length: number): Buffer {
    if (length === 0) return Buffer.alloc(0);
    const first = this.chunks[this.headIndex];
    const firstAvail = first.length - this.headOffset;
    if (firstAvail >= length) {
      const slice = Buffer.from(
        first.subarray(this.headOffset, this.headOffset + length)
      );
      this.headOffset += length;
      this.bufferedBytes -= length;
      if (this.headOffset === first.length) {
        this.headIndex += 1;
        this.headOffset = 0;
        this.compact();
      }
      return slice;
    }

    const out = Buffer.allocUnsafe(length);
    let written = 0;
    while (written < length) {
      const buf = this.chunks[this.headIndex];
      const avail = buf.length - this.headOffset;
      const take = Math.min(length - written, avail);
      buf.copy(out, written, this.headOffset, this.headOffset + take);
      written += take;
      this.headOffset += take;
      this.bufferedBytes -= take;
      if (this.headOffset === buf.length) {
        this.headIndex += 1;
        this.headOffset = 0;
      }
    }
    this.compact();
    return out;
  }

  skip(length: number): void {
    let remaining = length;
    while (remaining > 0) {
      const buf = this.chunks[this.headIndex];
      const avail = buf.length - this.headOffset;
      const take = Math.min(remaining, avail);
      remaining -= take;
      this.headOffset += take;
      this.bufferedBytes -= take;
      if (this.headOffset === buf.length) {
        this.headIndex += 1;
        this.headOffset = 0;
      }
    }
    this.compact();
  }

  clear(): void {
    this.chunks = [];
    this.headIndex = 0;
    this.headOffset = 0;
    this.bufferedBytes = 0;
  }

  private compact(): void {
    if (this.headIndex === this.chunks.length) {
      this.chunks = [];
      this.headIndex = 0;
      this.headOffset = 0;
    } else if (
      this.headIndex >= 64 &&
      this.headIndex * 2 >= this.chunks.length
    ) {
      this.chunks = this.chunks.slice(this.headIndex);
      this.headIndex = 0;
    }
  }
}

/** Completes the handshake on an already validated upgrade request and starts framing. */
export function acceptWebSocket(
  req: IncomingMessage,
  socket: Duplex,
  head: Buffer,
  handlers: PeerHandlers
): Peer | null {
  const key = req.headers['sec-websocket-key'];
  if (
    typeof key !== 'string' ||
    req.headers['sec-websocket-version'] !== '13' ||
    String(req.headers.upgrade).toLowerCase() !== 'websocket'
  ) {
    socket.end('HTTP/1.1 400 Bad Request\r\nConnection: close\r\n\r\n');
    return null;
  }
  const accept = createHash('sha1')
    .update(key + GUID)
    .digest('base64');
  socket.write(
    `HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: ${accept}\r\n\r\n`
  );
  let closed = false,
    parts: Buffer[] = [],
    size = 0;
  const queue = new ChunkQueue();
  const finish = () => {
    if (closed) return;
    closed = true;
    queue.clear();
    parts = [];
    handlers.close();
  };
  const close = (code = 1000) => {
    if (socket.destroyed || socket.writableEnded) return finish();
    const payload = Buffer.alloc(2);
    payload.writeUInt16BE(code);
    socket.end(frame(0x8, payload));
    finish();
  };
  const peer: Peer = {
    send(text) {
      if (!closed && !socket.destroyed)
        socket.write(frame(0x1, Buffer.from(text)));
    },
    close,
    get closed() {
      return closed;
    },
  };
  const parse = () => {
    for (;;) {
      const header2 = queue.peek(2);
      if (!header2) return;
      const first = header2[0],
        second = header2[1];
      const opcode = first & 0x0f,
        fin = (first & 0x80) !== 0,
        masked = (second & 0x80) !== 0,
        rawLength = second & 0x7f;
      // RFC 6455 §5.5: control frames (0x8-0xf) must not be fragmented or exceed 125 payload bytes.
      if (opcode >= 0x8 && (!fin || rawLength > 125)) return close(1002);
      let length = rawLength,
        offset = 2;
      if (length === 126) {
        const header4 = queue.peek(4);
        if (!header4) return;
        length = header4.readUInt16BE(2);
        offset = 4;
      } else if (length === 127) {
        const header10 = queue.peek(10);
        if (!header10) return;
        const big = header10.readBigUInt64BE(2);
        if (big > BigInt(MAX_MESSAGE_BYTES)) return close(1009);
        length = Number(big);
        offset = 10;
      }
      if (!masked) return close(1002);
      if (size + length > MAX_MESSAGE_BYTES) return close(1009);
      if (queue.bufferedBytes < offset + 4 + length) return;
      queue.skip(offset);
      const mask = queue.consume(4);
      const payload = queue.consume(length);
      for (let i = 0; i < payload.length; i++) payload[i] ^= mask[i & 3];
      if (opcode === 0x8) return close(1000);
      if (opcode === 0x9) {
        socket.write(frame(0xa, payload));
        continue;
      }
      if (opcode === 0xa) continue;
      if (opcode === 0x1 || opcode === 0x0) {
        // RFC 6455 §5.4: continuation requires an active fragmented message; new text requires none active.
        if (opcode === 0x0 && parts.length === 0) return close(1002);
        if (opcode === 0x1 && parts.length > 0) return close(1002);
        parts.push(payload);
        size += payload.length;
        if (fin) {
          const text =
            parts.length === 1
              ? parts[0].toString('utf8')
              : Buffer.concat(parts).toString('utf8');
          parts = [];
          size = 0;
          handlers.message(text);
        }
        continue;
      }
      return close(1003);
    }
  };
  socket.on('data', (chunk: Buffer) => {
    if (closed) return;
    queue.push(chunk);
    if (queue.bufferedBytes > MAX_MESSAGE_BYTES + MAX_FRAME_HEADER_BYTES) {
      close(1009);
      return;
    }
    parse();
  });
  socket.on('close', finish);
  socket.on('error', finish);
  if (head.length) {
    queue.push(head);
    // The caller assigns the returned peer before the first message is delivered.
    queueMicrotask(parse);
  }
  return peer;
}
