// One recipe per process isolates environment options and the deterministic clock.
import { mock } from 'node:test';
import { EventEmitter } from 'node:events';
import { writeFileSync, readFileSync, existsSync } from 'node:fs';
import { join } from 'node:path';
import { pathToFileURL } from 'node:url';

const [modulePath, scenario, outputDir] = process.argv.slice(2);
const { run } = await import(pathToFileURL(modulePath));
const duration = 1200;
Object.assign(process.env, {
  DL_ACKNOWLEDGE: '1',
  DL_URL: 'https://fixture.test/download',
  DL_MS: String(duration),
});
mock.timers.enable({ apis: ['setTimeout', 'Date'], now: 0 });
const cdp = new EventEmitter();
cdp.outputDir = outputDir;
let staging;
let restoredAt;
const fallback = scenario !== 'window';
const domain = fallback ? 'Page' : 'Browser';
function download(guid, stored, bytes, filePath = true) {
  writeFileSync(join(staging, stored), bytes);
  cdp.emit(`${domain}.downloadWillBegin`, {
    guid,
    url: `https://fixture.test/${guid}`,
    suggestedFilename: 'same.bin',
  });
  cdp.emit(`${domain}.downloadProgress`, {
    guid,
    state: 'completed',
    receivedBytes: bytes.length,
    totalBytes: bytes.length,
    ...(filePath ? { filePath: join(staging, stored) } : {}),
  });
}
cdp.send = async (method, params) => {
  if (fallback && method === 'Browser.setDownloadBehavior')
    throw new Error('Browser download control unavailable');
  if (method.endsWith('setDownloadBehavior')) {
    if (params.downloadPath) staging = params.downloadPath;
    else if (params.behavior === 'default') restoredAt = Date.now();
  }
  if (method === 'Page.navigate') {
    if (scenario === 'window') {
      download('one', 'one', 'FIRST');
      setTimeout(() => download('two', 'two', 'SECOND'), duration * 0.6);
    } else {
      download('one', 'same.bin', 'FIRST', scenario === 'paths');
      download('two', 'same (1).bin', 'SECOND', scenario === 'paths');
    }
    return { errorText: 'net::ERR_ABORTED' };
  }
  return {};
};
let completed = false;
const execution = run(cdp).then(() => true);
while (!completed) {
  completed = await Promise.race([
    execution,
    new Promise(resolve => setImmediate(() => resolve(false))),
  ]);
  if (!completed && restoredAt === undefined) mock.timers.tick(duration / 12);
}
mock.timers.reset();
const rows = JSON.parse(readFileSync(join(outputDir, 'downloads-index.json')));
const unassignedIndex = join(outputDir, 'downloads-unassigned.json');
const result = {
  duration,
  restoredAt,
  exitCode: process.exitCode ?? 0,
  rows,
  payloads: rows.map(row =>
    row.file ? readFileSync(join(outputDir, row.file), 'utf8') : null
  ),
  unassigned: existsSync(unassignedIndex)
    ? JSON.parse(readFileSync(unassignedIndex))
    : null,
  listeners: cdp.eventNames().map(event => [event, cdp.listenerCount(event)]),
};
process.stdout.write(`\nDOWNLOAD_RESULT ${JSON.stringify(result)}\n`);
process.exitCode = 0;
