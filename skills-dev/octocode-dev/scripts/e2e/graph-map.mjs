// Graph edge provenance and the repository map, on the graph package's CLI: every name-bound edge states how it
// was bound, a query at the high floor drops only the guesses, and `map` ranks the most depended-on file of sem/
// first, fits a page to its responseChars budget and pages the rest. Oracles come from the fixture text
// (./fixtures.mjs), never from a tool.
import { spawnSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import { errorOf } from './harness.mjs';
import { EXPECT, FILES, filesUnder } from './fixtures.mjs';
import { ROOT } from '../lib/workspaces.mjs';

const text = value => JSON.stringify(value);
const CLI = path.join(
  ROOT,
  'packages',
  'octocode-graph',
  'bin',
  'octocode-graph.mjs'
);
/** Edge kinds a name binding resolves: each of their rows states a confidence. */
const BOUND = new Set(['calls', 'uses', 'inherits', 'passes']);
/** A sem/ copy beside two guesses: a same-directory name and a name declared once anywhere, neither imported. */
const GUESSES = {
  'guess.js': 'export function guess(value) { return disconnected(value); }\n',
  'far/far.js': 'export function far() { return disconnected(1); }\n',
};
/** The graph-grammar files of sem/ (JavaScript and TypeScript), scope-relative. */
const SEM_SOURCES = filesUnder('sem').filter(file => /\.(js|ts)$/.test(file));

/** The graph CLI on the run's binary: the parsed reply, or the raw text when it is not JSON. */
function graphCli(run) {
  return (tool, input) => {
    const ran = spawnSync(
      process.execPath,
      [CLI, tool, JSON.stringify(input), '--json'],
      {
        cwd: run.cwd,
        env: { ...run.env, OCTOCODE_NATIVE_BIN: run.bin },
        encoding: 'utf8',
        maxBuffer: 2 ** 28,
      }
    );
    let reply;
    try {
      reply = JSON.parse(ran.stdout);
    } catch {
      reply = { unparsed: (ran.stdout + ran.stderr).slice(0, 1500) };
    }
    run.checkOutput(tool, reply);
    return reply;
  };
}

/** The first row's data, the shape graphQuery answers in. */
const first = reply => reply?.results?.[0]?.data ?? reply;
const rowsOf = reply => first(reply)?.rows ?? [];

/** The package is built, else the case cannot run here. */
function ready(run) {
  if (
    fs.existsSync(
      path.join(ROOT, 'packages', 'octocode-graph', 'dist', 'cli.js')
    )
  )
    return true;
  run.unverified('graph tools', 'octocode-graph is not built');
  return false;
}

/** Writes sem/ again under `dir` with the guesses beside it; returns `dir`. */
function semWithGuesses(run, dir) {
  for (const file of filesUnder('sem')) {
    const target = path.join(run.cwd, dir, file.slice('sem/'.length));
    fs.mkdirSync(path.dirname(target), { recursive: true });
    fs.writeFileSync(target, FILES[file]);
  }
  for (const [file, body] of Object.entries(GUESSES)) {
    const target = path.join(run.cwd, dir, file);
    fs.mkdirSync(path.dirname(target), { recursive: true });
    fs.writeFileSync(target, body);
  }
  return dir;
}

/** Follows a reply's top-level next on the graph CLI; every page, in order. */
function walkPages(graph, tool, input, max = 50) {
  const pages = [];
  let next = input;
  for (let page = 0; page < max && next; page += 1) {
    const reply = graph(tool, next);
    pages.push(reply);
    next = reply.next?.tool === tool ? reply.next.input : undefined;
  }
  return { pages, ended: !pages.at(-1)?.next };
}

export const graphMapCases = [
  [
    'graph',
    'edges state how they were bound; the high floor drops only guesses',
    async run => {
      if (!ready(run)) return;
      const graph = graphCli(run);
      const scope = semWithGuesses(run, 'sem-guess');
      const built = graph('graphBuild', { queries: [{ path: scope }] });
      if (!run.check('graphBuild builds the folder', !errorOf(built), built))
        return;
      const stats = graph('graphQuery', {
        queries: [{ operation: 'stats', path: scope, view: 'details' }],
      });
      const languages = first(stats)?.languages;
      run.check(
        'stats returns language counts from the built graph',
        Array.isArray(languages) &&
          languages.some(row => row.files > 0 && row.linking),
        stats
      );
      const at = (target, extra = {}) => ({
        path: scope,
        target: `${scope}/${target}`,
        ...extra,
      });
      // Every name-bound row a loose walk lists says how it was bound.
      const walked = rowsOf(
        graph('graphQuery', {
          queries: [
            {
              operation: 'walk',
              ...at('entry.js'),
              confidence: 'low',
              depth: 3,
            },
          ],
        })
      );
      const bound = walked.filter(row => BOUND.has(row.edge));
      run.check(
        'every calls/uses/inherits/passes row states confidence and via',
        bound.length > 0 &&
          bound.every(
            row =>
              ['high', 'medium', 'low'].includes(row.confidence) &&
              typeof row.via === 'string' &&
              row.via.length > 0
          ),
        bound
      );
      // The proven callers of core: the same at every floor, since none is a guess.
      const callersOf = (target, confidence) =>
        rowsOf(
          graph('graphQuery', {
            queries: [
              {
                operation: 'callers',
                ...at(target),
                ...(confidence ? { confidence } : {}),
              },
            ],
          })
        );
      const coreName = (id = '') => id.split('#').at(-1);
      const proven = callersOf('core.js#core').map(row => coreName(row.id));
      const loose = callersOf('core.js#core', 'low').map(row =>
        coreName(row.id)
      );
      run.check(
        'callers of core at high are the fixture callers',
        text([...proven].sort()) === text([...EXPECT.coreCallers].sort()),
        { want: EXPECT.coreCallers, got: proven }
      );
      run.check(
        'lowering the floor adds nothing to callers no guess reaches',
        text([...loose].sort()) === text([...proven].sort()),
        { proven, loose }
      );
      // disconnected is reached only by the two guesses.
      const guessed = callersOf('isolated.js#disconnected', 'low');
      const guessers = guessed.map(row => row.id).sort();
      run.check(
        'a loose floor lists both guesses, each below high, with its strategy',
        text(guessers) ===
          text([`${scope}/far/far.js#far`, `${scope}/guess.js#guess`]) &&
          guessed.every(row => row.confidence !== 'high' && row.via),
        guessed
      );
      run.check(
        'the default floor drops exactly the guesses',
        callersOf('isolated.js#disconnected').length === 0,
        callersOf('isolated.js#disconnected')
      );
      // impact follows every binding unless asked for the proven ones.
      const impacted = confidence =>
        rowsOf(
          graph('graphQuery', {
            queries: [
              {
                operation: 'impact',
                ...at('isolated.js#disconnected'),
                ...(confidence ? { confidence } : {}),
              },
            ],
          })
        ).map(row => row.id);
      const every = impacted();
      const sure = impacted('high');
      const guessFiles = [`${scope}/guess.js`, `${scope}/far/far.js`];
      run.check(
        'impact reaches the guessing files by default',
        guessFiles.every(file => every.includes(file)),
        every
      );
      run.check(
        'impact at confidence high leaves only the guessed reach out',
        guessFiles.every(file => !sure.includes(file)) &&
          sure.every(id => every.includes(id)),
        { every, sure }
      );
    },
  ],
  [
    'graph',
    'map ranks core.js first, fits its budget and pages the rest',
    async run => {
      if (!ready(run)) return;
      const graph = graphCli(run);
      const built = graph('graphBuild', { queries: [{ path: 'sem' }] });
      if (!run.check('graphBuild builds sem', !errorOf(built), built)) return;
      // core.js: the file sem/ imports most (fixture import pairs).
      const imported = {};
      for (const [, to] of EXPECT.semImports)
        imported[to] = (imported[to] ?? 0) + 1;
      const most = Object.entries(imported).sort((a, b) => b[1] - a[1])[0][0];
      const whole = graph('graphQuery', {
        queries: [{ operation: 'map', path: 'sem' }],
      });
      const wholeRows = rowsOf(whole);
      run.check(
        'the map ranks the most imported file first',
        wholeRows[0]?.path === `sem/${most}`,
        wholeRows.slice(0, 3)
      );
      const top = wholeRows[0] ?? {};
      run.check(
        'its row says why: rank, fanIn, fanOut, and signatures without bodies',
        typeof top.rank === 'number' &&
          top.fanIn >= imported[most] &&
          top.fanOut === 0 &&
          (top.declarations ?? []).some(
            d =>
              d.symbolName === 'core' && d.params === '(value)' && d.refs >= 2
          ) &&
          !text(top).includes('return value + 1'),
        top
      );
      // A small budget: one page holds what fits, next reaches every other file once.
      const budget = 900;
      const { pages, ended } = walkPages(graph, 'graphQuery', {
        queries: [{ operation: 'map', path: 'sem' }],
        responseChars: budget,
      });
      run.check('the paged walk ends', ended, pages.at(-1)?.next);
      run.check(
        'a small budget pages the map',
        pages.length > 1,
        pages.map(page => rowsOf(page).length)
      );
      run.check(
        'every page fits its budget',
        pages.every(
          page =>
            text(page).length <= budget ||
            first(page)?.oversized === true ||
            page.oversized === true
        ),
        pages.map(page => text(page).length)
      );
      const listed = pages.flatMap(page => rowsOf(page).map(row => row.path));
      const expected = SEM_SOURCES.map(file => file).sort();
      run.check(
        'the pages list every sem/ source file exactly once',
        text([...listed].sort()) === text(expected),
        { listed, expected }
      );
      run.check(
        'the pages keep the whole map order',
        text(listed) === text(wholeRows.map(row => row.path)),
        { listed, whole: wholeRows.map(row => row.path) }
      );
      const ranks = pages.flatMap(page => rowsOf(page).map(row => row.rank));
      run.check(
        'ranks never rise across pages',
        ranks.every((rank, i) => i === 0 || rank <= ranks[i - 1]),
        ranks
      );
      // Ranking around a cycle file: the cycle comes first, a file it never reaches ranks 0.
      const around = rowsOf(
        graph('graphQuery', {
          queries: [
            {
              operation: 'map',
              path: 'sem',
              target: `sem/${EXPECT.semCycle[0]}`,
              limit: 100,
            },
          ],
        })
      );
      run.check(
        'target ranks around its files',
        text(
          around
            .slice(0, 2)
            .map(row => row.path)
            .sort()
        ) === text(EXPECT.semCycle.map(file => `sem/${file}`).sort()) &&
          around.find(row => row.path === `sem/${most}`)?.rank === 0,
        around.slice(0, 4)
      );
    },
  ],
];
