// Synthetic upstream pagination. These cases never extend the public recordings.
// Each surface starts cold and uses its own cursors and its own provider cache.
import { fixtureBinary } from './workers.mjs';
import fs from 'node:fs';
import path from 'node:path';
import { isDeepStrictEqual } from 'node:util';
import { startRegistryProxy } from '../providers/mock-registry-proxy.mjs';
import { continuation, data, environment, mcpSession } from './harness.mjs';

const OWNER = 'octocode-fixture';
const NAMES = ['proof-a', 'proof-b', 'proof-c', 'proof-d', 'proof-e'];
const SIZE = 2;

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
    return undefined;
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
    return undefined;
  },
  // npm checks the boundary of each later window with an overlapping
  // two-row probe. Those rows must never be emitted twice.
  requests: offset => (offset ? [offset, offset - 1] : [offset]),
  answer(_url, offset, names) {
    return {
      body: {
        total: NAMES.length,
        objects: names.map((name, index) => ({
          package: {
            name,
            version: '1.0.0',
            links: { repository: `https://github.com/${OWNER}/${name}` },
          },
          downloads: { monthly: offset + index },
        })),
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
  const { bin, drain } = fixtureBinary(run.bin, root);
  const mcp = await mcpSession(bin, {
    ...options,
    timeoutMs: options.timeout,
  });
  const isolated = run.inSession(mcp, { ...options, bin });
  const listed = [];
  const resume = continuation(tool);
  const resumeCli = continuation(tool);
  let input = { queries: [query] };
  try {
    // The proxy runs on this event loop, so invoke the CLI asynchronously.
    for (let offset = 0; offset < NAMES.length; offset += SIZE) {
      const label = `synthetic provider offset ${offset}`;
      const start = requests.length;
      let middle;
      const reply = await isolated.call(tool, input, {
        label,
        invokeCli: async (name, request) => {
          middle = requests.length;
          return isolated.asyncCli(name, request, cli);
        },
        onCli: (ran, request) => resumeCli(ran.reply, request),
      });
      const entry = run.current.calls.at(-1);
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
      if (fixture === npm) {
        run.check(
          `${label}: search summary preserves downloads and leaves source to resolve`,
          row.artifacts?.every((hit, index) =>
            typeof hit === 'string'
              ? hit.split(' ').includes(`downloadsMonthly=${offset + index}`) &&
                !/ (owner|repo|publishedAt)=/.test(hit)
              : hit.downloadsMonthly === offset + index &&
                !hit.owner &&
                !hit.repo &&
                !hit.publishedAt
          ),
          row.artifacts
        );
      }
      listed.push(...(names ?? []));
      input = resume(reply, input);
      if (
        !run.check(
          `${label}: provider advances or ends at the bound`,
          Boolean(input) === offset + SIZE < NAMES.length,
          reply.next
        )
      )
        return;
    }
    run.check(
      'finite provider exhausted with each identity exactly once',
      isDeepStrictEqual(listed, NAMES) && new Set(listed).size === NAMES.length,
      listed
    );
  } finally {
    const closed = await mcp.close();
    run.check('isolated MCP exited', closed);
    await drain();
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
