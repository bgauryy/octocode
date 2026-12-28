// Each client has its own MCP process. --pooled uses the production
// per-workspace server. By default each session owns its own LSP pool.
import { containsSymbol, workloads } from './repositories.mjs';
import { once } from 'node:events';
import fs from 'node:fs';
import { createConnection } from 'node:net';
import { loadavg } from 'node:os';
import path from 'node:path';
import { isMainThread, parentPort, Worker } from 'node:worker_threads';
import {
  environment,
  mcpSession,
} from '../../../../skills-dev/octocode-dev/scripts/e2e/harness.mjs';

const source = `fn helper(x: i32) -> i32 { x + 1 }
fn main() {
    let a = helper(2);
    let b = helper(a);
    println!("{b}");
}
`;

const calls = [
  ['cold', 'hover', 1],
  ['diagnostics', 'diagnostic'],
  ['warm', 'hover', 3],
  ['definition', 'definition', 4],
  ['references', 'references', 1],
  ['cached', 'hover', 1],
];

async function open(bin, root, index, snapshots) {
  const home = path.join(root, snapshots?.pooled ? 'home' : 'h' + index);
  const tmp = snapshots?.pooled ? root : path.join(root, 't' + index);
  fs.mkdirSync(home, { recursive: true });
  fs.mkdirSync(tmp, { recursive: true });
  const work = snapshots
    ? path.join(snapshots.root, snapshots.targets[index][0])
    : path.join(root, `w${index}`);
  if (snapshots) {
    const [repo, file, line, symbol] = snapshots.targets[index];
    const anchor = fs.readFileSync(path.join(work, file), 'utf8').split('\n')[
      line - 1
    ];
    if (!containsSymbol(anchor, symbol))
      throw new Error(`Invalid anchor in ${repo}/${file}:${line}`);
  } else {
    fs.mkdirSync(work);
    fs.mkdirSync(path.join(work, '.git'));
    fs.mkdirSync(path.join(work, 'src'));
    fs.writeFileSync(path.join(work, 'src/main.rs'), source);
    fs.writeFileSync(
      path.join(work, 'Cargo.toml'),
      '[package]\nname="latbench"\nversion="0.1.0"\nedition="2021"\n'
    );
  }
  const env = environment({
    work,
    home,
    tmp,
    extra: {
      OCTOCODE_TOOLS_PRESET: 'full',
      ...(process.env.CARGO_NET_OFFLINE && {
        CARGO_NET_OFFLINE: process.env.CARGO_NET_OFFLINE,
      }),
      ...(process.env.GOPROXY && { GOPROXY: process.env.GOPROXY }),
      ...(snapshots?.pooled ? {} : { OCTOCODE_STORAGE_MODE: 'memory' }),
      OCTOCODE_LSP_PREWARM: 'off',
    },
  });
  return mcpSession(bin, { env, cwd: work });
}

// Talk only to the servers created inside this round's private TMPDIR.
// Global cache clearing would also stop unrelated workspaces.
async function drain(socket) {
  const client = createConnection(socket);
  try {
    await once(client, 'connect');
    client.write('{"stop":true,"drain":true}\n');
    let reply = '';
    for await (const chunk of client) reply += chunk;
    if (!reply.includes('{"stopped":true}'))
      throw new Error('Unconfirmed server shutdown');
  } finally {
    client.destroy();
  }
}

async function measure(
  session,
  i,
  [stage, operation, line],
  snapshots,
  roundStart
) {
  const query = { operation, path: 'src/main.rs' };
  if (snapshots) {
    const [, file, anchor, symbolName] = snapshots.targets[i];
    Object.assign(query, { path: file, line: anchor, symbolName });
  } else if (line) Object.assign(query, { line, symbolName: 'helper' });
  const start = performance.now();
  const reply = await session.request('tools/call', {
    name: 'lspSearch',
    arguments: { queries: [query] },
  });
  const end = performance.now();
  const ms = Number((end - start).toFixed(1));
  // Includes the wait for the cold batch when this request is a retry.
  const endMs = Number((end - roundStart).toFixed(1));
  const result = reply.error ?? JSON.parse(reply.result.content[0].text);
  return { stage, i, ms, endMs, result };
}

