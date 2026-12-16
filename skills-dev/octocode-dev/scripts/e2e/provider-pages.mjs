// Synthetic upstream pagination. These cases never extend the public recordings.
// Each surface starts cold and uses its own cursors and its own provider cache.
import { execFile } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import { isDeepStrictEqual, promisify } from 'node:util';
import { startRegistryProxy } from '../providers/mock-registry-proxy.mjs';
import {
  Run,
  data,
  differences,
  environment,
  mcpSession,
  normalized,
} from './harness.mjs';

const execute = promisify(execFile);
const OWNER = 'octocode-fixture';
const NAMES = ['proof-a', 'proof-b', 'proof-c', 'proof-d', 'proof-e'];
const SIZE = 2;
const OFFSETS = [0, 2, 4];

const owner = {
  tool: 'ghSearchRepo',
  host: 'api.github.com',
  query: {
    operation: 'list',
    owner: OWNER,
    filters: { archive: 'include' },
    limit: SIZE,
  },
  offset(url) {
    const q = url.searchParams;
    if (
      url.pathname === `/orgs/${OWNER}/repos` &&
      q.get('sort') === 'pushed' &&
      q.get('direction') === 'desc' &&
      Number(q.get('per_page')) === SIZE
    )
      return (Number(q.get('page')) - 1) * SIZE;
  },
  requests: offset => [offset],
  answer(url, offset, names) {
    // A row on page two is archived. A cursor losing the filter drops it.
    const body = names.map((name, i) => ({
      name,
      full_name: `${OWNER}/${name}`,
      html_url: `https://github.com/${OWNER}/${name}`,
      default_branch: 'main',
      archived: name === 'proof-c',
      pushed_at: `2026-01-0${NAMES.length - offset - i}T00:00:00Z`,
    }));
    const next = new URL(url);
    next.searchParams.set('page', String(offset / SIZE + 2));
    return {
      body,
      headers:
        offset + SIZE < NAMES.length ? { link: `<${next}>; rel="next"` } : {},
    };
  },
  names(row) {
    return row.repositories?.map(repo =>
      typeof repo === 'string'
        ? repo.split(' ')[0].replace(`${OWNER}/`, '')
        : repo.repo
    );
  },
};

const npm = {
  tool: 'artifactSearch',
  host: 'registry.npmjs.org',
  query: {
    operation: 'search',
    ecosystem: 'npm',
    keywords: ['proof'],
    limit: SIZE,
  },
  offset(url) {
    const q = url.searchParams;
    if (
      url.pathname === '/-/v1/search' &&
      q.get('text') === 'proof' &&
      Number(q.get('size')) === SIZE
    )
      return Number(q.get('from') ?? 0);
  },
  // npm checks the boundary of each later window with an overlapping
  // two-row probe. Those rows must never be emitted twice.
  requests: offset => (offset ? [offset, offset - 1] : [offset]),
  answer(_url, _offset, names) {
    return {
      body: {
        total: NAMES.length,
        objects: names.map(name => ({ package: { name, version: '1.0.0' } })),
      },
    };
  },
  names(row) {
    return row.artifacts?.map(hit =>
      typeof hit === 'string' ? hit.split('@')[0] : hit.packageName
    );
  },
};

function cold(root, surface, proxy) {
  const dir = path.join(root, surface);
  const dirs = {
    home: path.join(dir, 'home'),
    work: path.join(dir, 'work'),
    tmp: path.join(dir, 'tmp'),
  };
  for (const folder of Object.values(dirs))
    fs.mkdirSync(folder, { recursive: true });
  return {
    cwd: dirs.work,
    env: environment({
      ...dirs,
      extra: {
        HOME: dirs.home,
        OCTOCODE_TOOLS_PRESET: 'full',
        GITHUB_API_URL: 'https://api.github.com',
        GITHUB_TOKEN: 'synthetic-pagination-only',
        HTTPS_PROXY: proxy.proxyUrl,
        https_proxy: proxy.proxyUrl,
        SSL_CERT_FILE: proxy.caFile,
        SSL_CERT_DIR: '',
      },
    }),
    timeout: 30000,
  };
}

