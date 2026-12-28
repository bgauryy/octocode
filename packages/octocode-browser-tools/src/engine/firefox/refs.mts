// eN refs of the latest Firefox snapshot, per port: the BiDi shared id of each element and what it was.
import { existsSync, mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { stateDirFor } from '../session-registry.mjs';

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

export const refsFileFor = (workspace: string, port: string) =>
  join(stateDirFor(workspace), `firefox-refs-${port}.json`);

export function saveRefs(workspace: string, port: string, data: RefsFile) {
  mkdirSync(stateDirFor(workspace), { recursive: true, mode: 0o700 });
  writeFileSync(refsFileFor(workspace, port), JSON.stringify(data), {
    mode: 0o600,
  });
}

export function loadRefs(
  workspace: string,
  port: string
): RefsFile | undefined {
  const file = refsFileFor(workspace, port);
  if (!existsSync(file)) return undefined;
  try {
    return JSON.parse(readFileSync(file, 'utf8')) as RefsFile;
  } catch {
    return undefined;
  }
}
