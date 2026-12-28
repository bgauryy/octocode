// Replay a file read followed by a Go dependency hover, once per prewarm policy.
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { setTimeout as delay } from 'node:timers/promises';
import { pathToFileURL } from 'node:url';
import { isDeepStrictEqual } from 'node:util';
import {
  environment,
  mcpSession,
  rows,
} from '../../../../skills-dev/octocode-dev/scripts/e2e/harness.mjs';

const [binary, snapshots, proxy, lead] = process.argv.slice(2);
if (!binary || !snapshots || !proxy || !lead || !Number.isSafeInteger(+lead) || +lead < 0)
  throw new Error('Usage: node go-prewarm.mjs <binary> <snapshot root> <module mirror> <lead ms>');
const bin = fs.realpathSync(binary);
const moduleName = 'github.com/google/go-cmp';
const version = 'v0.7.0';
const dependency = moduleName + ' ' + version;
const sums = fs
  .readFileSync(path.join(snapshots, 'go/go.sum'), 'utf8')
  .split('\n')
  .filter(line => line.startsWith(dependency + ' ') || line.startsWith(dependency + '/go.mod '));
assert.equal(sums.length, 2, 'Check the pinned Prometheus module checksums');
const mirror = fs.realpathSync(proxy);
for (const ext of ['zip', 'info', 'mod'])
  fs.accessSync(path.join(mirror, moduleName, '@v', version + '.' + ext));
const source =
  'package probe\nimport "' +
  moduleName +
  '/cmp"\nfunc Changes(a, b string) string { return cmp.Diff(a,b) }\n';
const tmp = path.resolve(import.meta.dirname, '../../../../.octocode/tmp');
fs.mkdirSync(tmp, { recursive: true });

async function measure(mode) {
  const root = fs.mkdtempSync(path.join(tmp, 'go-prewarm-'));
  let session;
  try {
    const [work, home, cache] = ['proj', 'home', 'gomod'].map(dir => path.join(root, dir));
    for (const dir of [path.join(work, '.git'), home, cache])
      fs.mkdirSync(dir, { recursive: true });
    fs.writeFileSync(
      path.join(work, 'go.mod'),
      'module example.test/probe\n\ngo 1.24\n\nrequire ' + dependency + '\n'
    );
    fs.writeFileSync(path.join(work, 'go.sum'), sums.join('\n') + '\n');
    fs.writeFileSync(path.join(work, 'answer.go'), source);
    const env = environment({
      work,
      home,
      tmp: root,
      extra: {
        OCTOCODE_STORAGE_MODE: 'memory',
        OCTOCODE_TOOLS_PRESET: 'full',
        OCTOCODE_LSP_PREWARM: mode,
        GOMODCACHE: cache,
        // Let the harness remove its private extracted modules on exit.
        GOFLAGS: '-modcacherw',
        GOPROXY: pathToFileURL(mirror).href,
      },
    });
    session = await mcpSession(bin, { env, cwd: work });
    const call = async (name, query) => {
      const response = await session.request('tools/call', {
        name,
        arguments: { queries: [query] },
      });
      assert.ifError(response.error);
      const reply = JSON.parse(response.result.content[0].text);
      const data = reply.data ?? rows(reply)[0];
      assert.ok(data && !data.errorCode, JSON.stringify(data?.errorCode));
      return data;
    };
    if (mode === 'targeted') {
      fs.writeFileSync(path.join(work, 'hello.py'), 'def probe(): return 1\n');
      const hello = await call('lspSearch', {
        operation: 'hover',
        path: 'hello.py',
        line: 1,
        symbolName: 'probe',
      });
      assert.ok(hello.hover);
    }
    await call('localFetch', { path: 'answer.go' });
    // Simulated reading time. This does not change any request deadline.
    await delay(+lead);
    const data = await call('lspSearch', {
      operation: 'hover',
      path: 'answer.go',
      line: 3,
      symbolName: 'Diff',
    });
    const loaded = fs.existsSync(path.join(cache, moduleName + '@' + version, 'cmp/compare.go'));
    return { loaded, data };
  } finally {
    const closed = await session?.close();
    fs.rmSync(root, { recursive: true, force: true });
    assert.notEqual(closed, false, 'Session failed to exit');
  }
}

let reference;
for (const mode of ['off', 'targeted', 'all']) {
  const { loaded, data } = await measure(mode);
  if (mode === 'off') {
    assert.ok(
      loaded && data.hover?.contents.value.includes('func cmp.Diff('),
      'Invalid control hover'
    );
    reference = data.hover;
  }
  const ok =
    loaded &&
    !data.isPartial &&
    !data.partialReasons?.length &&
    !data.lsp?.fellBackFrom &&
    !data.lsp?.analysisContext?.anchorErrorCount &&
    isDeepStrictEqual(data.hover, reference);
  console.log(JSON.stringify({ mode, loaded, ok, partialReasons: data.partialReasons }));
  if (!ok) process.exitCode = 1;
}