async function exercise(run, fixture, root, proxy, requests) {
  const { tool, query } = fixture;
  const cli = cold(root, 'cli', proxy);
  const options = cold(root, 'mcp', proxy);
  const mcp = await mcpSession(run.bin, {
    ...options,
    timeoutMs: options.timeout,
  });
  const isolated = new Run({ bin: run.bin, ...options, mcp, tools: run.tools });
  isolated.current = run.current;
  isolated.sent = run.sent;
  const listed = [];
  const cursors = { mcp: new Set(), cli: new Set() };
  let input = { queries: [query] };
  let cliInput = input;
  try {
    // The proxy runs on this event loop, so invoke the CLI asynchronously.
    for (const offset of OFFSETS) {
      const label = `synthetic provider offset ${offset}`;
      const start = requests.length;
      const reply = await isolated.call(tool, input, { label, cli: false });
      const middle = requests.length;
      const at = performance.now();
      const { stdout } = await execute(
        run.bin,
        [tool, JSON.stringify(cliInput), '--json'],
        cli
      );
      const other = JSON.parse(stdout);
      const entry = run.current.calls.at(-1);
      entry.cliMs = Math.round(performance.now() - at);
      const diff = differences(normalized(reply), normalized(other));
      entry.parity = diff.length ? diff : true;
      run.check(`${label}: CLI and MCP agree`, !diff.length, diff);
      entry.syntheticOffsets = {
        mcp: requests.slice(start, middle),
        cli: requests.slice(middle),
      };
      run.check(
        `${label}: both surfaces request the expected provider page`,
        isDeepStrictEqual(entry.syntheticOffsets, {
          mcp: fixture.requests(offset),
          cli: fixture.requests(offset),
        }),
        entry.syntheticOffsets
      );
      const row = data(reply);
      const names = fixture.names(row);
      run.check(
        `${label}: exact ordered response without gaps`,
        isDeepStrictEqual(names, NAMES.slice(offset, offset + SIZE)) &&
          (offset > 0 || row.pagination?.total === NAMES.length) &&
          (!row.pagination || row.pagination.offset === offset) &&
          !row.errorCode &&
          !row.isPartial &&
          !row.partialReasons &&
          !row.terminalLimit,
        reply
      );
      listed.push(...(names ?? []));
      for (const [surface, page] of [
        ['mcp', reply],
        ['cli', other],
      ]) {
        const cursor = page.next?.input?.cursor;
        const valid =
          offset + SIZE < NAMES.length
            ? page.next?.tool === tool &&
              typeof cursor === 'string' &&
              cursor.length > 0 &&
              !cursors[surface].has(cursor)
            : !page.next;
        run.check(
          `${label}: ${surface} advances once or ends at the bound`,
          valid,
          page.next
        );
        if (!valid) return;
        if (cursor) cursors[surface].add(cursor);
      }
      input = reply.next?.input;
      cliInput = other.next?.input;
    }
    run.check(
      'finite provider exhausted with each identity exactly once',
      isDeepStrictEqual(listed, NAMES) && new Set(listed).size === NAMES.length,
      listed
    );
  } finally {
    const closed = await mcp.close();
    run.check('isolated MCP exited', closed);
    await execute(run.bin, ['cache', 'clear', '--json'], cli);
  }
}

async function finitePages(run, fixture) {
  const root = fs.mkdtempSync(path.join(run.env.TMPDIR, 'provider-pages-'));
  const requests = [];
  let proxy;
  try {
    proxy = await startRegistryProxy(root, {
      hosts: [fixture.host],
      answer(req, url, sent) {
        if (url.hostname !== fixture.host) return undefined;
        if (
          fixture === owner &&
          req.method === 'POST' &&
          url.pathname === '/graphql'
        ) {
          const { query, variables } = JSON.parse(sent);
          if (variables?.login !== OWNER || !query?.includes('repositoryOwner'))
            return undefined;
          const count = { totalCount: NAMES.length };
          return {
            body: {
              data: {
                viewer: { login: 'fixture-reader' },
                repositoryOwner: {
                  __typename: 'Organization',
                  any: count,
                  public: count,
                },
              },
            },
          };
        }
        const offset = fixture.offset(url);
        if (
          req.method !== 'GET' ||
          !Number.isInteger(offset) ||
          offset < 0 ||
          offset >= NAMES.length
        )
          return undefined;
        requests.push(offset);
        return fixture.answer(url, offset, NAMES.slice(offset, offset + SIZE));
      },
    });
    await exercise(run, fixture, root, proxy, requests);
    run.check(
      'no unhandled or out-of-scope synthetic requests',
      !proxy.unhandled.length && !proxy.denied.length,
      [...proxy.unhandled, ...proxy.denied]
    );
  } finally {
    await proxy?.close();
    fs.rmSync(root, { recursive: true, force: true });
  }
}

export const providerPageCases = [owner, npm].map(fixture => [
  fixture.tool,
  'synthetic upstream pages through exhaustion',
  run => finitePages(run, fixture),
]);
