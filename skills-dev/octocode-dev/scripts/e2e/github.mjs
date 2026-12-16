// GitHub tier: the GitHub readers, artifactSearch, securityCheck and ghCloneRepo against the provider's own answer
// (`gh api`, the npm registry, OSV), at pinned tags and commits wherever the target can move.
import { tapedCommand, tapedFetch } from '../providers/tape.mjs';
import fs from 'node:fs';
import path from 'node:path';
import { data, errorOf, rows } from './harness.mjs';
import { providerPageCases } from './provider-pages.mjs';
import { cliMarksCases } from './cli-marks.mjs';
import {
  GUTTER,
  listingEntries,
  rowLine,
  sourceRow,
  unnumbered,
} from './fixtures.mjs';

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
  const ran = tapedCommand('gh', args);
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

/**
 * A ghSearchHistory row split at its first ": ": the space-separated facts before it and the title after it. A
 * one-line row reads `<facts>: <title>`; a row that keeps its object form has no head.
 */
export function rowHead(row) {
  if (typeof row !== 'string') return undefined;
  const cut = row.indexOf(': ');
  return {
    facts: (cut < 0 ? row : row.slice(0, cut)).split(' '),
    title: cut < 0 ? '' : row.slice(cut + 2),
  };
}

/**
 * A ghSearchRepo repository row as `{owner, repo, facts, description}`: `<owner>/<repo>[ k=v…][: description]`, or
 * `<repo>…` when the owner is stated once (on `data.owner`, or left out as the request's own `owner`); `facts` maps
 * each `k=v`. A row that keeps its object form is read as it stands.
 */
export function repoRow(row, owner) {
  const head = rowHead(row);
  if (!head)
    return {
      owner: row?.owner ?? owner,
      repo: row?.repo,
      facts: row ?? {},
      description: row?.description,
    };
  const [name, ...pairs] = head.facts;
  const slash = name.indexOf('/');
  const facts = {};
  for (const pair of pairs) {
    const equals = pair.indexOf('=');
    if (equals > 0) facts[pair.slice(0, equals)] = pair.slice(equals + 1);
    else facts[pair] = undefined;
  }
  return {
    owner: slash < 0 ? owner : name.slice(0, slash),
    repo: slash < 0 ? name : name.slice(slash + 1),
    facts,
    description: head.title || undefined,
  };
}

/** Every repository row of a ghSearchRepo reply, its owner from the row, `data.owner` or the request. */
const reposOf = (reply, owner) =>
  (data(reply).repositories ?? []).map(row =>
    repoRow(row, data(reply).owner ?? owner)
  );

/**
 * A pull request or issue row (`<number> <createdAt> <author> <state>: <title>`, or the object form) as
 * `{number, createdAt, author}`; a value the row does not state reads undefined, never a default.
 */
export function issueRow(row) {
  const head = rowHead(row);
  if (!head)
    return {
      number: row?.number,
      createdAt: row?.createdAt,
      author: row?.author,
    };
  const [number, createdAt, author] = head.facts;
  return {
    number: /^\d+$/.test(number ?? '') ? Number(number) : undefined,
    createdAt,
    author,
  };
}

/** A positive walk must actually use opaque cursors and end in evidence. */
function checkWalk(run, tool, pages) {
  const steps = pages.slice(0, -1).map(page => page.next);
  const cursors = steps.map(step => step?.input?.cursor);
  run.check(
    `${tool} follows distinct cursors to a final evidence page`,
    steps.length > 0 &&
      steps.every(step => step?.tool === tool) &&
      cursors.every(cursor => typeof cursor === 'string' && cursor.length) &&
      new Set(cursors).size === steps.length &&
      pages.every(page => !errorOf(page) && !data(page).partialReasons) &&
      !pages.at(-1).next,
    { pages: pages.length, distinct: new Set(cursors).size }
  );
}

