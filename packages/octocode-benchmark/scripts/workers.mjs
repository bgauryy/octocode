// Drain only the private octocode-mcp Unix warm server owned by one benchmark lane.
import { execFileSync } from 'node:child_process';
import { lstatSync, realpathSync } from 'node:fs';
import net from 'node:net';
import { basename, dirname, isAbsolute } from 'node:path';

function commands() {
  return execFileSync('/bin/ps', ['-axww', '-o', 'command='], {
    encoding: 'utf8',
    maxBuffer: 16 << 20,
  }).split('\n');
}

export async function drainServer(bin, list) {
  if (process.platform === 'win32') return;
  const resolved = realpathSync(bin);
  const prefix = `${resolved} serve --socket `;
  const uid = process.getuid();
  for (const command of list ?? commands()) {
    if (!command.startsWith(prefix)) continue;
    const socket = command.slice(prefix.length);
    const parent = dirname(socket);
    if (
      !isAbsolute(socket) ||
      basename(parent) !== `octocode-${uid}` ||
      !/^serve-[0-9a-f]{16}\.sock$/.test(basename(socket))
    )
      throw Error('Unexpected benchmark server socket');
    let folder, file;
    try {
      folder = lstatSync(parent);
      file = lstatSync(socket);
    } catch (err) {
      if (err?.code === 'ENOENT') continue;
      throw err;
    }
    if (
      !folder.isDirectory() ||
      folder.uid !== uid ||
      folder.mode & 0o077 ||
      !file.isSocket() ||
      file.uid !== uid
    )
      throw Error('Expected a private benchmark server socket');
    await stop(socket);
  }
}

async function stop(socket) {
  const client = net.createConnection(socket);
  client.setTimeout(300_000, () =>
    client.destroy(Error('Benchmark worker drain stalled'))
  );
  try {
    client.write('{"stop":true,"drain":true}\n');
    let pending = '';
    for await (const chunk of client.setEncoding('utf8')) {
      const lines = (pending + chunk).split('\n');
      pending = lines.pop() ?? '';
      for (const line of lines) {
        const frame = JSON.parse(line);
        if (frame.stopped === true) return;
        if (frame.alive !== true && !Number.isSafeInteger(frame.draining))
          throw Error('Unexpected benchmark worker drain frame');
      }
    }
    throw Error('Missing benchmark worker drain acknowledgement');
  } finally {
    client.destroy();
  }
}
