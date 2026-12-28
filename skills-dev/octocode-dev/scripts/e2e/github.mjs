// GitHub tier: the GitHub readers, artifactSearch, securityCheck and ghCloneRepo against the provider's own answer
// (`gh api`, the npm registry, OSV), at pinned tags and commits wherever the target can move.
import { securityCheck } from '@octocodeai/config/schema';
import { checkFetchBatch } from './fetch-batch.mjs';
import { checkMatchPages } from './match-pages.mjs';
import { tapedCommand, tapedFetch } from '../providers/tape.mjs';
import fs from 'node:fs';
import { isDeepStrictEqual } from 'node:util';
import path from 'node:path';
import {
  continuation,
  data,
  errorOf,
  rows,
  suggestedQueries,
  warningsOf,
} from './harness.mjs';
import { providerPageCases } from './provider-pages.mjs';
import { cliMarksCases } from './cli-marks.mjs';
import {
  GUTTER,
  listingEntries,
  matchRows,
  readContent,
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
  // Keep repeats visible. A continuation of an individual patch is the
  // same file, while a second file entry with the same name is a duplicate.
  const out = [];
  const name = row => String(row).replace(/^[A-Z] \+\d+ -\d+ /, '');
  const visit = node => {
    if (Array.isArray(node)) return node.forEach(visit);
    if (!node || typeof node !== 'object') return;
    for (const [key, inner] of Object.entries(node)) {
      if (key === 'files' && Array.isArray(inner))
        for (const entry of inner) {
          if (typeof entry === 'string') out.push(name(entry));
          else if (entry && typeof entry === 'object') {
            if (
              (entry.path ?? entry.filename) &&
              !entry.patchPagination?.offset
            )
              out.push(entry.path ?? entry.filename);
            for (const [dir, rows] of Object.entries(entry))
              if (dir.endsWith('/') && Array.isArray(rows))
                for (const row of rows) out.push(`${dir}${name(row)}`);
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

/** These fixtures must span multiple complete pages. Run.pages owns cursor validation. */
function checkWalk(run, tool, pages) {
  run.check(
    `${tool} spans multiple pages without partial results`,
    pages.length > 1 &&
      pages.every(
        page =>
          !errorOf(page) && !data(page).partialReasons && !data(page).isPartial
      ),
    { pages: pages.length }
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
      const got = reposOf(get);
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
      if (found) {
        const scope = { owner: found.owner, repo: found.repo };
        const tag = await run.call('ghStructure', {
          queries: [{ ...scope, operation: 'refs', ref: TAG }],
        });
        const ref = data(tag).commitSha;
        const expected = ghApi(`repos/${OWNER}/${REPO}/commits/${TAG}`).sha;
        if (
          run.check(
            'the discovered repository resolves the requested release',
            ref === expected,
            tag
          )
        ) {
          const history = await run.call('ghGetHistoryItem', {
            queries: [{ ...scope, operation: 'commit', ref }],
          });
          const release = ghApi(`repos/${OWNER}/${REPO}/commits/${expected}`);
          run.check(
            'the discovered revision leads to the same release commit',
            data(history).commitSha === expected &&
              data(history).message?.split('\n')[0] ===
                release.commit.message.split('\n')[0],
            history
          );
        }
      }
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
      const pages = await run.pages('ghSearchRepo', input);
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
        .map(entry => entry.path + (entry.type === 'dir' ? '/' : ''))
        .sort();
      const tree = await run.call('ghStructure', {
        queries: [
          repo({ operation: 'tree', path: 'crates', ref: TAG, maxDepth: 1 }),
        ],
      });
      run.check(
        'tree lists the folder as GitHub does',
        isDeepStrictEqual(
          listingEntries(data(tree))
            .map(entry => entry.path)
            .sort(),
          dirs
        ),
        { want: dirs, got: data(tree) }
      );
      const commit = ghApi(`repos/${OWNER}/${REPO}/commits/${TAG}`).sha;
      const refs = await run.call('ghStructure', {
        queries: [repo({ operation: 'refs', ref: TAG })],
      });
      run.check(
        'refs resolves the tag to its commit',
        data(refs).commitSha === commit && data(refs).refKind === 'tag',
        data(refs)
      );
      const languages = ghApi(`repos/${OWNER}/${REPO}/languages`);
      const lang = await run.call('ghStructure', {
        queries: [repo({ operation: 'languages' })],
      });
      run.check(
        "languages equal GitHub's",
        data(lang).unit === 'bytes' &&
          isDeepStrictEqual(data(lang).languages, languages),
        { want: languages, got: data(lang) }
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
      const pages = await run.pages('ghStructure', input);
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
      const subtrees = await run.pages('ghStructure', {
        queries: [{ ...tree, pathRegex: '^(core|cli)$', limit: 1 }],
      });
      const roots = subtrees.flatMap(page =>
        listingEntries(data(page)).map(entry => entry.path)
      );
      run.check(
        'tree regex sees names relative to the selected directory',
        roots.length > 0 &&
          isDeepStrictEqual(
            roots.toSorted(),
            expected.filter(path => /^crates\/(core|cli)\/$/.test(path))
          ),
        { roots, expected }
      );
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
      const { range, match } = await checkFetchBatch(run, 'ghGetFileContent', {
        range: { path: 'Cargo.toml', ranges: [{ startLine: 1, endLine: 12 }] },
        match: {
          path: 'Cargo.toml',
          matchString: ['^version'],
          regexEngine: 'rust',
        },
        scope: repo({ ref: TAG }),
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
      const windows = [
        { startLine: 1, endLine: 5 },
        { startLine: 4, endLine: 7 },
        { startLine: 10, endLine: 12 },
      ];
      const grouped = await run.call('ghGetFileContent', {
        queries: [repo({ path: 'Cargo.toml', ref: TAG, ranges: windows })],
      });
      const selected = (data(grouped).content ?? '')
        .split('\n')
        .map(sourceRow)
        .filter(Boolean)
        .map(({ line, text }) => [line, text]);
      const expected = toml.flatMap((line, i) =>
        line && windows.some(w => w.startLine <= i + 1 && i + 1 <= w.endLine)
          ? [[i + 1, line]]
          : []
      );
      run.check(
        'grouped ranges cover the requested nonblank source rows once, without widening gaps',
        expected.length > 0 && text(selected) === text(expected),
        { selected, expected }
      );
      const mixed = await run.call('ghGetFileContent', {
        queries: [
          repo({
            path: 'Cargo.toml',
            ref: TAG,
            ranges: [{ startLine: 12, endLine: 1 }],
          }),
          repo({
            path: 'Cargo.toml',
            ref: TAG,
            ranges: [{ startLine: 1, endLine: 12 }],
          }),
        ],
      });
      const [invalid, valid] = rows(mixed);
      run.check(
        'a reversed range fails independently and its neighbor stays exact',
        invalid?.errorCode === 'invalidInput' &&
          /endLine/.test(invalid.error) &&
          !invalid.content &&
          valid?.content === data(range).content,
        mixed
      );
      const wanted = toml.flatMap((line, i) =>
        /^version/.test(line) ? [i + 1] : []
      );
      const got = (data(match).content ?? '')
        .split('\n')
        .filter(Boolean)
        .map(rowLine)
        .filter(Number.isFinite);
      run.check(
        "matchString lines equal the file's",
        isDeepStrictEqual(got, wanted),
        { got, wanted }
      );
      // A literal and a regex spelling the same pattern have different results.
      const ambiguous = await run.call('ghGetFileContent', {
        ...repo({ ref: TAG }),
        queries: [
          {
            path: 'Cargo.toml',
            matchString: ['^version'],
            regexEngine: 'literal',
          },
          {
            path: 'Cargo.toml',
            matchString: ['^version'],
            regexEngine: 'rust',
          },
          {
            path: 'Cargo.toml',
            matchString: ['VERSION', 'version'],
            caseMode: 'insensitive',
            regexEngine: 'literal',
          },
        ],
      });
      const [literal, regex, overlap] = rows(ambiguous);
      const lineHits = readContent(overlap?.content ?? '')
        .body.map(sourceRow)
        .filter(row => row?.mark === ':')
        .map(row => row.line);
      const expectedHits = toml.flatMap((line, index) =>
        line.toLowerCase().includes('version') ? [index + 1] : []
      );
      run.check(
        'the same pinned file can miss a literal, match a regex and coalesce overlapping terms independently',
        ambiguous.results?.[0]?.status === 'empty' &&
          !literal.content &&
          !literal.errorCode &&
          regex?.content === data(match).content &&
          isDeepStrictEqual(lineHits, expectedHits),
        ambiguous
      );
      const keys = data(match).matchKeys ?? {};
      run.check(
        'each version hit names its owning manifest section',
        text(Object.keys(keys).map(Number)) === text(wanted) &&
          keys[wanted[0]] === 'package.version' &&
          keys[wanted[1]]?.endsWith('.dependencies.jemallocator.version'),
        { keys, wanted }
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
      const adaptive = await run.call('ghGetFileContent', {
        queries: [
          repo({
            path: 'crates/core/main.rs',
            ref: TAG,
            ranges: [{ startLine: 43, endLine: 110 }],
            view: 'auto',
          }),
        ],
      });
      const omitted = await run.call('ghGetFileContent', {
        queries: [
          repo({
            path: 'crates/core/main.rs',
            ref: TAG,
            ranges: [{ startLine: 43, endLine: 110 }],
          }),
        ],
      });
      run.check(
        'auto drops the layout of a larger code selection and is the default for ranges',
        data(adaptive).minified === true &&
          !/^\d+:[ \t]/m.test(data(adaptive).content) &&
          data(omitted).content === data(adaptive).content,
        data(adaptive)
      );
      const symbols = await run.call('ghGetFileContent', {
        queries: [
          repo({ path: 'crates/core/main.rs', ref: TAG, view: 'symbols' }),
        ],
      });
      run.check(
        'view symbols lists main',
        /\bfn main\(/.test(data(symbols).content),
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
          warningsOf(span).some(
            w => w.includes('startLine') && w.includes('ranges')
          ),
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
        queries: [repo({ path: file, ref: TAG, view: 'content' })],
        responseChars: 3000,
      };
      const pages = await run.pages('ghGetFileContent', input);
      run.check(
        'pages rebuild the file exactly once',
        unnumbered(contentOf(pages)) === truth,
        { pages: pages.length, got: contentOf(pages).length }
      );
      // A failed query precedes a large pinned read. It must not strand the
      // remainder of its sibling, even when one page contains only the error.
      const batch = {
        ...repo({ ref: TAG }),
        queries: [
          { path: file, ranges: [{ startLine: 12, endLine: 1 }] },
          { path: file, view: 'content' },
        ],
        responseChars: input.responseChars,
      };
      const mixed = await run.pages('ghGetFileContent', batch, {
        label: 'pinned mixed batch',
      });
      const joined = run.cli('ghGetFileContent', batch, { allPages: true });
      const exact = results => {
        const errors = results.filter(row => row.index === 0);
        const content = results
          .filter(row => row.index === 1)
          .map(row => row.data.content)
          .join('');
        return (
          errors.length === 1 &&
          errors[0].data.errorCode === 'invalidInput' &&
          unnumbered(content) === truth
        );
      };
      run.check(
        'a reversed range cannot suppress another query on the same pinned file',
        mixed.length > 1 &&
          exact(mixed.flatMap(p => p.results)) &&
          joined.status === 2 &&
          !joined.reply.next &&
          exact(joined.reply.results ?? []),
        {
          pages: mixed.length,
          joined: joined.reply.pages,
          status: joined.status,
        }
      );
      const ranges = [
        { startLine: 43, endLine: 66 },
        { startLine: 107, endLine: 151 },
        { startLine: 160, endLine: 229 },
      ];
      const selection = repo({ path: file, ref: TAG, ranges, view: 'compact' });
      const read = async responseChars =>
        run.pages(
          'ghGetFileContent',
          { queries: [selection], responseChars },
          { label: `compact ranges at ${responseChars}` }
        );
      const broad = await read(24000);
      const narrow = await read(1200);
      const kept = pages =>
        pages.flatMap(page =>
          readContent(data(page).content ?? '').body.filter(
            line => line !== '--'
          )
        );
      const expected = kept(broad);
      const actual = kept(narrow);
      run.check(
        'small pages preserve all rows of disjoint compact GitHub ranges',
        broad.length === 1 &&
          data(broad[0]).minified &&
          narrow.length > 1 &&
          expected.length > 0 &&
          isDeepStrictEqual(actual, expected),
        {
          pages: narrow.length,
          expected: expected.length,
          got: actual.length,
          compact: data(broad[0]).minified,
        }
      );
      await checkMatchPages(
        run,
        'ghGetFileContent',
        repo({ path: file, ref: TAG, matchString: ['(', ')', '//', '::'] }),
        truth
      );
    },
  ],
  [
    'ghSearchCode',
    'path projection to a single pinned source citation',
    async run => {
      const phrase = 'fn main';
      const pages = await run.pages('ghSearchCode', {
        queries: [repo({ keywords: [phrase], fields: ['path'] })],
      });
      const ref = data(pages[0]).commitSha;
      const path = pages
        .flatMap(page =>
          (data(page).files ?? []).flatMap(file => [
            file.path,
            ...(file.alsoAt ?? []),
          ])
        )
        .find(name => name === 'crates/core/main.rs');
      const pinned =
        /^[a-f0-9]{40}$/.test(ref) &&
        pages.every(page => data(page).commitSha === ref);
      run.check(
        'the searched entry has one immutable revision',
        pinned && path !== undefined,
        { ref, path }
      );
      if (!pinned || !path) return;
      const read = await run.pages('ghGetFileContent', {
        queries: [
          repo({
            path,
            ref,
            matchString: [phrase],
            regexEngine: 'literal',
            caseMode: 'insensitive',
            view: 'auto',
          }),
        ],
      });
      const body = data(read[0]);
      const matches = (body.content ?? '')
        .split('\n')
        .map(sourceRow)
        .filter(row => row?.mark === ':');
      const expected = fileAt(path, ref)
        .split('\n')
        .flatMap((text, i) =>
          text.toLowerCase().includes(phrase) ? [{ line: i + 1, text }] : []
        );
      run.check(
        'one precise read returns every citation at the search SHA',
        read.length === 1 &&
          !errorOf(read[0]) &&
          (body.commitSha ?? ref) === ref &&
          (body.path ?? path) === path &&
          expected.length > 0 &&
          isDeepStrictEqual(
            matches.map(({ line, text }) => ({ line, text })),
            expected
          ),
        { matches, expected }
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
          matches.every(
            value => typeof value === 'string' && value.includes('fn main')
          ),
        matches.slice(0, 3)
      );
      const scoped = await run.pages('ghSearchCode', {
        queries: [{ ...input.queries[0], pathRegex: '^crates/' }],
      });
      const kept = scoped.flatMap(page =>
        (data(page).files ?? []).flatMap(file => [
          file.path,
          ...(file.alsoAt ?? []),
        ])
      );
      run.check(
        'pathRegex selects indexed candidates including grouped paths',
        kept.length > 0 &&
          isDeepStrictEqual(
            kept.toSorted(),
            paths.filter(path => path.startsWith('crates/')).toSorted()
          ),
        { kept, paths }
      );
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
      // A filtered miss and the unfiltered search share a provider
      // response, but never each other's display page or status.
      const mixed = await run.pages(
        'ghSearchCode',
        {
          queries: [{ ...input.queries[0], exclude: ['**'] }, input.queries[0]],
        },
        { label: 'mixed code search' }
      );
      const results = mixed.flatMap(page => page.results ?? []);
      const misses = results.filter(row => row.index === 0);
      const observed = results
        .filter(row => row.index === 1)
        .flatMap(row => row.data?.files ?? [])
        .flatMap(file => [file.path, ...(file.alsoAt ?? [])]);
      run.check(
        'an empty filtered row cannot suppress or repeat the other search hits',
        misses.length === 1 &&
          misses[0].status === 'empty' &&
          !misses[0].data.files?.length &&
          isDeepStrictEqual(observed.toSorted(), paths.toSorted()),
        { misses: misses.length, observed, paths }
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
      const since = '2025-01-01';
      const date = await run.call('ghSearchHistory', {
        queries: [repo({ operation: 'commit', since })],
      });
      run.check(
        'a date correction keeps the commit lower bound in every example',
        errorOf(date)?.includes('committedAt') &&
          text(date).includes(since) &&
          suggestedQueries(date).every(
            row =>
              row.operation === 'commit' &&
              row.filters?.committedAt?.from === since &&
              !row.filters.author
          ),
        date
      );
      const mixed = await run.call('ghSearchHistory', {
        ...repo(),
        queries: [
          {
            operation: 'commit',
            filters: { committedAt: { from: '2026-05-02', to: '2026-05-01' } },
          },
          { operation: 'commit', path: file, limit: 5 },
        ],
      });
      const [invalid, valid] = rows(mixed);
      run.check(
        'a reversed time window fails independently from the path history',
        invalid?.errorCode === 'invalidInput' &&
          !invalid.commits &&
          isDeepStrictEqual(
            valid?.commits?.map(row => row.split(' ')[0]),
            truth
          ),
        mixed
      );
      const commits = await run.call('ghSearchHistory', {
        queries: [repo({ operation: 'commit', path: file, limit: 5 })],
      });
      run.check(
        "the newest commits of a path equal GitHub's",
        isDeepStrictEqual(
          data(commits).commits?.map(row => row.split(' ')[0]),
          truth
        ),
        { want: truth, got: data(commits).commits }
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
    'inline path selects a whole discussion across reply pages',
    async run => {
      const pr = { owner: 'vuejs', repo: 'core', number: 15035 };
      const comments = ghApi(
        `repos/${pr.owner}/${pr.repo}/pulls/${pr.number}/comments?per_page=100`,
        { paginate: true }
      );
      const reviewPath = 'packages/runtime-core/src/hydration.ts';
      const roots = comments.filter(
        c => !c.in_reply_to_id && c.path === reviewPath
      );
      const selected = comments.filter(c =>
        roots.some(root => root.id === (c.in_reply_to_id ?? c.id))
      );
      const input = {
        queries: [{ ...pr, operation: 'pullRequest', reviewPath, bots: false }],
        responseChars: 1500,
      };
      const pages = await run.pages('ghGetHistoryItem', input);
      const fragments = pages.flatMap(page =>
        (data(page).pullRequests ?? []).flatMap(pr => pr.reviewComments ?? [])
      );
      // A long comment continues with its id and the next piece of its body.
      const actual = [];
      for (const part of fragments) {
        const previous = actual.at(-1);
        if (previous && previous.id === part.id) previous.body += part.body;
        else actual.push({ ...part });
      }
      const whole = await run.pages('ghGetHistoryItem', {
        queries: input.queries,
        responseChars: 24000,
      });
      const reference = whole.flatMap(page =>
        (data(page).pullRequests ?? []).flatMap(pr => pr.reviewComments ?? [])
      );
      run.check(
        'small pages reconstruct the same comment bodies and metadata once',
        text(actual) === text(reference),
        { fragments: fragments.length, comments: actual.length }
      );
      const identities = actual.map(c => [
        Number(c.id),
        Number(c.inReplyToId ?? c.id),
      ]);
      const expected = selected.map(c => [c.id, c.in_reply_to_id ?? c.id]);
      run.check(
        'the path retains bot roots and the human replies without unrelated threads',
        roots.some(c => c.user.type === 'Bot') &&
          selected.some(c => c.in_reply_to_id && c.user.type === 'User') &&
          selected.length < comments.length &&
          pages.length > 1 &&
          text(identities) === text(expected),
        { identities, expected, pages: pages.length }
      );
      const axios = {
        operation: 'pullRequest',
        owner: 'axios',
        repo: 'axios',
        number: 10644,
        bots: false,
      };
      const filtered = await run.pages('ghGetHistoryItem', {
        queries: [{ ...axios, reviewPath: 'README.md' }],
      });
      const unscoped = await run.pages('ghGetHistoryItem', {
        queries: [{ ...axios, sections: ['reviewComments'] }],
      });
      const inline = replies =>
        replies.flatMap(page =>
          (data(page).pullRequests ?? []).flatMap(pr => pr.reviewComments ?? [])
        );
      const readme = inline(unscoped).filter(c => c.path === 'README.md');
      run.check(
        'implicit inline selection still removes bot-only discussions',
        readme.length > 0 && text(inline(filtered)) === text(readme),
        {
          expected: readme.map(c => c.id),
          got: inline(filtered).map(c => c.id),
        }
      );
    },
  ],
  [
    'ghGetHistoryItem',
    'pull request files, commit, compare, issue',
    async run => {
      const wrongView = await run.call('ghGetHistoryItem', {
        queries: [{ operation: 'pullRequest', ...PR, view: 'auto' }],
      });
      run.check(
        'a PR view rejection names sections and routes source reads to the file reader',
        errorOf(wrongView)?.includes('sections') &&
          errorOf(wrongView).includes('ghGetFileContent') &&
          !text(wrongView).includes('clasify'),
        wrongView
      );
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
        isDeepStrictEqual(seen.toSorted(), truthFiles),
        {
          want: truthFiles.length,
          missing: truthFiles.filter(file => !seen.includes(file)).slice(0, 5),
        }
      );
      const [target] = truthFiles;
      const selected = await run.pages('ghGetHistoryItem', {
        ...input,
        queries: [{ ...input.queries[0], pathRegex: '[.]rs$' }],
      });
      const rustFiles = changedPaths(selected);
      run.check(
        'PR path regex filters the changed files before paging',
        rustFiles.length > 0 &&
          isDeepStrictEqual(
            rustFiles.toSorted(),
            truthFiles.filter(path => path.endsWith('.rs'))
          ),
        { rustFiles, truthFiles }
      );
      const filtered = await run.pages('ghGetHistoryItem', {
        queries: [{ operation: 'pullRequest', ...PR, include: [target] }],
      });
      const matches = changedPaths(filtered);
      run.check(
        'a path filter alone returns just the selected PR file',
        isDeepStrictEqual(matches, [target]),
        { target, matches: [...matches] }
      );
      const sha = ghApi(`repos/${OWNER}/${REPO}/commits/${TAG}`).sha;
      const commit = await run.call('ghGetHistoryItem', {
        queries: [repo({ operation: 'commit', ref: sha })],
      });
      const revision = ghApi(`repos/${OWNER}/${REPO}/commits/${sha}`);
      const headline = revision.commit.message.split('\n')[0];
      run.check(
        'a commit states its message',
        data(commit).commitSha === sha &&
          data(commit).message?.split('\n')[0] === headline,
        { headline }
      );
      const comparison = ghApi(
        `repos/${OWNER}/${REPO}/compare/${BASE_TAG}...${TAG}`
      ).files;
      const compared = comparison.map(file => file.filename);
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
        isDeepStrictEqual(compareSeen.toSorted(), compared.toSorted()),
        {
          want: compared.length,
          missing: compared
            .filter(file => !compareSeen.includes(file))
            .slice(0, 5),
        }
      );
      // The public schema must admit the same combinations as the native reader.
      for (const [query, expected, source, field] of [
        [
          { operation: 'commit', ref: sha },
          revision.files.map(file => file.filename),
          commit,
          'message',
        ],
        [
          { operation: 'compare', baseRef: BASE_TAG, headRef: TAG },
          compared,
          summary,
          'changedFileCount',
        ],
      ]) {
        for (const section of ['files', 'patches']) {
          const combined = {
            queries: [repo({ ...query, sections: ['stats', section] })],
          };
          const label = `${query.operation} metadata with ${section}`;
          const listed = await run.pages('ghGetHistoryItem', combined, {
            label,
          });
          if (section === 'patches') {
            // A patch may cross several display pages. Reconstruct before
            // stripping source line gutters so split lines stay intact.
            const patches = new Map();
            for (const page of listed)
              for (const file of data(page).files ?? []) {
                if (typeof file.patch === 'string')
                  patches.set(
                    file.path,
                    (patches.get(file.path) ?? '') + file.patch
                  );
              }
            const oracle =
              query.operation === 'commit' ? revision.files : comparison;
            const withPatch = oracle.filter(
              file => typeof file.patch === 'string'
            );
            const changed = withPatch.filter(
              file =>
                patches.get(file.filename)?.replace(/^\d+ (?=[+ -])/gm, '') !==
                file.patch
            );
            run.check(
              `${query.operation} reconstructs every GitHub patch without dropped or repeated lines`,
              withPatch.length > 0 && !changed.length,
              {
                expected: withPatch.length,
                changed: changed.map(file => file.filename),
              }
            );
          }
          const paths = changedPaths(listed);
          const metadataMatches =
            data(source)[field] !== undefined &&
            data(listed[0])[field] === data(source)[field];
          const missing = expected.filter(path => !paths.includes(path));
          run.check(
            label,
            metadataMatches &&
              paths.length === expected.length &&
              !missing.length,
            {
              field,
              metadataMatches,
              got: paths.length,
              want: expected.length,
              missing,
            }
          );
        }
      }
      const issue = ghApi(`repos/${OWNER}/${REPO}/issues/1`);
      const item = await run.call('ghGetHistoryItem', {
        queries: [repo({ operation: 'issue', number: 1 })],
      });
      run.check(
        'an issue states its title',
        data(item).issues?.some(
          row => row.number === issue.number && row.title === issue.title
        ),
        { title: issue.title }
      );
    },
  ],
  [
    'artifactSearch',
    'discover an npm CLI without a repository directory at its release commit',
    async run => {
      const release = await (
        await tapedFetch('https://registry.npmjs.org/@changesets%2fcli/2.29.7')
      ).json();
      const resolved = await run.call('artifactSearch', {
        queries: [
          {
            operation: 'resolve',
            ecosystem: 'npm',
            packageName: release.name,
            version: release.version,
          },
        ],
      });
      const row = data(resolved).artifacts?.[0];
      const lead = data(resolved).related?.find(
        call => call.tool === 'ghStructure'
      );
      const query = lead?.input.queries?.[0];
      run.check(
        'the registry commit anchors the candidate listing without inventing a directory',
        !release.repository.directory &&
          Boolean(release.gitHead) &&
          row?.commitSha === release.gitHead &&
          !row.repositoryDirectory &&
          query?.ref === release.gitHead &&
          row.owner === query.owner &&
          row.repo === query.repo &&
          new URL(release.repository.url).pathname ===
            `/${query.owner}/${query.repo}.git`,
        data(resolved)
      );
      if (!query) return;
      const pages = await run.pages(lead.tool, lead.input);
      const path = 'packages/cli/package.json';
      const found = pages
        .flatMap(page => listingEntries(data(page)))
        .some(file => file.path === path);
      run.check('the listing reaches the nested CLI manifest', found, { path });
      if (!found) return;
      const reads = await run.pages('ghGetFileContent', {
        queries: [
          {
            owner: query.owner,
            repo: query.repo,
            ref: query.ref,
            path,
            view: 'content',
          },
        ],
      });
      // A pinned read can omit the identical input SHA.
      run.check(
        'no page changes the release revision',
        [...pages, ...reads].every(
          page => (data(page).commitSha ?? query.ref) === release.gitHead
        ),
        { expected: release.gitHead }
      );
      const manifest = JSON.parse(unnumbered(contentOf(reads)));
      run.check(
        'the source manifest identifies the published package, version and installed command',
        manifest.name === release.name &&
          manifest.version === release.version &&
          manifest.bin.changeset === release.bin.changeset,
        { name: manifest.name, version: manifest.version, bin: manifest.bin }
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
      const release = data(resolve).artifacts?.[0];
      run.check(
        'resolve summary identifies source and leaves out search downloads',
        Boolean(release?.commitSha ?? release?.ref) &&
          release.downloadsMonthly === undefined,
        release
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
        'view details identifies the resolved release and adds registry metadata',
        data(details).artifacts?.some(
          row =>
            row.packageName === registry.name &&
            row.version === registry.version &&
            row.description === registry.description
        ),
        Object.keys(data(details))
      );
      const cli = await (
        await tapedFetch('https://registry.npmjs.org/@changesets%2fcli/2.29.7')
      ).json();
      const pair = await run.call('artifactSearch', {
        queries: [
          {
            operation: 'resolve',
            ecosystem: 'npm',
            packageName: registry.name,
            version: registry.version,
          },
          {
            operation: 'resolve',
            ecosystem: 'npm',
            packageName: cli.name,
            version: cli.version,
          },
        ],
      });
      const rowsOfPair = rows(pair).map(row => row.artifacts?.[0]);
      run.check(
        'two releases in a batch keep their independent repositories and source revisions',
        Boolean(rowsOfPair[0]?.commitSha) &&
          rowsOfPair[0].commitSha === data(details).artifacts?.[0]?.commitSha &&
          rowsOfPair[0].owner === data(details).artifacts[0].owner &&
          rowsOfPair[1]?.commitSha === cli.gitHead &&
          new URL(cli.repository.url).pathname ===
            `/${rowsOfPair[1].owner}/${rowsOfPair[1].repo}.git`,
        pair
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
      const split = [];
      const resume = continuation('artifactSearch');
      let next = { ...searchInput, responseChars: 420 };
      let pages = 0;
      while (next && split.length < hits.length) {
        const reply = await run.call('artifactSearch', next, {
          label: `registry display page ${++pages}`,
        });
        const chunk = data(reply)?.artifacts ?? [];
        if (errorOf(reply) || !chunk.length) break;
        split.push(...chunk);
        next = resume(reply, next);
      }
      run.check(
        'smaller artifact pages preserve the ordered first result set and its remaining scope',
        pages > 1 &&
          text(split) === text(hits) &&
          Boolean(next) === Boolean(search.next),
        { split, hits, hasMore: Boolean(next) }
      );
    },
  ],
  [
    'securityCheck',
    'release admission agrees with core for every ecosystem',
    async run => {
      const listed = run.tools.find(tool => tool.name === 'securityCheck');
      const row = listed.inputSchema.properties.queries.items;
      for (const ecosystem of row.properties.ecosystem.enum) {
        const query = {
          operation: 'package',
          ecosystem,
          packageName: 'openssl',
          release: '12',
          preview: true,
        };
        const accepted = securityCheck.schema.safeParse(query).success;
        const result = data(
          await run.call('securityCheck', { queries: [query] })
        );
        run.check(
          `${ecosystem}: release admission matches Zod`,
          accepted
            ? result.preview?.destinations?.some(destination =>
                destination.sends.includes(
                  `ecosystem=${ecosystem}:${query.release}`
                )
              )
            : result.errorCode === 'invalidInput' &&
                /release/i.test(result.error) &&
                !result.preview,
          result
        );
      }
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
      const summaryIds = row =>
        row.advisories?.map(item => item.split(' ')[0]) ?? [];
      const covers = identifiers =>
        ids.every(names => names.some(name => identifiers.includes(name)));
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
          covers(summaryIds(data(pkg))) &&
          data(pkg).advisoryCount === summaryIds(data(pkg)).length,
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
      });
      // A record can be split across replies. An ID appearing only in a
      // warning, a reference or another advisory's body is not a result.
      const records = detailPages.map(page => data(page));
      const reported = records
        .flatMap(row => row.advisories ?? [])
        .filter(item => item.database === 'OSV' && item.source)
        .map(item => item.id);
      run.check(
        'the security details walk reaches the scorecard and retains every OSV advisory',
        detailPages.length > 1 &&
          detailPages.every(page => !errorOf(page)) &&
          !detailPages.at(-1).next &&
          covers(reported) &&
          Boolean(records.at(-1)?.scorecard),
        { pages: detailPages.length, tail: Object.keys(records.at(-1) ?? {}) }
      );
      const url = await run.call('securityCheck', {
        queries: [{ operation: 'url', url: 'pkg:npm/lodash@4.17.20' }],
      });
      run.check(
        'a purl gives the same advisories',
        isDeepStrictEqual(
          summaryIds(data(url)).sort(),
          summaryIds(data(pkg)).sort()
        ),
        data(url)
      );
      const advisory = await run.call('securityCheck', {
        queries: [
          { operation: 'advisory', id: ids[0]?.[0] ?? 'GHSA-35jh-r3h4-6jhm' },
        ],
      });
      run.check(
        'the advisory lookup returns the requested identity',
        ids[0]?.some(id => summaryIds(data(advisory)).includes(id)),
        advisory
      );
      const sha = ghApi(`repos/${OWNER}/${REPO}/commits/${TAG}`).sha;
      const commit = await run.call('securityCheck', {
        queries: [repo({ operation: 'commit', ref: sha })],
      });
      run.check(
        'the verdict identifies the checked revision and states a nonnegative advisory count',
        !errorOf(commit) &&
          data(commit).answer?.includes(sha) &&
          Number.isInteger(data(commit).advisoryCount) &&
          data(commit).advisoryCount >= 0,
        commit
      );
      const repository = await run.call('securityCheck', {
        queries: [repo({ operation: 'repository' })],
      });
      run.check(
        'a repository verdict identifies the scope and states an advisory count',
        !errorOf(repository) &&
          data(repository).answer?.includes(`${OWNER}/${REPO}`) &&
          Number.isInteger(data(repository).advisoryCount) &&
          data(repository).advisoryCount >= 0,
        repository
      );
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
        isDeepStrictEqual(names.toSorted(), tree.toSorted()),
        { got: names, want: tree }
      );
      // Treat the listing's root and path as the handoff the researcher sees.
      const root = data(listed[0]).root;
      const manifest = names.find(name => name === prefix + 'Cargo.toml');
      if (
        !run.check(
          'the listing preserves the sparse checkout identity',
          root === local &&
            manifest &&
            listed.every(page => data(page).commitSha === tag),
          { root, manifest }
        )
      )
        return;
      const needle = 'name = "globset"';
      const search = await run.pages(
        'localSearch',
        {
          queries: [
            {
              rgCommand: `rg -F '${needle}' '${path.join(root, manifest)}'`,
              minify: true,
            },
          ],
        },
        { label: 'search the sparse checkout' }
      );
      const hit = data(search[0]).files?.[0];
      const matches = search.flatMap(page =>
        (data(page).files ?? []).flatMap(file =>
          (file.matches ?? []).flatMap(matchRows)
        )
      );
      const source = fs
        .readFileSync(path.join(root, manifest), 'utf8')
        .split('\n');
      const expected = source.flatMap((text, i) =>
        text.includes(needle) ? [i + 1] : []
      );
      if (
        !run.check(
          'the local hit belongs to the requested commit and names the original source line',
          expected.length > 1 &&
            isDeepStrictEqual(
              matches.map(row => row.line),
              expected
            ) &&
            data(search[0]).commitSha === tag &&
            path.resolve(data(search[0]).root ?? run.cwd, hit.path) ===
              path.join(root, manifest),
          search
        )
      )
        return;
      const read = await run.pages(
        'localFetch',
        {
          queries: [
            {
              path: path.resolve(data(search[0]).root ?? run.cwd, hit.path),
              matchString: [needle],
              regexEngine: 'literal',
              view: 'auto',
            },
          ],
        },
        { label: 'verify a sparse checkout hit' }
      );
      run.check(
        'the scoped reader confirms every matching line at that same commit',
        read.length === 1 &&
          data(read[0]).commitSha === tag &&
          !data(read[0]).minified &&
          isDeepStrictEqual(
            readContent(data(read[0]).content ?? '').body.filter(
              line => line !== '--'
            ),
            expected.map(line => `${line}:${source[line - 1]}`)
          ),
        read
      );
      // The reply no longer says `reused`: the checkout on disk says it. The same folder, never made again.
      const born = fs.statSync(local).birthtimeMs;
      const again = await run.pages('ghCloneRepo', {
        queries: [
          { owner: OWNER, paths: ['crates/globset'] },
          repo({ ref: TAG, paths: ['crates/globset'] }),
        ],
      });
      const results = again.flatMap(page => page.results ?? []);
      const invalid = results.find(row => row.index === 0)?.data;
      const reused = results.find(row => row.index === 1)?.data;
      run.check(
        'a missing repository leaves the valid checkout and its original index intact',
        results.length === 2 &&
          invalid?.errorCode === 'invalidInput' &&
          reused?.path === local &&
          reused.commitSha === tag &&
          fs.statSync(local).birthtimeMs === born,
        again
      );
    },
  ],
];

/** Every row the GitHub cases saw, for coverage. */
export const githubRows = cases =>
  cases.flatMap(entry => entry.calls.flatMap(call => rows(call.reply)));
