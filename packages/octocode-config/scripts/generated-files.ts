import { readFileSync, renameSync, unlinkSync, writeFileSync } from 'node:fs';
import { basename, dirname, join } from 'node:path';

/** Publish generated source without invalidating downstream builds for unchanged content. */
export function writeGenerated(path: string, content: string): void {
  if (readGenerated(path) === content) return;
  const tmpPath = join(
    dirname(path),
    `.${basename(path)}.${process.pid}.${Date.now()}.${Math.random().toString(36).slice(2)}.tmp`
  );
  try {
    writeFileSync(tmpPath, content);
    renameSync(tmpPath, path);
  } finally {
    try {
      unlinkSync(tmpPath);
    } catch {
      // Already renamed or never created.
    }
  }
}

/** Missing output is stale; other filesystem failures must remain visible. */
export function readGenerated(path: string): string | undefined {
  try {
    return readFileSync(path, 'utf8');
  } catch (error) {
    if (error instanceof Error && 'code' in error && error.code === 'ENOENT')
      return undefined;
    throw error;
  }
}
