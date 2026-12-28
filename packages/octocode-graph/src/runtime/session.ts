// One request at a time keeps the input and output bounded even when the
// consumer pauses to inspect a large graph page.
import { once } from 'node:events';
import { graphCall } from './graph-pages.ts';
import { closeStdioWorker, errorMessage, isRecord } from './lib.ts';

// Match the native stdio request limit. Discard an oversized line only
// through its newline so a bad frame cannot swallow the following request.
const MAX_LINE = 16 * 1024 * 1024;

export async function* sessionLines(
  source: AsyncIterable<Buffer>,
  limit = MAX_LINE
) {
  let parts: Buffer[] = [];
  let bytes = 0;
  const decoder = new TextDecoder('utf-8', { fatal: true });
  const finish = () => {
    try {
      if (bytes > limit)
        return { error: 'Graph session request exceeds the byte limit' };
      const line = parts.length === 1 ? parts[0] : Buffer.concat(parts, bytes);
      return { text: decoder.decode(line) };
    } catch {
      return { error: 'Expected UTF-8 JSON' };
    } finally {
      parts = [];
      bytes = 0;
    }
  };
  for await (const chunk of source) {
    let start = 0;
    while (start < chunk.length) {
      const newline = chunk.indexOf(10, start);
      const end = newline < 0 ? chunk.length : newline;
      bytes += end - start;
      if (bytes <= limit) parts.push(chunk.subarray(start, end));
      else parts = [];
      if (newline < 0) break;
      yield finish();
      start = end + 1;
    }
  }
  if (bytes) yield finish();
}

async function answer(text: string) {
  let request: unknown;
  try {
    request = JSON.parse(text);
  } catch {
    return { error: 'Expected one JSON object per line' };
  }
  if (
    !isRecord(request) ||
    (request.tool !== 'graphBuild' && request.tool !== 'graphQuery') ||
    !isRecord(request.input)
  ) {
    return { error: 'Expected graphBuild or graphQuery and an input object' };
  }
  try {
    return await graphCall(request.tool, request.input);
  } catch (error) {
    return { error: errorMessage(error) };
  }
}

export async function graphSession() {
  try {
    for await (const frame of sessionLines(process.stdin)) {
      if (frame.text !== undefined && !frame.text.trim()) continue;
      const reply = frame.text === undefined ? frame : await answer(frame.text);
      if (!process.stdout.write(`${JSON.stringify(reply)}\n`))
        await once(process.stdout, 'drain');
    }
  } finally {
    await closeStdioWorker();
  }
}
