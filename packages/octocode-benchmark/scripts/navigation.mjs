// Compare a host-side location choice with normal reads. Only real Octocode
// requests reach the binary. Count compact UTF-8 payloads without RPC framing.
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { randomUUID } from 'node:crypto';
import {
  mkdirSync,
  mkdtempSync,
  realpathSync,
  rmSync,
  writeFileSync,
} from 'node:fs';
import { basename, dirname, join } from 'node:path';
import { parseArgs } from 'node:util';
import {
  environment,
  mcpSession,
  sha256,
} from '../../../skills-dev/octocode-dev/scripts/e2e/harness.mjs';

import { fixtureBinary } from '../../../skills-dev/octocode-dev/scripts/e2e/workers.mjs';

const bytes = value => Buffer.byteLength(JSON.stringify(value));

function complete(reply) {
  assert(
    !reply.error &&
      !reply.next &&
      !reply.responsePagination &&
      !['partial', 'error'].includes(reply.status) &&
      !['partial', 'error'].includes(reply.coverage?.state) &&
      !reply.isPartial &&
      !reply.partialReasons?.length &&
      !reply.terminalLimit,
    'expected one complete page'
  );
  if (reply.shared?.data) complete(reply.shared.data);
}

// This experiment covers one complete localSearch page in a controlled fixture.
// Ordinals are assigned only to declarations already delivered to the host.
export function capture(page, version) {
  complete(page);
  complete(page.data);
  assert(
    typeof version === 'string' && version.length,
    'missing source version'
  );
  const fromResult = randomUUID();
  const spans = [];
  const files = page.data.files.map(file => {
    complete(file);
    assert(
      typeof file.path === 'string' && file.path.length,
      'missing file path'
    );
    return {
      ...file,
      declarations: file.declarations.map(text => {
        const match = /^(\d+)(?:-(\d+))?:/.exec(text);
        assert(match, 'expected a declaration span');
        const startLine = Number(match[1]),
          endLine = Number(match[2] ?? match[1]);
        assert(
          startLine > 0 && endLine >= startLine && Number.isSafeInteger(endLine)
        );
        const id = spans.push({ path: file.path, startLine, endLine }) - 1;
        return `[${id}] ${text}`;
      }),
    };
  });
  return {
    fromResult,
    shown: { ...page, fromResult, data: { ...page.data, files } },
    resolve(choice, current) {
      assert.equal(choice.fromResult, fromResult, 'wrong result origin');
      assert.equal(current, version, 'stale result');
      assert(
        Array.isArray(choice.locations) && choice.locations.length,
        'missing locations'
      );
      const paths = new Map();
      for (const id of choice.locations) {
        assert(Number.isInteger(id) && spans[id], 'invalid location');
        const { path, startLine, endLine } = spans[id];
        if (!paths.has(path)) paths.set(path, []);
        paths.get(path).push({ startLine, endLine });
      }
      const queries = [];
      for (const [path, selected] of paths) {
        const ranges = [];
        for (const span of selected.sort((a, b) => a.startLine - b.startLine)) {
          const last = ranges.at(-1);
          if (last && span.startLine <= last.endLine + 1)
            last.endLine = Math.max(last.endLine, span.endLine);
          else ranges.push(span);
        }
        queries.push({ path, ranges });
      }
      return { queries };
    },
  };
}

// The expected reads and source text are independent of the search reply.
const sources = {
  'tax.ts':
    'export function tax(net: number) {\n  return Math.ceil(net / 10);\n}\n',
  'total.ts':
    'export function price(net: number) {\n  return net + tax(net);\n}\n',
  'unused.ts': 'export function label() {\n  return "tax";\n}\n',
};
const search = { queries: [{ rgCommand: 'rg -w tax .' }] };
const targets = ['tax.ts', 'total.ts'];

function verify(request, reply, fixture = sources) {
  complete(reply);
  const results = reply.results ?? [{ index: 0, data: reply.data }];
  assert.equal(results.length, request.queries.length);
  for (const [index, row] of results.entries()) {
    complete(row);
    assert.equal(row.index, index);
    assert(!row.status && !row.data.minified);
    complete(row.data);
    const path = request.queries[index].path;
    const expected = fixture[basename(path)]
      .trimEnd()
      .split('\n')
      .map((line, i) => `${i + 1}:${line}\n`)
      .join('');
    assert.equal(row.data.content, expected, `source mismatch for ${path}`);
  }
}

