import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { test } from 'node:test';
import { startRegistryProxy } from './mock-registry-proxy.mjs';
import { endpointOf, openTape, serveTape, tapedCommand, tapedFetch, tapeShapes, tapeSummary } from './tape.mjs';

const store = t => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'tape-test-'));
  t.after(() => fs.rmSync(dir, { recursive: true, force: true }));
  return dir;
};
const COMMIT = 'https://api.github.com/repos/o/r/commits/HEAD';
/** A provider that counts what it is asked. */
const provider = (answer = () => Response.json({ sha: 'abc' })) => {
  const asked = [];
  return { asked, ask: async (url, init) => { asked.push({ url: String(url), init }); return answer(url, init); } };
};
const get = (tape, url = COMMIT, headers = {}) => tape.answer({ method: 'GET', headers }, new URL(url), '', Buffer.alloc(0));

test('a request is asked once, then every run reads it from disk, offline too', async t => {
  const dir = store(t), { asked, ask } = provider();
  const first = await get(openTape({ dir, ask }));
  const later = openTape({ dir, ask, mode: 'offline' });
  const second = await get(later);
  assert.equal(asked.length, 1);
  assert.deepEqual(second, first);
  assert.equal(second.body.toString(), '{"sha":"abc"}');
  assert.deepEqual([later.seen.recorded, later.seen.live], [1, 0]);
});

test('offline, a request the tape does not hold fails by name and never reaches the provider', async t => {
  const { asked, ask } = provider();
  const tape = openTape({ dir: store(t), ask, mode: 'offline' });
  assert.equal((await get(tape)).status, 502);
  assert.equal(asked.length, 0);
  assert.deepEqual(tape.seen.missing, [`GET ${COMMIT}`]);
  assert.match(tapeSummary(tape.seen), /1 not on the tape:\n {2}GET https/);
});

test('the same request asked by two callers at once reaches the provider once', async t => {
  const { asked, ask } = provider();
  const tape = openTape({ dir: store(t), ask });
  await Promise.all([get(tape), get(tape), get(tape)]);
  assert.equal(asked.length, 1);
});

test('refresh asks again once, and replaces the stored answer', async t => {
  const dir = store(t);
  let n = 0;
  const { asked, ask } = provider(() => Response.json({ n: (n += 1) }));
  await get(openTape({ dir, ask }));
  const tape = openTape({ dir, ask, mode: 'refresh' });
  await get(tape);
  assert.equal((await get(tape)).body.toString(), '{"n":2}');
  assert.equal(asked.length, 2);
  assert.equal((await get(openTape({ dir, ask, mode: 'offline' }))).body.toString(), '{"n":2}');
});

test('a credential is never stored, and an answer that repeats it is not kept', async t => {
  const dir = store(t), fake = 'fake-credential-0000';
  await get(openTape({ dir, ...provider() }), COMMIT, { authorization: `token ${fake}`, cookie: fake });
  const stored = fs.readdirSync(dir).map(name => fs.readFileSync(path.join(dir, name), 'utf8')).join('');
  assert.ok(stored.includes('"signedIn":true') && !stored.includes(fake));
  assert.equal(fs.statSync(path.join(dir, fs.readdirSync(dir)[0])).mode & 0o077, 0);
  const echo = store(t);
  await get(openTape({ dir: echo, ...provider(() => new Response(`you sent ${fake}`)) }), COMMIT, { authorization: `Bearer ${fake}` });
  assert.deepEqual(fs.readdirSync(echo), []);
});

test('what a signed-in caller is told is not served to an anonymous one', async t => {
  const dir = store(t), { asked, ask } = provider();
  await get(openTape({ dir, ask }), COMMIT, { authorization: 'token fake-credential-0000' });
  await get(openTape({ dir, ask }));
  assert.equal(asked.length, 2);
});

test('an answer about the moment is passed on and never kept; a real refusal is kept', async t => {
  for (const [status, headers, kept] of [
    [500, {}, 0], [429, {}, 0], [403, { 'x-ratelimit-remaining': '0' }, 0], [403, { 'retry-after': '60' }, 0],
    [403, { 'x-ratelimit-remaining': '4000' }, 1], [404, {}, 1], [301, { location: 'https://api.github.com/repositories/1' }, 1],
  ]) {
    const dir = store(t);
    const reply = await get(openTape({ dir, ...provider(() => new Response('{}', { status, headers })) }));
    assert.equal(reply.status, status);
    assert.equal(reply.headers.location, headers.location);
    assert.equal(fs.readdirSync(dir).length, kept, `${status} ${JSON.stringify(headers)}`);
  }
});

test('bodies are part of the request: JSON whatever its key order, bytes exactly; binary answers stay whole', async t => {
  const dir = store(t), binary = Buffer.from([0, 255, 254, 10, 13, 128]);
  const { asked, ask } = provider(() => new Response(binary));
  const tape = openTape({ dir, ask });
  const post = (type, sent) => tape.answer({ method: 'POST', headers: { 'content-type': type } }, new URL('https://api.github.com/graphql'), sent.toString(), Buffer.from(sent));
  await post('application/json', '{"a":1,"b":2}');
  assert.deepEqual((await post('application/json', '{"b":2,"a":1}')).body, binary);
  assert.equal(asked.length, 1);
  await post('application/x-git-upload-pack-request', Buffer.from([31, 139, 255]));
  await post('application/x-git-upload-pack-request', Buffer.from([31, 139, 254]));
  assert.equal(asked.length, 3);
});

