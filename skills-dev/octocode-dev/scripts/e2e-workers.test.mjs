import assert from 'node:assert/strict';
import fs from 'node:fs';
import net from 'node:net';
import path from 'node:path';
import { once } from 'node:events';
import { test } from 'node:test';
import { ROOT } from './lib/workspaces.mjs';
import { fixtureBinary } from './e2e/workers.mjs';

test(
  'fixture shutdown drains only the exact private executable and requires acknowledgement',
  { skip: process.platform === 'win32' },
  async t => {
    const root = fs.mkdtempSync(path.join(ROOT, '.octocode/tmp/worker-'));
    t.after(() => fs.rmSync(root, { recursive: true, force: true }));
    const source = path.join(root, 'source pin');
    fs.writeFileSync(source, 'fixture', { mode: 0o755 });
    const { bin, drain, workerPid } = fixtureBinary(source, root);
    assert.equal(path.basename(bin), path.basename(source));
    assert.notEqual(fs.statSync(bin).ino, fs.statSync(source).ino);
    assert.deepEqual(fs.readFileSync(bin), fs.readFileSync(source));
    const dir = path.join(root, `octocode-${process.getuid()}`);
    fs.mkdirSync(dir, { mode: 0o700 });
    const requests = [];
    async function listen(key, reply) {
      const socket = path.join(dir, `serve-${key.repeat(16)}.sock`);
      const server = net.createServer(client =>
        client.once('data', data => {
          requests.push([key, JSON.parse(data)]);
          client.end(reply);
        })
      );
      server.listen(socket);
      await once(server, 'listening');
      t.after(() => server.close());
      return socket;
    }
    const mine = await listen(
      'a',
      '{"draining":1}\n{"alive":true}\n{"stopped":true}\n'
    );
    const other = await listen('b', '{"stopped":true}\n');
    const incomplete = await listen('c', '{"draining":1}\n');
    const processes = [
      `  10 ${source} serve --socket ${other}`,
      `  11 sh -c ${bin} serve --socket ${other}`,
      `  12 ${bin}-other serve --socket ${other}`,
    ];
    assert.throws(() => workerPid(processes), /exactly one/);
    processes.push(`  13 ${bin} serve --socket ${mine}`);
    assert.equal(workerPid(processes), 13);
    assert.throws(() => workerPid([...processes, ...processes]), /exactly one/);
    await drain([
      `${source} serve --socket ${other}`,
      `sh -c ${bin} serve --socket ${other}`,
      `${bin}-other serve --socket ${other}`,
      `${bin} serve --socket ${mine}`,
    ]);
    assert.deepEqual(requests, [['a', { stop: true, drain: true }]]);
    await assert.rejects(
      drain([`${bin} serve --socket ${incomplete}`]),
      /acknowledg/
    );
  }
);
