// Unix warm servers key on the executable inode. Each fixture runs a private
// copy, including on hosts where long TMPDIR paths force a shared socket dir.
import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import net from 'node:net';
import path from 'node:path';

function commands(columns = 'command=') {
  return execFileSync('/bin/ps', ['-axww', '-o', columns], {
    encoding: 'utf8',
    maxBuffer: 16 << 20,
  }).split('\n');
}

export function fixtureBinary(source, tmp) {
  const dir = fs.mkdtempSync(path.join(tmp, 'bin-'));
  const bin = path.join(fs.realpathSync(dir), path.basename(source));
  fs.copyFileSync(source, bin, fs.constants.COPYFILE_FICLONE);
  const prefix = `${bin} serve --socket `;
  function workerPid(list = commands('pid=,command=')) {
    const matches = list
      .map(line => /^\s*(\d+)\s+(.+)$/.exec(line))
      .filter(row => row?.[2].startsWith(prefix));
    if (matches.length !== 1)
      throw Error('Expected exactly one private warm server');
    return Number(matches[0][1]);
  }
  async function drain(list) {
    if (process.platform === 'win32') return;
    for (const command of list ?? commands()) {
      if (!command.startsWith(prefix)) continue;
      const socket = command.slice(prefix.length);
      const uid = process.getuid();
      const parent = path.dirname(socket);
      if (
        !path.isAbsolute(socket) ||
        path.basename(parent) !== `octocode-${uid}` ||
        !/^serve-[0-9a-f]{16}\.sock$/.test(path.basename(socket))
      )
        throw Error('Unexpected fixture server socket');
      const folder = fs.lstatSync(parent);
      const file = fs.lstatSync(socket);
      if (
        !folder.isDirectory() ||
        folder.uid !== uid ||
        folder.mode & 0o077 ||
        !file.isSocket() ||
        file.uid !== uid
      )
        throw Error('Expected a private fixture server socket');
      await stop(socket);
    }
  }
  return { bin, drain, workerPid };
}

// Mirror serve/unix/sockets.rs. Heartbeats renew the native read-stall
// window. Only a stopped frame proves the runtime and its LSP pool closed.
async function stop(socket) {
  const client = net.createConnection(socket);
  client.setTimeout(300_000, () =>
    client.destroy(Error('Fixture drain stalled'))
  );
  try {
    client.write('{"stop":true,"drain":true}\n');
    let pending = '';
    for await (const chunk of client.setEncoding('utf8')) {
      const lines = (pending + chunk).split('\n');
      pending = lines.pop();
      for (const line of lines) {
        const frame = JSON.parse(line);
        if (frame.stopped === true) return;
        if (frame.alive !== true && !Number.isSafeInteger(frame.draining))
          throw Error('Unexpected fixture drain frame');
      }
    }
    throw Error('Missing fixture drain acknowledgement');
  } finally {
    client.destroy();
  }
}
