// GitHub tier: the GitHub readers, artifactSearch, securityCheck and ghCloneRepo against the provider's own answer
// (`gh api`, the npm registry, OSV), at pinned tags and commits wherever the target can move.
import { spawnSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import { data, errorOf, rows } from './harness.mjs';
import { unnumbered } from './fixtures.mjs';

const OWNER = 'BurntSushi';
const REPO = 'ripgrep';
const TAG = '14.1.1';
const BASE_TAG = '14.1.0';
const PR = { owner: 'rust-lang', repo: 'rust-analyzer', number: 20000 };
const text = value => JSON.stringify(value);

/** `gh api <endpoint>` parsed as JSON; `paginate` joins every page's array. */
export function ghApi(endpoint, { paginate = false } = {}) {
  const args = [
    'api',
    endpoint,
    ...(paginate ? ['--paginate', '--slurp'] : []),
  ];
  const ran = spawnSync('gh', args, { encoding: 'utf8', maxBuffer: 2 ** 28 });
  if (ran.status !== 0)
    throw new Error(
      `gh ${args.join(' ')} failed: ${ran.stderr.trim().slice(0, 300)}`
    );
  const parsed = JSON.parse(ran.stdout);
  return paginate ? parsed.flat() : parsed;
}

/** A file's text at a ref, from the contents API. */
const fileAt = (file, ref) =>
  Buffer.from(
    ghApi(`repos/${OWNER}/${REPO}/contents/${file}?ref=${ref}`).content,
    'base64'
  ).toString('utf8');
/**
 * Every changed file path a history reply names, whatever its row shape: a `path`/`filename` field, a plain row
 * ("M +1 -0 a/b.rs" or "a/b.rs") or a folder group ({"a/": ["M +1 -0 b.rs"]}).
 */
export function changedPaths(value) {
  const out = new Set();
  const name = row => String(row).split(' ').at(-1);
  const visit = node => {
    if (Array.isArray(node)) return node.forEach(visit);
    if (!node || typeof node !== 'object') return;
    for (const [key, inner] of Object.entries(node)) {
      if (key === 'files' && Array.isArray(inner))
        for (const entry of inner) {
          if (typeof entry === 'string') out.add(name(entry));
          else if (entry && typeof entry === 'object') {
            if (entry.path ?? entry.filename)
              out.add(entry.path ?? entry.filename);
            for (const [dir, rows] of Object.entries(entry))
              if (dir.endsWith('/') && Array.isArray(rows))
                for (const row of rows) out.add(`${dir}${name(row)}`);
          }
        }
      visit(inner);
    }
  };
  visit(value);
  return out;
}

const contentOf = pages => pages.map(page => data(page).content ?? '').join('');
const repo = extra => ({ owner: OWNER, repo: REPO, ...extra });

export const githubCases = [
  [
    'ghSearchRepo',
    'get, search, list',
    async run => {
      const truth = ghApi(`repos/${OWNER}/${REPO}`);
      const get = await run.call('ghSearchRepo', {
        queries: [{ operation: 'get', owner: OWNER, repo: REPO }],
      });
      run.check(
        'get states the default branch',
        text(data(get)).includes(truth.default_branch),
        data(get)
      );
      const search = await run.call('ghSearchRepo', {
        queries: [
          {
            operation: 'search',
            keywords: ['ripgrep'],
            owner: OWNER,
            limit: 3,
          },
        ],
      });
      run.check(
        'search finds the repository',
        text(data(search)).includes(`${OWNER}/${REPO}`) ||
          text(data(search)).includes(`"${REPO}"`),
        data(search)
      );
      const list = await run.call('ghSearchRepo', {
        queries: [{ operation: 'list', owner: OWNER, limit: 100 }],
      });
      run.check(
        "list names the owner's repositories",
        text(data(list)).includes(REPO),
        Object.keys(data(list))
      );
    },
  ],
  [
    'ghStructure',
    'tree, refs, languages',
    async run => {
      const dirs = ghApi(`repos/${OWNER}/${REPO}/contents/crates?ref=${TAG}`)
        .map(entry => entry.name)
        .sort();
      const tree = await run.call('ghStructure', {
        queries: [
          repo({ operation: 'tree', path: 'crates', ref: TAG, maxDepth: 1 }),
        ],
      });
      run.check(
        'tree lists the folder as GitHub does',
        dirs.every(name => text(data(tree)).includes(name)),
        { want: dirs }
      );
      const commit = ghApi(`repos/${OWNER}/${REPO}/commits/${TAG}`).sha;
      const refs = await run.call('ghStructure', {
        queries: [repo({ operation: 'refs', ref: TAG })],
      });
      run.check(
        'refs resolves the tag to its commit',
        text(data(refs)).includes(commit),
        data(refs)
      );
      const languages = Object.keys(ghApi(`repos/${OWNER}/${REPO}/languages`));
      const lang = await run.call('ghStructure', {
        queries: [repo({ operation: 'languages' })],
      });
      run.check(
        "languages equal GitHub's",
        languages.every(name => text(data(lang)).includes(name)),
        { want: languages }
      );
    },
  ],
  [
    'ghGetFileContent',
    'views and selectors against the contents API',
    async run => {
      const toml = fileAt('Cargo.toml', TAG).split('\n');
      const range = await run.call('ghGetFileContent', {
        queries: [
          repo({
            path: 'Cargo.toml',
            ref: TAG,
            ranges: [{ startLine: 1, endLine: 12 }],
          }),
        ],
      });
      run.check(
        'a read without view is the exact lines',
        unnumbered(data(range).content ?? '') ===
          toml.slice(0, 12).join('\n') && data(range).minified === undefined,
        data(range)
      );
      const exact = await run.call('ghGetFileContent', {
        queries: [
          repo({
            path: 'Cargo.toml',
            ref: TAG,
            ranges: [{ startLine: 1, endLine: 12 }],
            view: 'content',
          }),
        ],
      });
      run.check(
        'view content equals the default',
        data(exact).content === data(range).content,
        data(exact)
      );
      const wanted = toml.flatMap((line, i) =>
        /^version/.test(line) ? [i + 1] : []
      );
      const match = await run.call('ghGetFileContent', {
        queries: [
          repo({
            path: 'Cargo.toml',
            ref: TAG,
            matchString: ['^version'],
            regexEngine: 'rust',
          }),
        ],
      });
      const got = (data(match).content ?? '')
        .split('\n')
        .filter(Boolean)
        .map(line => Number(line.split('\t')[0]))
        .filter(Number.isFinite);
      run.check(
        "matchString lines equal the file's",
        wanted.every(line => got.includes(line)),
        { got, wanted }
      );
      const compact = await run.call('ghGetFileContent', {
        queries: [
          repo({
            path: 'crates/core/main.rs',
            ref: TAG,
            ranges: [{ startLine: 1, endLine: 40 }],
            view: 'compact',
          }),
        ],
      });
      run.check(
        'view compact says minified and keeps line numbers',
        data(compact).minified === true &&
          /^\d+\t/m.test(data(compact).content ?? ''),
        data(compact)
      );
      const symbols = await run.call('ghGetFileContent', {
        queries: [
          repo({ path: 'crates/core/main.rs', ref: TAG, view: 'symbols' }),
        ],
      });
      run.check(
        'view symbols lists main',
        text(data(symbols)).includes('main'),
        data(symbols)
      );
      const refused = await run.call('ghGetFileContent', {
        queries: [repo({ path: 'Cargo.toml', ref: TAG, startLine: 1 })],
      });
      run.check(
        'a row-level startLine names ranges',
        errorOf(refused) && text(refused).includes('ranges'),
        refused
      );
    },
  ],
  [
    'ghGetFileContent',
    'a whole file rebuilt from its pages',
    async run => {
      const file = 'crates/core/main.rs';
      const truth = fileAt(file, TAG).replace(/\n$/, '');
      const input = {
        queries: [repo({ path: file, ref: TAG })],
        responseChars: 3000,
      };
      const pages = await run.pages('ghGetFileContent', input);
      run.check(
        'pages rebuild the file exactly once',
        unnumbered(contentOf(pages)) === truth,
        { pages: pages.length, got: contentOf(pages).length }
      );
      run.walkCli('ghGetFileContent', input);
    },
  ],
  [
    'ghSearchCode',
    'hits hold the keyword; pages',
    async run => {
      const input = { queries: [repo({ keywords: ['fn main'], limit: 2 })] };
      const reply = await run.call('ghSearchCode', input);
      const matches = (data(reply).files ?? []).flatMap(file =>
        (file.matches ?? []).map(match => match.value ?? match)
      );
      run.check(
        'every hit line holds the keyword',
        matches.length > 0 &&
          matches.every(value => text(value).includes('fn main')),
        matches.slice(0, 3)
      );
      run.check(
        'hits name the commit they were read at',
        /[0-9a-f]{40}/.test(text(reply)),
        Object.keys(data(reply))
      );
      run.walkCli('ghSearchCode', input);
    },
  ],
  [
    'ghSearchHistory',
    'commits, pull requests, issues',
    async run => {
      const file = 'crates/core/main.rs';
      const truth = ghApi(
        `repos/${OWNER}/${REPO}/commits?path=${file}&per_page=5`
      ).map(commit => commit.sha);
      const commits = await run.call('ghSearchHistory', {
        queries: [repo({ operation: 'commit', path: file, limit: 5 })],
      });
      run.check(
        "the newest commits of a path equal GitHub's",
        truth.every(sha => text(data(commits)).includes(sha.slice(0, 12))),
        { want: truth }
      );
      const pulls = await run.call('ghSearchHistory', {
        queries: [repo({ operation: 'pullRequest', limit: 3 })],
      });
      run.check(
        'pull requests come with their numbers',
        /"number":\d+/.test(text(data(pulls))),
        Object.keys(data(pulls))
      );
      const issues = await run.call('ghSearchHistory', {
        queries: [repo({ operation: 'issue', limit: 3 })],
      });
      run.check(
        'issues come with their numbers',
        /"number":\d+/.test(text(data(issues))),
        Object.keys(data(issues))
      );
    },
  ],
  [
    'ghGetHistoryItem',
    'pull request files, commit, compare, issue',
    async run => {
      const truthFiles = ghApi(
        `repos/${PR.owner}/${PR.repo}/pulls/${PR.number}/files?per_page=100`,
        { paginate: true }
      )
        .map(file => file.filename)
        .sort();
      const input = {
        queries: [{ operation: 'pullRequest', ...PR, sections: ['files'] }],
        responseChars: 4000,
      };
      const pages = await run.pages('ghGetHistoryItem', input);
      const seen = changedPaths(pages);
      run.check(
        "the pull request's files equal GitHub's",
        truthFiles.every(file => seen.has(file)),
        {
          want: truthFiles.length,
          missing: truthFiles.filter(file => !seen.has(file)).slice(0, 5),
        }
      );
      run.walkCli('ghGetHistoryItem', input);
      const sha = ghApi(`repos/${OWNER}/${REPO}/commits/${TAG}`).sha;
      const commit = await run.call('ghGetHistoryItem', {
        queries: [repo({ operation: 'commit', ref: sha })],
      });
      const headline = ghApi(
        `repos/${OWNER}/${REPO}/commits/${sha}`
      ).commit.message.split('\n')[0];
      run.check(
        'a commit states its message',
        text(data(commit)).includes(headline.slice(0, 40)),
        { headline }
      );
      const compared = ghApi(
        `repos/${OWNER}/${REPO}/compare/${BASE_TAG}...${TAG}`
      ).files.map(file => file.filename);
      const summary = await run.call('ghGetHistoryItem', {
        queries: [
          repo({ operation: 'compare', baseRef: BASE_TAG, headRef: TAG }),
        ],
      });
      run.check(
        'compare states how many files changed',
        data(summary).changedFileCount === compared.length,
        { got: data(summary).changedFileCount, want: compared.length }
      );
      // The file list is a branch of the summary row (next.files), walked to its end.
      const lead = data(summary).next?.files;
      const files = lead
        ? await run.pages(lead.tool, lead.input, { label: 'compare files' })
        : [];
      const compareSeen = changedPaths(files);
      run.check(
        'compare files lists the files GitHub compares',
        compared.every(file => compareSeen.has(file)),
        {
          want: compared.length,
          missing: compared.filter(file => !compareSeen.has(file)).slice(0, 5),
        }
      );
      if (lead) run.walkCli(lead.tool, lead.input, { label: 'compare files' });
      const issue = ghApi(`repos/${OWNER}/${REPO}/issues/1`);
      const item = await run.call('ghGetHistoryItem', {
        queries: [repo({ operation: 'issue', number: 1 })],
      });
      run.check(
        'an issue states its title',
        text(data(item)).includes(issue.title.slice(0, 30)),
        { title: issue.title }
      );
    },
  ],
  [
    'artifactSearch',
    'resolve and search against the registry',
    async run => {
      const registry = await (
        await fetch('https://registry.npmjs.org/zod/3.22.4')
      ).json();
      const resolve = await run.call('artifactSearch', {
        queries: [
          {
            operation: 'resolve',
            ecosystem: 'npm',
            packageName: 'zod',
            version: '3.22.4',
          },
        ],
      });
      run.check(
        "resolve names the registry's repository",
        (data(resolve).artifacts ?? []).some(artifact =>
          text(registry.repository).includes(
            `${artifact.owner}/${artifact.repo}`
          )
        ),
        data(resolve)
      );
      const details = await run.call('artifactSearch', {
        queries: [
          {
            operation: 'resolve',
            ecosystem: 'npm',
            packageName: 'zod',
            version: '3.22.4',
            view: 'details',
          },
        ],
      });
      run.check(
        'view details adds registry metadata',
        text(data(details)).length > text(data(resolve)).length,
        Object.keys(data(details))
      );
      const search = await run.call('artifactSearch', {
        queries: [
          {
            operation: 'search',
            ecosystem: 'npm',
            keywords: ['schema validation'],
            limit: 3,
            view: 'summary',
          },
        ],
      });
      run.check(
        'search returns packages',
        !errorOf(search) && /"(name|packageName)":/.test(text(data(search))),
        data(search)
      );
    },
  ],
  [
    'securityCheck',
    'every operation; verdicts against OSV',
    async run => {
      const osv = await (
        await fetch('https://api.osv.dev/v1/query', {
          method: 'POST',
          body: JSON.stringify({
            package: { name: 'lodash', ecosystem: 'npm' },
            version: '4.17.20',
          }),
        })
      ).json();
      const ids = (osv.vulns ?? []).map(vuln => [
        vuln.id,
        ...(vuln.aliases ?? []),
      ]);
      const pkg = await run.call('securityCheck', {
        queries: [
          {
            operation: 'package',
            ecosystem: 'npm',
            packageName: 'lodash',
            version: '4.17.20',
            view: 'summary',
          },
        ],
      });
      run.check(
        'every OSV advisory is reported',
        ids.length > 0 &&
          ids.every(names =>
            names.some(name => text(data(pkg)).includes(name))
          ),
        { osv: ids.map(names => names[0]) }
      );
      const details = await run.call('securityCheck', {
        queries: [
          {
            operation: 'package',
            ecosystem: 'npm',
            packageName: 'lodash',
            version: '4.17.20',
            view: 'details',
          },
        ],
      });
      run.check(
        'view details holds the whole records',
        text(data(details)).length > text(data(pkg)).length,
        Object.keys(data(details))
      );
      const url = await run.call('securityCheck', {
        queries: [{ operation: 'url', url: 'pkg:npm/lodash@4.17.20' }],
      });
      run.check(
        'a purl gives the same advisories',
        ids.every(names => names.some(name => text(data(url)).includes(name))),
        data(url)
      );
      const advisory = await run.call('securityCheck', {
        queries: [
          { operation: 'advisory', id: ids[0]?.[0] ?? 'GHSA-35jh-r3h4-6jhm' },
        ],
      });
      run.check('an advisory id is read', !errorOf(advisory), advisory);
      const sha = ghApi(`repos/${OWNER}/${REPO}/commits/${TAG}`).sha;
      const commit = await run.call('securityCheck', {
        queries: [repo({ operation: 'commit', ref: sha })],
      });
      run.check('a commit is checked', !errorOf(commit), commit);
      const repository = await run.call('securityCheck', {
        queries: [repo({ operation: 'repository' })],
      });
      run.check('a repository is checked', !errorOf(repository), repository);
      const refused = await run.call('securityCheck', {
        queries: [
          {
            operation: 'url',
            url: 'pkg:npm/ghp_%31%3234567890abcdefghijklmnopqrstuvwxyzABCD@1.0.0',
            preview: true,
          },
        ],
      });
      run.check(
        'a credential in a URL is refused before any request',
        /credential/.test(errorOf(refused) ?? ''),
        refused
      );
    },
  ],
  [
    'ghCloneRepo',
    'sparse clone, then local tools',
    async run => {
      const prefix = 'crates/globset/';
      const tree = ghApi(`repos/${OWNER}/${REPO}/git/trees/${TAG}?recursive=1`)
        .tree.filter(
          entry => entry.type === 'blob' && entry.path.startsWith(prefix)
        )
        .map(entry => entry.path);
      const clone = await run.call('ghCloneRepo', {
        queries: [repo({ ref: TAG, paths: ['crates/globset'] })],
      });
      const local = data(clone).location?.path;
      run.check(
        'the clone names its local path',
        local && fs.existsSync(local),
        data(clone)
      );
      if (!local) return;
      const listed = await run.pages(
        'structureSearch',
        {
          queries: [
            {
              operation: 'files',
              path: path.join(local, 'crates/globset'),
              entryType: 'file',
              view: 'paths',
            },
          ],
        },
        { label: 'clone listing' }
      );
      const names = listed.flatMap(page =>
        (data(page).files ?? []).flatMap(entry =>
          typeof entry === 'string'
            ? [entry]
            : (entry.files ?? []).map(name => `${entry.dir}/${name}`)
        )
      );
      run.check(
        "the clone holds exactly the tree's files",
        names.length === tree.length &&
          tree.every(file =>
            names.some(name => name.endsWith(file.slice(prefix.length)))
          ),
        { got: names.length, want: tree.length }
      );
      const again = await run.call('ghCloneRepo', {
        queries: [repo({ ref: TAG, paths: ['crates/globset'] })],
      });
      run.check(
        'a second clone of the same ref reuses the checkout',
        data(again).location?.path === local &&
          data(again).location?.reused === true,
        data(again)
      );
    },
  ],
];

/** Every row the GitHub cases saw, for coverage. */
export const githubRows = cases =>
  cases.flatMap(entry => entry.calls.flatMap(call => rows(call.reply)));