async function round(bin, agents, load, repeats, snapshots) {
  const tmp = path.resolve(import.meta.dirname, '../../../../.octocode/tmp');
  fs.mkdirSync(tmp, { recursive: true });
  const root = fs.mkdtempSync(path.join(tmp, 'lsp-'));
  const socketDir = snapshots?.pooled
    ? path.join(root, 'octocode-' + process.getuid())
    : null;
  const sockets = () =>
    socketDir && fs.existsSync(socketDir)
      ? fs
          .readdirSync(socketDir)
          .filter(s => /^serve-[0-9a-f]{16}\.sock$/.test(s))
      : [];
  const workers = [];
  const sessions = [];
  const closing = new Map();
  try {
    if (
      socketDir &&
      Buffer.byteLength(path.join(socketDir, 'serve-0000000000000000.sock')) >=
        104
    )
      throw new Error(
        'Use a shorter checkout path to keep Unix sockets inside the round'
      );
    const starts = await Promise.allSettled(
      Array.from({ length: agents }, (_, i) => open(bin, root, i, snapshots))
    );
    for (const entry of starts) {
      if (entry.status === 'fulfilled') sessions.push(entry.value);
    }
    const failed = starts.find(entry => entry.status === 'rejected');
    if (failed) throw failed.reason;
    for (let i = 0; i < load; i++)
      workers.push(new Worker(import.meta.filename));
    await Promise.all(workers.map(worker => once(worker, 'message')));
    const startLoad = loadavg()[0];
    const start = performance.now();
    const samples = [];
    const record = async call => {
      if (snapshots?.reference) {
        for (const [i, session] of sessions.entries())
          samples.push(await measure(session, i, call, snapshots, start));
        return;
      }
      const batch = await Promise.all(
        sessions.map((s, i) => measure(s, i, call, snapshots, start))
      );
      samples.push(...batch);
    };
    const sequence = snapshots
      ? [
          ['cold', 'hover'],
          ['repeat', 'hover'],
        ]
      : calls;
    // Each private client can repeat its own request and release its server
    // without keeping every idle server alive for the slowest workspace.
    if (snapshots?.independent) {
      // Group by client for full concurrency or by workspace to avoid
      // simultaneous private indexers for the same checkout. All clients
      // are already initialized. The clock includes time in the queue.
      const groups = Map.groupBy(sessions.keys(), i =>
        snapshots.byRepo ? snapshots.targets[i][0] : i
      );
      await Promise.all(
        Array.from(groups.values(), async group => {
          for (const [index, i] of group.entries()) {
            if (index > 0) await closing.get(sessions[group[index - 1]]);
            const session = sessions[i];
            for (const call of sequence) {
              samples.push(await measure(session, i, call, snapshots, start));
            }
            closing.set(session, session.close());
          }
        })
      );
    } else {
      for (const call of sequence) await record(call);
    }
    const warm = calls.filter(
      ([stage]) => stage === 'definition' || stage === 'cached'
    );
    for (let i = 0; i < repeats; i++) {
      for (const call of warm) await record(call);
    }
    const wallMs = Math.round(performance.now() - start);
    const servers = sockets().length;
    if (
      socketDir &&
      servers !== new Set(snapshots.targets.map(([repo]) => repo)).size
    )
      throw new Error(
        `Expected one warm server per repository, observed ${servers}`
      );
    return {
      agents,
      load,
      repeats,
      startLoad,
      wallMs,
      samples,
      servers,
      reference: snapshots?.reference ?? false,
      ...(snapshots?.independent && { independent: true }),
      ...(snapshots?.byRepo && { byRepo: true }),
      cargoOffline: process.env.CARGO_NET_OFFLINE ?? null,
      // The full URL may contain credentials.
      goProxy: process.env.GOPROXY?.startsWith('file:')
        ? 'file'
        : process.env.GOPROXY
          ? 'custom'
          : 'default',
    };
  } finally {
    await Promise.allSettled(workers.map(worker => worker.terminate()));
    const closed = await Promise.allSettled(
      sessions.map(s => closing.get(s) ?? s.close())
    );
    await Promise.all(sockets().map(s => drain(path.join(socketDir, s))));
    fs.rmSync(root, { recursive: true, force: true });
    if (
      snapshots?.independent &&
      closed.some(s => s.status !== 'fulfilled' || !s.value)
    )
      throw new Error('An independent client did not exit cleanly');
  }
}

if (isMainThread) {
  const [bin, count, pressure, extra, ...unexpected] = process.argv.slice(2);
  const targets = workloads.get(count);
  const reference = unexpected[0] === '--reference';
  const pooled = reference || unexpected[0] === '--pooled';
  const byRepo = unexpected[0] === '--by-repo';
  const independent = byRepo || unexpected[0] === '--independent';
  const snapshots =
    targets && extra
      ? {
          root: fs.realpathSync(extra),
          targets,
          pooled,
          reference,
          independent,
          byRepo,
        }
      : undefined;
  const agents = snapshots ? snapshots.targets.length : Number(count);
  const load = Number(pressure);
  const repeats = snapshots ? 0 : Number(extra ?? 0);
  if (
    !bin ||
    (reference && load !== 0) ||
    (independent && count !== '--fleet') ||
    (pooled && !process.getuid) ||
    (pooled || independent
      ? !snapshots || unexpected.length !== 1
      : unexpected.length) ||
    !pressure?.trim() ||
    !Number.isSafeInteger(agents) ||
    agents < 1 ||
    !Number.isSafeInteger(load) ||
    load < 0 ||
    !Number.isSafeInteger(repeats) ||
    repeats < 0
  ) {
    throw new Error(
      'Usage: node run.mjs <binary> <agents> <CPU workers> [warm pairs]\n' +
        `       node run.mjs <binary> ${[...workloads.keys()].join('|')} <CPU workers> <snapshot root> [--pooled|--reference|--independent|--by-repo (fleet only)]`
    );
  }
  const report = await round(
    fs.realpathSync(bin),
    agents,
    load,
    repeats,
    snapshots
  );
  if (snapshots)
    Object.assign(report, { workload: count, anchors: snapshots.targets });
  process.stdout.write(`${JSON.stringify(report)}\n`);
} else {
  // Independent CPU work throughout the timed calls. The parent terminates
  // these workers before closing the MCP sessions, even on a request error.
  parentPort.postMessage(true, []);
  let x = 0;
  for (;;) {
    for (let j = 0; j < 100000; j++) x = (x + Math.sqrt(j)) % 1000000;
    if (!Number.isFinite(x)) throw new Error('CPU workload failed');
  }
}
