// One writer for every JSON file a run publishes (data.json, the checkpoint, links.json).
import { writeFileAtomicSync } from '../out-lock.ts';

// Readers may have the previous result open during refresh. Rename only a complete JSON file.
export function writeGraph(path: string, data: unknown) {
  writeFileAtomicSync(path, JSON.stringify(data));
}