export async function compare(invoke, identity, prefix = '') {
  const version = identity();
  const page = await invoke('localSearch', search);
  const pilot = capture(page, version);
  const paths = page.data.files.flatMap(file =>
    file.declarations.map(() => file.path)
  );
  assert.deepEqual(
    [...paths].sort(),
    Object.keys(sources)
      .map(name => prefix + name)
      .sort()
  );
  // Compare the actual match lines, including the unselected decoy. A
  // declaration with a missing hit must not make the smaller reply look good.
  for (const file of page.data.files) {
    const expected = sources[basename(file.path)]
      .split('\n')
      .flatMap((line, i) => (/\btax\b/.test(line) ? [`${i + 1}:${line}`] : []));
    const hits = file.matches?.map(hit => hit.replace(/ \(in \d+\)$/, ''));
    assert.deepEqual(
      hits,
      expected,
      `search evidence mismatch for ${file.path}`
    );
  }
  const grouped = {
    queries: targets.map(name => ({
      path: prefix + name,
      ranges: [{ startLine: 1, endLine: 3 }],
    })),
  };
  function simulatedInput(request) {
    const choice = {
      fromResult: pilot.fromResult,
      locations: request.queries.map(q => paths.indexOf(q.path)),
    };
    assert.deepEqual(pilot.resolve(choice, identity()), request);
    return bytes({ queries: [choice] });
  }
  const base = bytes(search) + bytes(page);
  const withChoices = bytes(search) + bytes(pilot.shown);
  async function read(request) {
    const reply = await invoke('localFetch', request);
    verify(request, reply);
    assert.equal(identity(), version, 'fixture changed during read');
    return bytes(reply);
  }
  let separate = base;
  let one;
  for (const query of grouped.queries) {
    const request = { queries: [query] };
    const reply = await read(request);
    separate += bytes(request) + reply;
    one ??= {
      direct: separate,
      simulated: withChoices + simulatedInput(request) + reply,
    };
  }
  const selectedBytes = simulatedInput(grouped);
  const replyBytes = await read(grouped);
  // In this fixture each target declaration occupies its entire file.
  // Verify that a request without line coordinates recovers the same source.
  async function pathOnly(queries) {
    const request = { queries: queries.map(({ path }) => ({ path })) };
    return base + bytes(request) + (await read(request));
  }
  // The pilot maps to the identical reader request. Measure its reply once.
  return {
    searchOnly: { direct: base, simulated: withChoices },
    one: { ...one, pathOnly: await pathOnly(grouped.queries.slice(0, 1)) },
    two: {
      separate,
      grouped: base + bytes(grouped) + replyBytes,
      pathOnly: await pathOnly(grouped.queries),
      simulated: withChoices + selectedBytes + replyBytes,
    },
  };
}

// Time only the transport calls. Hashing fixtures, checking processes and
// validating replies must not be counted as tool latency.
export async function repeatVerified(invoke, execute, workerPid) {
  async function pass() {
    const evidence = [];
    let elapsedMs = 0,
      requestBytes = 0,
      replyBytes = 0,
      replyChars = 0;
    const result = await execute(async (name, input) => {
      const start = performance.now();
      const reply = await invoke(name, input);
      elapsedMs += performance.now() - start;
      requestBytes += bytes(input);
      replyBytes += bytes(reply);
      replyChars += JSON.stringify(reply).length;
      evidence.push({ name, input, reply });
      return reply;
    });
    return {
      result,
      evidence,
      pid: workerPid?.(),
      metrics: {
        calls: evidence.length,
        requestBytes,
        replyBytes,
        replyChars,
        elapsedMs,
      },
    };
  }
  const first = await pass();
  const warm = await pass();
  assert.equal(warm.pid, first.pid, 'warm server changed during replay');
  assert.deepEqual(
    warm.evidence,
    first.evidence,
    'warm replay changed requests or evidence'
  );
  assert.deepEqual(
    warm.result,
    first.result,
    'warm replay changed selection costs'
  );
  return { costs: first.result, first: first.metrics, warm: warm.metrics };
}

