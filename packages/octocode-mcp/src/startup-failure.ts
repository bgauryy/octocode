/** How long a failed start waits for the client's first request. */
export const STARTUP_FAILURE_REPLY_MS = 10_000;

/** Maximum buffered bytes before giving up on a malformed or unbounded startup request. */
export const MAX_STARTUP_BUFFER_BYTES = 64 * 1024;

/**
 * Whether these arguments start the MCP server under the native binary's
 * entry rule: bare `mcp`, or no arguments with stdin not a terminal (an MCP
 * client spawned it). Only a failed start asks: the binary decides every other time.
 */
export function servesMcp(
  argv: readonly string[],
  stdinIsTerminal: boolean | undefined
): boolean {
  return argv.length === 0
    ? !stdinIsTerminal
    : argv.length === 1 && argv[0] === 'mcp';
}

function hasRequestId(value: unknown): value is { id: string | number } {
  if (typeof value !== 'object' || value === null || !('id' in value)) {
    return false;
  }
  const { id } = value;
  return typeof id === 'string' || typeof id === 'number';
}

/** Build the JSON-RPC error payload for a single request or batch array; undefined for anything else. */
function buildErrorReply(raw: string, message: string): string | undefined {
  let parsed: unknown;
  try {
    parsed = JSON.parse(raw);
  } catch {
    return undefined;
  }
  const error = { code: -32603, message };
  if (Array.isArray(parsed)) {
    const replies = parsed
      .filter(hasRequestId)
      .map(item => ({ jsonrpc: '2.0', id: item.id, error }));
    return replies.length > 0 ? JSON.stringify(replies) : undefined;
  }
  if (hasRequestId(parsed)) {
    return JSON.stringify({ jsonrpc: '2.0', id: parsed.id, error });
  }
  return undefined;
}

/**
 * A failed start answers the client's first request (its `initialize`) with
 * the reason, then exits, so the client shows why instead of a closed
 * connection. stderr keeps the same line for logs.
 */
export function failStartup(message: string): void {
  process.stderr.write(`${message}\n`);
  let done = false;
  let replied = false;
  let buffer = '';

  const exit = (): void => {
    if (done) return;
    done = true;
    clearTimeout(timer);
    process.stdin.off('data', onData);
    process.stdin.off('end', onEnd);
    process.stdin.off('error', exit);
    process.stdout.off('error', exit);
    process.stdin.pause();
    process.exit(1);
  };

  const sendReply = (payload: string, framed: boolean): void => {
    replied = true;
    process.stdin.off('data', onData);
    process.stdin.pause();
    const wire = framed
      ? `Content-Length: ${Buffer.byteLength(payload, 'utf8')}\r\n\r\n${payload}`
      : `${payload}\n`;
    process.stdout.write(wire, exit);
  };

  const drain = (isEnd: boolean): void => {
    if (replied || done) return;
    while (buffer.length > 0) {
      if (/^(?:\r?\n)*(?:content-length|content-type)\s*:/i.test(buffer)) {
        const sepMatch = /\r?\n\r?\n/.exec(buffer);
        if (!sepMatch) break;
        const headers = buffer.slice(0, sepMatch.index);
        const lenMatch = /^content-length\s*:\s*(\d+)\s*$/im.exec(headers);
        if (!lenMatch) {
          exit();
          return;
        }
        const contentLength = Number.parseInt(lenMatch[1] ?? '', 10);
        if (
          !Number.isSafeInteger(contentLength) ||
          contentLength < 0 ||
          contentLength > MAX_STARTUP_BUFFER_BYTES
        ) {
          exit();
          return;
        }
        const bodyStart = sepMatch.index + sepMatch[0].length;
        const bodyBytes = Buffer.from(buffer.slice(bodyStart), 'utf8');
        if (bodyBytes.length < contentLength) break;
        const body = bodyBytes.subarray(0, contentLength).toString('utf8');
        buffer = bodyBytes.subarray(contentLength).toString('utf8');
        const payload = buildErrorReply(body, message);
        if (payload !== undefined) {
          sendReply(payload, true);
          return;
        }
        continue;
      }

      const nl = buffer.indexOf('\n');
      if (nl !== -1) {
        const line = buffer.slice(0, nl);
        buffer = buffer.slice(nl + 1);
        const payload = buildErrorReply(line, message);
        if (payload !== undefined) {
          sendReply(payload, false);
          return;
        }
        continue;
      }

      if (isEnd) {
        const tail = buffer;
        buffer = '';
        const payload = buildErrorReply(tail, message);
        if (payload !== undefined) {
          sendReply(payload, false);
          return;
        }
      }
      break;
    }

    if (
      !replied &&
      !done &&
      !isEnd &&
      Buffer.byteLength(buffer, 'utf8') > MAX_STARTUP_BUFFER_BYTES
    ) {
      exit();
    }
  };

  const onData = (chunk: string | Buffer): void => {
    if (replied || done) return;
    buffer += typeof chunk === 'string' ? chunk : chunk.toString('utf8');
    drain(false);
  };

  const onEnd = (): void => {
    if (replied || done) return;
    drain(true);
    if (!replied) exit();
  };

  const timer = setTimeout(exit, STARTUP_FAILURE_REPLY_MS);
  timer.unref?.();
  process.stdout.once('error', exit);
  process.stdin.setEncoding('utf8');
  process.stdin.on('data', onData);
  process.stdin.once('end', onEnd);
  process.stdin.once('error', exit);
}
