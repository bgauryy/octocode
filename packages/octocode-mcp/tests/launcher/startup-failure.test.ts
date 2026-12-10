import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import {
  MAX_STARTUP_BUFFER_BYTES,
  STARTUP_FAILURE_REPLY_MS,
  failStartup,
  servesMcp,
} from '../../src/startup-failure.js';

describe('servesMcp', () => {
  it('is the server bare on a pipe and as bare `mcp`, never bare in a terminal or for a command', () => {
    expect(servesMcp([], false)).toBe(true);
    expect(servesMcp(['mcp'], false)).toBe(true);
    expect(servesMcp(['mcp'], true)).toBe(true);
    expect(servesMcp([], true)).toBe(false);
    for (const args of [
      ['auth', 'login'],
      ['--help'],
      ['schema'],
      ['localSearch', 'mcp'],
      ['mcp', '--help'],
      ['mcp', 'extra'],
    ]) {
      expect(servesMcp(args, false), args.join(' ')).toBe(false);
      expect(servesMcp(args, true), `${args.join(' ')} tty`).toBe(false);
    }
  });
});

describe('failStartup', () => {
  let written: string[];
  const stderr = vi.fn();
  const exit = vi.fn();

  beforeEach(() => {
    vi.useFakeTimers();
    written = [];
    vi.spyOn(process.stderr, 'write').mockImplementation(chunk => {
      stderr(chunk);
      return true;
    });
    vi.spyOn(process.stdout, 'write').mockImplementation(
      (chunk: string | Uint8Array, callback?: unknown) => {
        written.push(String(chunk));
        if (typeof callback === 'function') callback();
        return true;
      }
    );
    vi.spyOn(process, 'exit').mockImplementation(code => {
      exit(code);
      return undefined as never;
    });
  });
  afterEach(() => {
    process.stdin.removeAllListeners('data');
    process.stdin.removeAllListeners('end');
    process.stdin.removeAllListeners('error');
    vi.useRealTimers();
    vi.restoreAllMocks();
    vi.clearAllMocks();
  });

  it('answers the first request with the reason, then exits 1', () => {
    failStartup('Server initialization failed: boom');
    process.stdin.emit('data', 'not json\n{"jsonrpc":"2.0","method":"x"}\n');
    expect(written).toEqual([]);

    process.stdin.emit(
      'data',
      '{"jsonrpc":"2.0","id":7,"method":"initialize"}\n{"jsonrpc":"2.0","id":8,"method":"ping"}\n'
    );

    expect(stderr).toHaveBeenCalledWith('Server initialization failed: boom\n');
    expect(written.map(line => JSON.parse(line))).toEqual([
      {
        jsonrpc: '2.0',
        id: 7,
        error: { code: -32603, message: 'Server initialization failed: boom' },
      },
    ]);
    expect(exit).toHaveBeenCalledWith(1);
  });

  it('exits after the reply window without a request', () => {
    failStartup('Server initialization failed: boom');
    vi.advanceTimersByTime(STARTUP_FAILURE_REPLY_MS);
    expect(exit).toHaveBeenCalledWith(1);
    expect(written).toEqual([]);
  });

  it('exits when stdin closes', () => {
    failStartup('Server initialization failed: boom');
    process.stdin.emit('end');
    expect(exit).toHaveBeenCalledWith(1);
  });

  it('answers a buffered request without trailing newline when stdin ends', () => {
    failStartup('Server initialization failed: boom');
    process.stdin.emit(
      'data',
      '{"jsonrpc":"2.0","id":"init-1","method":"initialize"}'
    );
    expect(written).toEqual([]);
    process.stdin.emit('end');
    expect(written.map(line => JSON.parse(line))).toEqual([
      {
        jsonrpc: '2.0',
        id: 'init-1',
        error: { code: -32603, message: 'Server initialization failed: boom' },
      },
    ]);
    expect(exit).toHaveBeenCalledWith(1);
  });

  it('answers JSON-RPC batch arrays with an array of error responses for requests with ids', () => {
    failStartup('Server initialization failed: boom');
    process.stdin.emit(
      'data',
      `${JSON.stringify([
        { jsonrpc: '2.0', id: 1, method: 'initialize' },
        { jsonrpc: '2.0', method: 'notifications/initialized' },
        { jsonrpc: '2.0', id: 'two', method: 'ping' },
      ])}\n`
    );
    expect(written.map(line => JSON.parse(line))).toEqual([
      [
        {
          jsonrpc: '2.0',
          id: 1,
          error: {
            code: -32603,
            message: 'Server initialization failed: boom',
          },
        },
        {
          jsonrpc: '2.0',
          id: 'two',
          error: {
            code: -32603,
            message: 'Server initialization failed: boom',
          },
        },
      ],
    ]);
    expect(exit).toHaveBeenCalledWith(1);
  });

  it('supports Content-Length framed requests and replies with Content-Length framing', () => {
    failStartup('Server initialization failed: boom');
    const body = JSON.stringify({
      jsonrpc: '2.0',
      id: 42,
      method: 'initialize',
    });
    const frame = `Content-Length: ${Buffer.byteLength(body, 'utf8')}\r\n\r\n${body}`;
    // Split across two chunks to verify buffering.
    process.stdin.emit('data', frame.slice(0, 28));
    expect(written).toEqual([]);
    process.stdin.emit('data', frame.slice(28));
    expect(written).toHaveLength(1);
    const [raw] = written;
    const match = /^Content-Length: (\d+)\r\n\r\n([\s\S]+)$/.exec(raw!);
    expect(match).not.toBeNull();
    expect(Number(match![1])).toBe(Buffer.byteLength(match![2]!, 'utf8'));
    expect(JSON.parse(match![2]!)).toEqual({
      jsonrpc: '2.0',
      id: 42,
      error: { code: -32603, message: 'Server initialization failed: boom' },
    });
    expect(exit).toHaveBeenCalledWith(1);
  });

  it('exits immediately when buffered stdin exceeds 64 KiB without a frame', () => {
    failStartup('Server initialization failed: boom');
    process.stdin.emit('data', 'a'.repeat(MAX_STARTUP_BUFFER_BYTES + 1));
    expect(written).toEqual([]);
    expect(exit).toHaveBeenCalledWith(1);
  });

  it('handles stdout EPIPE errors and removes stdin listeners after replying', () => {
    const before = process.stdin.listenerCount('data');
    failStartup('Server initialization failed: boom');
    expect(process.stdin.listenerCount('data')).toBe(before + 1);
    process.stdout.emit(
      'error',
      Object.assign(new Error('EPIPE'), { code: 'EPIPE' })
    );
    expect(exit).toHaveBeenCalledWith(1);
    expect(process.stdin.listenerCount('data')).toBe(before);
  });
});