export const githubCases = [
  ...providerPageCases,
  ...cliMarksCases,
  [
    'ghSearchRepo',
    'get, search, list',
    async run => {
      const truth = ghApi(`repos/${OWNER}/${REPO}`);
      const get = await run.call('ghSearchRepo', {
        queries: [{ operation: 'get', owner: OWNER, repo: REPO }],
      });
      const got = reposOf(get, OWNER);
      run.check(
        'get states the default branch',
        got.length === 1 &&
          got[0].owner === OWNER &&
          got[0].repo === REPO &&
          (got[0].facts.defaultBranch ?? data(get).defaultBranch) ===
            truth.default_branch &&
          got[0].description === truth.description,
        { got, want: truth.default_branch }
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
      const found = reposOf(search, OWNER).find(
        row => row.owner === OWNER && row.repo === REPO
      );
      run.check(
        'search finds the repository',
        found?.description === truth.description,
        data(search)
      );
      const list = await run.call('ghSearchRepo', {
        queries: [{ operation: 'list', owner: OWNER, limit: 100 }],
      });
      const owned = reposOf(list, OWNER);
      run.check(
        "list names the owner's repositories",
        owned.length > 0 &&
          owned.every(row => row.owner === OWNER && row.repo) &&
          owned.some(row => row.repo === REPO),
        { rows: owned.length, first: owned[0] }
      );
    },
  ],
  [
    'ghSearchRepo',
    'small search pages and a missing owner in a mixed batch',
    async run => {
      const truth = ghApi(`repos/${OWNER}/${REPO}`);
      // Keep the provider page size from the ordinary search. Only the
      // response budget splits that page, so the same recording suffices.
      const input = {
        queries: [
          { operation: 'search', owner: OWNER, keywords: [REPO], limit: 3 },
        ],
        responseChars: 320,
      };
      const pages = await run.pages('ghSearchRepo', input, { max: 10 });
      checkWalk(run, 'ghSearchRepo', pages);
      const found = pages.flatMap(page => reposOf(page, OWNER));
      const total = data(pages[0]).pagination?.total;
      const names = found.map(row => row.repo);
      run.check(
        'all reported repositories appear once under the requested owner',
        names.length === total &&
          new Set(names).size === total &&
          found.every(row => row.owner === OWNER && row.repo) &&
          found.some(
            row => row.repo === REPO && row.description === truth.description
          ),
        { total, names }
      );
      run.walkCli('ghSearchRepo', input);
      const mixed = await run.call('ghSearchRepo', {
        queries: [
          repo({ operation: 'get' }),
          { operation: 'search', repo: REPO },
        ],
      });
      const [good, bad] = mixed.results ?? [];
      run.check(
        'a repo without owner fails only its own row and names the missing scope',
        good?.index === 0 &&
          reposOf(mixed, OWNER)[0]?.description === truth.description &&
          bad?.index === 1 &&
          bad.status === 'error' &&
          bad.data?.errorCode === 'invalidInput' &&
          /owner/.test(bad.data.error) &&
          !bad.data.next &&
          !mixed.next,
        mixed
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
    'ghStructure',
    'pinned pages and a relative glob repair',
    async run => {
      const commit = ghApi(`repos/${OWNER}/${REPO}/commits/${TAG}`).sha;
      const expected = ghApi(
        `repos/${OWNER}/${REPO}/contents/crates?ref=${TAG}`
      )
        .map(entry => entry.path + (entry.type === 'dir' ? '/' : ''))
        .sort();
      const tree = repo({
        operation: 'tree',
        path: 'crates',
        ref: TAG,
        maxDepth: 1,
      });
      const input = { queries: [{ ...tree, limit: 3 }] };
      const pages = await run.pages('ghStructure', input, {
        max: expected.length,
      });
      checkWalk(run, 'ghStructure', pages);
      const paths = pages.flatMap(page =>
        listingEntries(data(page)).map(entry => entry.path)
      );
      run.check(
        'every page stays on the tag commit and the walk equals its full directory',
        pages.every(page => data(page).commitSha === commit) &&
          text(paths.toSorted()) === text(expected),
        { paths, expected, commit }
      );
      run.walkCli('ghStructure', input);
      const empty = await run.call('ghStructure', {
        queries: [{ ...tree, include: ['crates/core/'] }],
      });
      const repair = data(empty).related?.find(
        call => call.tool === 'ghStructure'
      );
      const corrected = repair?.input?.queries?.[0];
      run.check(
        'a repeated root yields an empty listing and a pinned relative glob',
        empty.results?.[0]?.status === 'empty' &&
          data(empty).files?.length === 0 &&
          !empty.next &&
          corrected?.ref === commit &&
          corrected.path === tree.path &&
          text(corrected.include) === text(['core/']) &&
          !corrected.materialize,
        empty
      );
      if (repair) {
        const fixed = await run.call(repair.tool, repair.input);
        run.check(
          'the advertised repair returns only the requested directory',
          data(fixed).commitSha === commit &&
            !fixed.next &&
            text(listingEntries(data(fixed)).map(entry => entry.path)) ===
              text(['crates/core/']),
          fixed
        );
      }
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
        .map(rowLine)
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
          (data(compact).content ?? '')
            .split('\n')
            .some(line => GUTTER.test(line)),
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
      const span = await run.call('ghGetFileContent', {
        queries: [
          repo({ path: 'Cargo.toml', ref: TAG, startLine: 2, endLine: 3 }),
        ],
      });
      run.check(
        'startLine and endLine beside path read exactly those lines, and say so',
        /^2:.*\n3:[^\n]*\n?$/.test(data(span).content ?? '') &&
          text(span).includes('startLine as ranges[0].startLine'),
        span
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
    'path projection to a single pinned source citation',
    async run => {
      const phrase = 'fn main';
      const path = 'crates/core/main.rs';
      const pages = await run.pages('ghSearchCode', {
        queries: [repo({ keywords: [phrase], fields: ['path'] })],
      });
      const ref = data(pages[0]).commitSha;
      const selected = pages.some(page =>
        data(page).files?.some(
          file => file.path === path || file.alsoAt?.includes(path)
        )
      );
      const pinned =
        /^[a-f0-9]{40}$/.test(ref) &&
        pages.every(page => data(page).commitSha === ref);
      run.check(
        'the searched entry has one immutable revision',
        pinned && selected,
        { ref, selected }
      );
      if (!pinned || !selected) return;

      // A single cold read has a different provider request from a batch.
      // An explicit input SHA can be omitted from the lean response.
      const result = await run.call('ghGetFileContent', {
        queries: [repo({ path, ref, matchString: [phrase] })],
      });
      const body = data(result);
      const matches = (body.content ?? '')
        .split('\n')
        .map(sourceRow)
        .filter(row => row?.text.includes(phrase));
      const valid =
        !errorOf(result) &&
        matches.length > 0 &&
        (body.commitSha ?? ref) === ref &&
        (body.path ?? path) === path;
      run.check('one pinned file returns a numbered hit', valid, result);
      if (!valid) return;
      const source = fileAt(path, ref).split('\n');
      run.check(
        'each citation matches the contents API at the search SHA',
        matches.every(
          row => row.line >= 1 && row.text === source[row.line - 1]
        ),
        matches.map(row => row.line)
      );
    },
  ],
  [
    'ghSearchCode',
    'hits hold the keyword; pages',
    async run => {
      const input = { queries: [repo({ keywords: ['fn main'], limit: 2 })] };
      const pages = await run.pages('ghSearchCode', input);
      checkWalk(run, 'ghSearchCode', pages);
      const commits = pages.map(page => data(page).commitSha);
      run.check(
        'all search pages name the same resolved commit',
        /^[a-f0-9]{40}$/.test(commits[0]) && new Set(commits).size === 1,
        commits
      );
      const files = pages.flatMap(page => data(page).files ?? []);
      const paths = files.flatMap(file => [file.path, ...(file.alsoAt ?? [])]);
      const reported = data(pages[0]).reportedFiles;
      run.check(
        'this small search returns every reported file exactly once over MCP',
        reported > 0 &&
          paths.length === reported &&
          new Set(paths).size === reported &&
          paths.every(Boolean),
        { reported, paths }
      );
      const matches = files.flatMap(file =>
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
        pages.every(page => /[0-9a-f]{40}/.test(text(page))),
        pages.map(page => Object.keys(data(page)))
      );
      run.walkCli('ghSearchCode', input);
      const excluded = await run.call('ghSearchCode', {
        queries: [{ ...input.queries[0], exclude: ['**'] }],
      });
      run.check(
        'excluding all paths explains the missing hits and ends without a retry',
        excluded.results?.[0]?.status === 'empty' &&
          data(excluded).files?.length === 0 &&
          data(excluded).reportedFiles === reported &&
          /exclude/.test(text(data(excluded).warnings)) &&
          !data(excluded).partialReasons &&
          !data(excluded).next &&
          !excluded.next,
        excluded
      );
      const invalid = await run.call('ghSearchCode', {
        queries: [{ owner: OWNER, ref: TAG, keywords: ['fn main'] }],
      });
      run.check(
        'an owner-wide search cannot claim to resolve a single ref',
        data(invalid).errorCode === 'invalidInput' &&
          /ref/.test(errorOf(invalid)) &&
          /repo/.test(errorOf(invalid)) &&
          !invalid.next &&
          !data(invalid).next,
        invalid
      );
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
      // Each listing's rows against GitHub's own listing of the same request: the REST pull request list (newest
      // created first, every state) and the issue search the tool runs (`is:issue` pages count issues only).
      const sameRows = (got, want) =>
        want.length > 0 &&
        got.length === want.length &&
        got.every(
          (row, at) =>
            row.number === want[at].number &&
            row.createdAt === want[at].createdAt &&
            row.author === want[at].author
        );
      const fact = item => ({
        number: item.number,
        createdAt: item.created_at,
        author: item.user?.login,
      });
      const pulls = await run.call('ghSearchHistory', {
        queries: [repo({ operation: 'pullRequest', limit: 3 })],
      });
      const pullTruth = ghApi(
        `repos/${OWNER}/${REPO}/pulls?state=all&sort=created&direction=desc&per_page=3`
      ).map(fact);
      const pullRows = (data(pulls).pullRequests ?? []).map(issueRow);
      run.check(
        'pull requests come with their numbers',
        sameRows(pullRows, pullTruth),
        { got: pullRows, want: pullTruth }
      );
      const issues = await run.call('ghSearchHistory', {
        queries: [repo({ operation: 'issue', limit: 3 })],
      });
      const issueTruth = ghApi(
        `search/issues?q=${encodeURIComponent(`is:issue repo:${OWNER}/${REPO}`)}&per_page=3`
      ).items.map(fact);
      const issueRows = (data(issues).issues ?? []).map(issueRow);
      run.check(
        'issues come with their numbers',
        sameRows(issueRows, issueTruth),
        { got: issueRows, want: issueTruth }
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
        await tapedFetch('https://registry.npmjs.org/zod/3.22.4')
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
      const searchInput = {
        queries: [
          {
            operation: 'search',
            ecosystem: 'npm',
            keywords: ['schema validation'],
            limit: 3,
            view: 'summary',
          },
        ],
      };
      const search = await run.call('artifactSearch', searchInput);
      // A summary hit is an ArtifactLine ("<name>[@<version>] …") or, when
      // a value spells no token, the row object naming its package.
      const hits = data(search)?.artifacts ?? [];
      run.check(
        'search returns packages',
        !errorOf(search) &&
          hits.length > 0 &&
          hits.every(hit =>
            typeof hit === 'string'
              ? /^\S+/.test(hit)
              : typeof hit?.packageName === 'string'
          ),
        data(search)
      );
      // Rebuild the recorded provider page, never claim the registry ended.
      // One hit per reply is the worst case with this fixture.
      const split = [];
      const seen = new Set();
      let next = { ...searchInput, responseChars: 420 };
      for (
        let page = 0;
        page < hits.length && next && split.length < hits.length;
        page++
      ) {
        const reply = await run.call('artifactSearch', next, {
          cli: page === 0,
        });
        const chunk = data(reply)?.artifacts ?? [];
        if (errorOf(reply) || !chunk.length) break;
        split.push(...chunk);
        next = reply.next?.input;
        if (next) {
          if (
            reply.next.tool !== 'artifactSearch' ||
            typeof next.cursor !== 'string' ||
            seen.has(next.cursor)
          ) {
            run.check(
              'artifact page returns a fresh cursor for the same tool',
              false,
              reply.next
            );
            break;
          }
          seen.add(next.cursor);
        }
      }
      run.check(
        'smaller artifact pages preserve the ordered first result set and its remaining scope',
        seen.size > 1 &&
          text(split) === text(hits) &&
          Boolean(next) === Boolean(search.next),
        { split, hits, hasMore: Boolean(next) }
      );
    },
  ],
  [
    'securityCheck',
    'every operation; verdicts against OSV',
    async run => {
      const osv = await (
        await tapedFetch('https://api.osv.dev/v1/query', {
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
      const detailPages = await run.pages('securityCheck', {
        queries: [
          {
            operation: 'package',
            ecosystem: 'npm',
            packageName: 'lodash',
            version: '4.17.20',
            view: 'details',
          },
        ],
        responseChars: 8000,
      });
      const details = detailPages[0];
      run.check(
        'view details holds the whole records',
        text(data(details)).length > text(data(pkg)).length,
        Object.keys(data(details))
      );
      // An advisory can straddle pages. Check the union of identifiers and
      // the independent evidence at the end, not the count of fragments.
      const records = detailPages.map(page => data(page));
      const reported = text(records.flatMap(row => row?.advisories ?? []));
      run.check(
        'the security details walk reaches the scorecard and retains every OSV advisory',
        detailPages.length > 1 &&
          detailPages.every(page => !errorOf(page)) &&
          !detailPages.at(-1).next &&
          ids.every(names => names.some(name => reported.includes(name))) &&
          Boolean(records.at(-1)?.scorecard),
        { pages: detailPages.length, tail: Object.keys(records.at(-1) ?? {}) }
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
      const local = data(clone).path;
      const tag = ghApi(`repos/${OWNER}/${REPO}/commits/${TAG}`).sha;
      run.check(
        'the clone names its local path',
        typeof local === 'string' &&
          fs.existsSync(local) &&
          data(clone).commitSha === tag,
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
        listingEntries(data(page)).map(entry => entry.path ?? '')
      );
      run.check(
        "the clone holds exactly the tree's files",
        names.length === tree.length &&
          tree.every(file =>
            names.some(name => name.endsWith(file.slice(prefix.length)))
          ),
        { got: names.length, want: tree.length }
      );
      // The reply no longer says `reused`: the checkout on disk says it. The same folder, never made again.
      const born = fs.statSync(local).birthtimeMs;
      const again = await run.call('ghCloneRepo', {
        queries: [repo({ ref: TAG, paths: ['crates/globset'] })],
      });
      run.check(
        'a second clone of the same ref reuses the checkout',
        data(again).path === local &&
          data(again).commitSha === tag &&
          fs.statSync(local).birthtimeMs === born,
        data(again)
      );
    },
  ],
];

/** Every row the GitHub cases saw, for coverage. */
export const githubRows = cases =>
  cases.flatMap(entry => entry.calls.flatMap(call => rows(call.reply)));
