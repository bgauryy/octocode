// eN refs of the latest Safari snapshot, per port: the WebDriver element id of each element and what it was.
import { existsSync, mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { stateDirFor } from '../session-registry.mjs';
import { safariRefsFile } from './registry.mjs';

export type RefRow = {
  sharedId: string;
  role: string;
  name: string;
  tag: string;
};
export type RefsFile = {
  context: string;
  url: string;
  refs: Record<string, RefRow>;
};

export function saveRefs(workspace: string, port: string, data: RefsFile) {
  mkdirSync(stateDirFor(workspace), { recursive: true, mode: 0o700 });
  writeFileSync(
    safariRefsFile(stateDirFor(workspace), port),
    JSON.stringify(data),
    { mode: 0o600 }
  );
}

export function loadRefs(
  workspace: string,
  port: string
): RefsFile | undefined {
  const file = safariRefsFile(stateDirFor(workspace), port);
  if (!existsSync(file)) return undefined;
  try {
    return JSON.parse(readFileSync(file, 'utf8')) as RefsFile;
  } catch {
    return undefined;
  }
}