async function run(source, root, prefix, transport, warm) {
  const cwd = join(root, 'src');
  const home = join(root, 'home');
  mkdirSync(home, { recursive: true });
  const env = environment({
    home: join(home, '.octocode'),
    work: cwd,
    tmp: root,
    extra: {
      HOME: home,
      GH_NO_TELEMETRY: '1',
      ...(!warm && { OCTOCODE_STORAGE_MODE: 'memory' }),
    },
  });
  for (const [path, text] of Object.entries(sources)) {
    const file = join(cwd, prefix, path);
    mkdirSync(dirname(file), { recursive: true });
    writeFileSync(file, text);
  }
  const identity = () =>
    JSON.stringify([
      cwd,
      ...Object.keys(sources).map(path => sha256(join(cwd, prefix, path))),
    ]);
  const worker = warm ? fixtureBinary(source, root) : undefined;
  const bin = worker?.bin ?? source;
  let session;
  const cli = (name, input) => {
    const child = spawnSync(
      bin,
      // --stats runs in process, bypassing the worker being measured.
      [name, JSON.stringify(input), '--lean', ...(warm ? [] : ['--stats'])],
      {
        env,
        cwd,
        encoding: 'utf8',
      }
    );
    if (child.error) throw child.error;
    assert.equal(child.status, 0, child.stderr || child.stdout);
    if (warm)
      assert.equal(child.stderr, '', 'unexpected CLI fallback or warning');
    else {
      const { stats } = JSON.parse(child.stderr);
      for (const counts of Object.values(stats)) {
        assert.equal(counts.requests, 0, 'unexpected provider call');
        assert.equal(counts.reused, 0, 'unexpected provider reuse');
      }
    }
    return JSON.parse(child.stdout);
  };
  const mcp = async (name, input) => {
    const response = await session.request('tools/call', {
      name,
      arguments: input,
    });
    assert(response.result && !response.result.isError);
    return JSON.parse(response.result.content[0].text);
  };
  try {
    if (transport === 'mcp') session = await mcpSession(bin, { env, cwd });
    const invoke = session ? mcp : cli;
    const trial = call => compare(call, identity, prefix);
    if (!warm) return await trial(invoke);
    const result = await repeatVerified(invoke, trial, worker.workerPid);
    const pid = worker.workerPid();
    // A warm reader must invalidate the previous answer on a same-size edit.
    const edited = sources['tax.ts'].replace('/ 10', '/ 20');
    const path = `${prefix}tax.ts`;
    writeFileSync(join(cwd, path), edited);
    const input = { queries: [{ path }] };
    verify(input, await invoke('localFetch', input), { 'tax.ts': edited });
    assert.equal(worker.workerPid(), pid, 'worker restarted after edit');
    return result;
  } finally {
    try {
      if (session) assert(await session.close(), 'MCP did not exit cleanly');
    } finally {
      await worker?.drain();
    }
  }
}

if (import.meta.main) {
  const { values } = parseArgs({
    options: {
      bin: { type: 'string' },
      warm: { type: 'boolean', default: false },
    },
  });
  if (!values.bin) throw Error('Expected --bin <octocode-mcp>');
  if (values.warm && process.platform === 'win32')
    throw Error('--warm requires Unix workers');
  const tmp = new URL('../../../.octocode/tmp/', import.meta.url);
  mkdirSync(tmp, { recursive: true });
  const bin = realpathSync(values.bin);
  const hash = sha256(bin);
  async function measure(prefix) {
    const results = {};
    for (const name of ['cli', 'mcp']) {
      // A short socket path and a separate worker per transport avoid sharing
      // caches across independent trials.
      const root = mkdtempSync(join(realpathSync(tmp), 'nav-'));
      try {
        results[name] = await run(bin, root, prefix, name, values.warm);
      } finally {
        rmSync(root, { recursive: true, force: true });
      }
    }
    assert.deepEqual(
      results.cli.costs ?? results.cli,
      results.mcp.costs ?? results.mcp
    );
    return results;
  }
  const short = await measure('');
  const deep = await measure('packages/checkout/src/services/pricing/');
  assert.equal(sha256(bin), hash, 'binary changed during measurement');
  console.log(JSON.stringify({ hash, short, deep }, null, 2));
}
