import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import test from 'node:test';
import { ROOT } from '../lib/workspaces.mjs';
import { openTape } from './tape.mjs';

const commit = 'a'.repeat(40);
const url = new URL('https://api.github.com/graphql');
const headers = {
  'content-type': 'application/json',
  accept: 'application/vnd.github+json',
  authorization: 'Bearer synthetic',
};

function fixture(t) {
  const root = path.join(ROOT, '.octocode', 'tmp', 'replay-swarm');
  fs.mkdirSync(root, { recursive: true });
  const dir = fs.mkdtempSync(path.join(root, 'provider-'));
  t.after(() => fs.rmSync(dir, { recursive: true, force: true }));
  return dir;
}

function post(
  tape,
  paths,
  {
    vars,
    fields = 'oid byteSize isBinary isTruncated text',
    headers: sent = headers,
  } = {}
) {
  const variables = { o0: 'owner', n0: 'project', c0: commit, ...vars };
  const aliases = paths.map((file, i) => {
    variables[`f${i}`] = file;
    return `f${i}`;
  });
  const deps = aliases.map(key => `$${key}:String!`).join(',');
  const files = aliases
    .map(
      key =>
        `${key}: file(path:$${key}) { mode type oid object { ... on Blob { ${fields} } } }`
    )
    .join(' ');
  const query = `query(${deps},$o0:String!,$n0:String!,$c0:String!){ r0: repository(owner:$o0,name:$n0){ c0: object(expression:$c0) { ... on Commit { oid ${files} } } } }`;
  const body = JSON.stringify({ query, variables });
  return tape.answer(
    { method: 'POST', headers: sent },
    url,
    body,
    Buffer.from(body)
  );
}
const files = ['first', 'second', 'third'];
const entries = files.map(text => ({
  mode: 33188,
  type: 'blob',
  oid: commit,
  object: {
    oid: commit,
    byteSize: text.length,
    isBinary: false,
    isTruncated: false,
    text,
  },
}));
const response = {
  data: {
    r0: { c0: { oid: commit, f0: entries[0], f1: entries[1], f2: entries[2] } },
  },
};
const record = (dir, body = response, options) =>
  post(
    openTape({
      dir,
      ask: async () => Response.json(body, { headers: { etag: '"whole"' } }),
    }),
    files,
    options
  );

test('offline partial cache hits replay the original immutable entries with the requested aliases', async t => {
  const dir = fixture(t);
  await record(dir);
  const tape = openTape({ dir, mode: 'offline' });
  const reply = await post(tape, ['third', 'first']);
  assert.equal(reply.status, 200);
  assert.deepEqual(JSON.parse(reply.body), {
    data: { r0: { c0: { oid: commit, f0: entries[2], f1: entries[0] } } },
  });
  assert.equal(reply.headers.etag, undefined);
  assert.equal(tape.seen.projected, 1);
  assert.deepEqual(tape.seen.missing, []);
  assert.equal(fs.readdirSync(dir).length, 1);
  const exact = await post(tape, files);
  assert.equal(exact.headers.etag, '"whole"');
  assert.equal(tape.seen.projected, 1);
});

test('no projected response for different request identity, unknown path, ref or selection', async t => {
  const dir = fixture(t);
  await record(dir);
  const tape = openTape({ dir, mode: 'offline' });
  for (const options of [
    { vars: { o0: 'other' } },
    { vars: { n0: 'other' } },
    { vars: { c0: 'b'.repeat(40) } },
    { headers: { ...headers, accept: 'text/plain' } },
    { headers: { ...headers, authorization: '' } },
    { fields: 'text' },
    { vars: { extra: 'unrecognized' } },
  ])
    assert.equal((await post(tape, ['first'], options)).status, 502);
  assert.equal((await post(tape, ['first', 'unknown'])).status, 502);
  assert.equal(tape.seen.recorded, 0);
});

test('unverified pins and provider errors remain offline misses', async t => {
  for (const [body, options] of [
    [{ ...response, errors: [{ message: 'bad' }] }],
    [{ data: { r0: { c0: { ...response.data.r0.c0, oid: 'b'.repeat(40) } } } }],
    [response, { vars: { c0: 'main' } }],
    [{ data: { r0: { c0: { ...response.data.r0.c0, f0: null } } } }],
  ]) {
    const dir = fixture(t);
    await record(dir, body, options);
    const tape = openTape({ dir, mode: 'offline' });
    assert.equal((await post(tape, ['first'], options)).status, 502);
    assert.equal(tape.seen.missing.length, 1);
  }
});