test('a revalidation with the stored etag is answered unchanged, and asked of the provider without it', async t => {
  const dir = store(t), { asked, ask } = provider(() => new Response('{}', { headers: { etag: '"v1"' } }));
  assert.equal((await get(openTape({ dir, ask }), COMMIT, { 'if-none-match': '"v0"' })).status, 200);
  assert.equal(asked[0].init.headers['if-none-match'], undefined);
  assert.equal((await get(openTape({ dir, ask, mode: 'offline' }), COMMIT, { 'if-none-match': '"v1"' })).status, 304);
});

test("a check's own command and fetch are kept the same way, and stay live with no tape", async t => {
  const dir = store(t);
  let ran = 0;
  const run = () => ({ status: 0, stdout: `${(ran += 1)}`, stderr: '' });
  assert.equal(tapedCommand('gh', ['api', 'x'], { dir, run, mode: undefined }).stdout, '1');
  assert.equal(tapedCommand('gh', ['api', 'x'], { dir, run, mode: 'auto' }).stdout, '2');
  assert.equal(tapedCommand('gh', ['api', 'x'], { dir, run, mode: 'offline' }).stdout, '2');
  assert.match(tapedCommand('gh', ['api', 'y'], { dir, run, mode: 'offline' }).stderr, /not on the tape/);
  const { asked, ask } = provider();
  await tapedFetch(COMMIT, {}, { dir, ask, mode: 'auto' });
  assert.deepEqual(await (await tapedFetch(COMMIT, {}, { dir, ask, mode: 'offline' })).json(), { sha: 'abc' });
  assert.equal(asked.length, 1);
});

test('the shapes view groups requests by endpoint and lists the fields their answers carry', async t => {
  const dir = store(t);
  const tape = openTape({ dir, ...provider(url => Response.json(url.includes('/a/') ? { sha: 'x', files: [{ filename: 'f' }] } : { sha: 'y', parents: [] })) });
  await get(tape, 'https://api.github.com/repos/a/one/commits/main');
  await get(tape, 'https://api.github.com/repos/b/two/commits/v1.0');
  const [row, ...rest] = tapeShapes({ dir });
  assert.deepEqual(rest, []);
  assert.equal(row.answers, 2);
  assert.equal(row.endpoint, endpointOf({ method: 'GET', url: COMMIT }));
  for (const field of ['sha', 'files', 'parents']) assert.ok(Object.keys(row.fields).some(name => name.startsWith(field)), field);
});

test('the proxy serves a host a wildcard names and refuses its parent and any other', async t => {
  const tmp = store(t);
  const proxy = await startRegistryProxy(tmp, { hosts: ['api.github.com', '*.blob.core.windows.net'], answer: () => ({ body: {} }) });
  t.after(() => proxy.close());
  const { port } = new URL(proxy.proxyUrl);
  const { connect } = await import('node:net');
  const opens = host => new Promise(resolve => {
    const socket = connect(Number(port), '127.0.0.1', () => socket.write(`CONNECT ${host}:443 HTTP/1.1\r\nHost: ${host}\r\n\r\n`));
    socket.on('data', data => { resolve(data.toString().split(' ')[1]); socket.destroy(); });
  });
  assert.equal(await opens('x1.blob.core.windows.net'), '200');
  assert.equal(await opens('blob.core.windows.net'), '403');
  assert.equal(await opens('example.com'), '403');
});

test('a tape in its own process answers a caller that blocks on its commands, and tells what was asked', async t => {
  const tmp = store(t);
  const tape = await serveTape({ tmp, mode: 'offline' });
  const asked = spawnSync('curl', ['-s', '-o', '/dev/null', '-w', '%{http_code}', '--cacert', tape.env.SSL_CERT_FILE, '-x', tape.env.HTTPS_PROXY, 'https://api.github.com/never-asked-by-any-test'], { encoding: 'utf8', timeout: 10_000 });
  assert.equal(asked.stdout, '502');
  assert.deepEqual((await tape.close()).missing, ['GET https://api.github.com/never-asked-by-any-test']);
});

test('offline npm download counts reach the tape and disclose a missing recording', async t => {
  const tape = await serveTape({ tmp: store(t), mode: 'offline' });
  const url = 'https://api.npmjs.org/downloads/point/last-week/octocode-never-recorded-a,octocode-never-recorded-b';
  const asked = spawnSync('curl', ['-s', '-o', '/dev/null', '-w', '%{http_code}', '--cacert', tape.env.SSL_CERT_FILE, '--noproxy', '', '-x', tape.env.HTTPS_PROXY, url], { encoding: 'utf8', timeout: 10_000 });
  const result = await tape.close();
  assert.equal(asked.stdout, '502');
  assert.deepEqual(result.missing, [`GET ${url}`]);
  assert.deepEqual(result.denied, []);
  assert.equal(result.live, 0);
});
