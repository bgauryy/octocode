// Graph edge provenance and the repository map, on the graph package's CLI: every name-bound edge states how it
// was bound, a query at the high floor drops only the guesses, and `map` ranks the most depended-on file of sem/
// first, fits a page to its responseChars budget and pages the rest. Oracles come from the fixture text
// (./fixtures.mjs), never from a tool.
import { spawnSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import { continuation, errorOf, exitMatches } from './harness.mjs';
import { EXPECT, FILES, filesUnder, linesOf } from './fixtures.mjs';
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
export const SEM_SOURCES = filesUnder('sem').filter(file =>
  /\.(js|ts)$/.test(file)
);

/** The graph CLI on the run's binary: the parsed reply, or the raw text when it is not JSON. */
export function graphCli(run) {
  return (tool, input, { allowRowErrors = false } = {}) => {
    const ran = spawnSync(
      process.execPath,
      [CLI, tool, JSON.stringify(input), '--json'],
      {
        cwd: run.cwd,
        // The launcher only honors a pinned native binary in development.
        env: {
          ...run.env,
          NODE_ENV: 'development',
          OCTOCODE_NATIVE_BIN: run.bin,
        },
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
    if (
      !exitMatches({ status: ran.status, reply }) ||
      (!allowRowErrors && errorOf(reply))
    )
      throw new Error(
        `${tool} exited ${ran.status}: ${ran.stdout || ran.stderr}`
      );
    run.current.calls.push({
      tool,
      input,
      channel: 'cli',
      chars: ran.stdout.trimEnd().length,
      reply,
      status: ran.status,
    });
    run.checkOutput(tool, reply);
    run.record(tool, input, reply);
    return reply;
  };
}

/** The first row's data, the shape graphQuery answers in. */
const first = reply => reply?.results?.[0]?.data ?? reply;
const rowsOf = reply => first(reply)?.rows ?? [];

/** The package is built, else the case cannot run here. */
export function ready(run) {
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
function walkPages(graph, tool, input) {
  const resume = continuation(tool);
  const pages = [];
  let next = input;
  while (next) {
    const reply = graph(tool, next);
    pages.push(reply);
    next = resume(reply, next);
  }
  return pages;
}

export const graphMapCases = [
  [
    'graph',
    'discover a symbol, verify the re-export chain and cite the exact call',
    async run => {
      if (!ready(run)) return;
      const graph = graphCli(run);
      const scope = 'sem';
      const snapshot = first(
        graph('graphBuild', { queries: [{ path: scope }] })
      ).graph;
      const query = (operation, fields = {}) =>
        first(
          graph('graphQuery', {
            queries: [{ path: scope, graph: snapshot, operation, ...fields }],
          })
        );
      const file = 'sem/service.js';
      const target = query('find', { target: file, kind: 'file' }).rows?.find(
        row => row.id === file
      )?.id;
      if (!run.check('find gives an exact file id', !!target, target)) return;
      const node = query('node', { target });
      const symbols = query('symbols', { target }).rows;
      const service = query('candidates', { target: 'service' }).rows?.find(r =>
        symbols?.some(symbol => symbol.id === r.id)
      );
      if (
        !run.check(
          'symbol discovery agrees with the file node and declarations',
          node.node?.id === target &&
            service?.line &&
            linesOf(file)[service.line - 1]?.includes('function service('),
          { node, symbols, service }
        )
      )
        return;
      const deps = query('deps', { target }).rows;
      const chain = query('path', { target, to: 'sem/core.js' });
      run.check(
        'the import path goes through the re-export',
        deps?.length === 1 &&
          deps[0].id === 'sem/barrel.js' &&
          chain.found &&
          text(chain.hops.map(r => r.id)) ===
            text([target, deps[0].id, 'sem/core.js']) &&
          chain.hops.slice(1).every((hop, index) => {
            const from = chain.hops[index].id;
            const line = linesOf(from)[hop.edgeLine - 1];
            return (
              hop.edge === 'imports' &&
              line?.includes(path.basename(hop.id)) &&
              hop.via ===
                (line.startsWith('export') ? 'named-reexport' : 'static-import')
            );
          }),
        { deps, chain }
      );
      const files = query('deps', { target, view: 'files' }).rows;
      const modules = query('deps', { target, view: 'modules' });
      run.check(
        'the file and module projections count the same direct edge',
        files.length === 1 &&
          files[0].path === deps[0]?.id &&
          files[0].edges === 1 &&
          modules.from === scope &&
          modules.rows?.length === 1 &&
          modules.rows[0].to === scope &&
          modules.rows[0].edges === files[0].edges,
        { files, modules }
      );
      const callees = query('callees', { target: service.id }).rows;
      const callee = callees?.find(r => r.id === 'sem/core.js#core');
      if (
        !run.check(
          'the aliased call resolves to the original export',
          !!callee,
          callees
        )
      )
        return;
      const witnesses = query('witnesses', {
        target: service.id,
        to: callee.id,
        includeProvenance: true,
      });
      const site = witnesses.rows?.find(r => r.edge === 'calls');
      const range = site?.sourceRange;
      run.check(
        'the witness byte range recovers the invoked alias from source',
        range &&
          site.path === file &&
          site.line === callee.edgeLine &&
          Buffer.from(FILES[file])
            .subarray(range.startByte, range.endByte)
            .toString() === 'compute(value)',
        site
      );
      const unresolved = query('unresolved').rows;
      run.check(
        'a parameter shadowing the export stays unresolved',
        unresolved.some(
          row =>
            row.path === 'sem/shadow.js' &&
            row.targetName === 'core' &&
            row.reason === 'local-binding'
        ),
        unresolved
      );
      const hubs = query('hubs', { direction: 'in', kind: 'file' }).rows;
      const direct = EXPECT.semImports.filter(([, to]) => to === 'core.js');
      run.check(
        'fan-in counts direct importers only',
        hubs.some(r => r.id === 'sem/core.js' && r.fanIn === direct.length),
        hubs
      );
      const issues = query('issues', { detectors: ['cycle'] }).rows;
      run.check(
        'the cycle detector exposes exactly the known members',
        issues.length === 1 &&
          text(issues[0].evidence?.members?.toSorted()) ===
            text(EXPECT.semCycle.map(f => 'sem/' + f).sort()),
        issues
      );
      const diagnostics = query('diagnostics');
      run.check(
        'the clean fixture has no graph diagnostics',
        diagnostics.rows?.length === 0,
        diagnostics
      );
      const summary = query('stats', { view: 'summary' });
      run.check(
        'the snapshot accounts for every local import in the fixture',
        summary.imports?.resolved === EXPECT.semImports.length &&
          summary.scan?.filesScanned === SEM_SOURCES.length,
        summary
      );
      const history = query('cochange', { target });
      run.check(
        'no history is disclosed for untracked fixture files',
        history.summary?.targetCommits === 0 &&
          !!history.summary.reason &&
          history.rows?.length === 0,
        history
      );
    },
  ],
  [
    'graph',
    'recover from a missing path, stale snapshot and mixed lookup',
    async run => {
      if (!ready(run)) return;
      const graph = graphCli(run);
      const scope = 'evolving';
      const build = { queries: [{ path: scope }] };
      const missing = first(
        graph('graphBuild', build, { allowRowErrors: true })
      );
      run.check(
        'a nonexistent scope cannot create a snapshot',
        missing.errorCode === 'notFound' && !missing.graph,
        missing
      );
      const dir = path.join(run.cwd, scope);
      fs.mkdirSync(dir);
      fs.writeFileSync(path.join(dir, 'core.js'), FILES['sem/core.js']);
      const baseline = first(graph('graphBuild', build)).graph;
      const file = scope + '/new.js';
      const query = (operation, extra = {}) => ({
        operation,
        path: scope,
        graph: baseline,
        ...extra,
      });
      fs.writeFileSync(
        path.join(run.cwd, file),
        'import { core } from "./core.js";\nexport const result = core(1);\n'
      );
      const stale = first(graph('graphQuery', { queries: [query('stale')] }));
      const refresh = stale.reingest;
      if (
        !run.check(
          'staleness identifies the added file and supplies a rebuild',
          stale.fresh === false &&
            stale.rows?.some(r => r.path === file && r.status === 'added') &&
            refresh?.tool === 'graphBuild' &&
            refresh.input.queries[0].path === scope,
          stale
        )
      )
        return;
      const current = first(graph(refresh.tool, refresh.input)).graph;
      const mixed = graph(
        'graphQuery',
        {
          queries: [
            query('node', { target: file }),
            query('node', { target: file, graph: current }),
          ],
        },
        { allowRowErrors: true }
      );
      const error = mixed.results.find(r => r.index === 0)?.data;
      const found = mixed.results.find(r => r.index === 1)?.data;
      const lead = error?.related?.find(call => call.tool === 'graphQuery');
      if (
        !run.check(
          'a missing old node cannot mask the new node or move recovery to another snapshot',
          error?.errorCode === 'notFound' &&
            lead?.input.queries[0].graph === baseline &&
            found?.graph?.id === current &&
            found.node?.id === file,
          mixed
        )
      )
        return;
      const empty = first(graph(lead.tool, lead.input));
      run.check(
        'replaying the recovery search makes the stale empty answer explicit',
        empty.rows?.length === 0 &&
          empty.freshness?.fresh === false &&
          empty.related?.some(c => c.tool === 'graphBuild'),
        empty
      );
      const drift = first(
        graph('graphQuery', {
          queries: [query('drift', { graph: current, baseline })],
        })
      );
      run.check(
        'drift includes the added file and its new import',
        drift.rows?.some(r => r.change === 'added' && r.path === file) &&
          drift.rows?.some(
            r =>
              r.change === 'added' &&
              r.from === file &&
              r.edge === 'imports' &&
              r.to === scope + '/core.js'
          ),
        drift
      );
    },
  ],
  [
    'graph',
    'default map pagination on a large graph',
    async run => {
      if (!ready(run)) return;
      const graph = graphCli(run);
      const dir = 'wide-map';
      fs.mkdirSync(path.join(run.cwd, dir));
      const files = Array.from({ length: 96 }, (_, i) => {
        const name = `${dir}/module${i}.ts`;
        fs.writeFileSync(
          path.join(run.cwd, name),
          `export function fn${i}(x: number){ return x + ${i}; }\n`
        );
        return name;
      });
      graph('graphBuild', { queries: [{ path: dir }] });
      const pages = walkPages(graph, 'graphQuery', {
        queries: [{ operation: 'map', path: dir }],
      });
      const actual = pages.flatMap(page => rowsOf(page).map(row => row.path));
      run.check(
        'default map pages return every generated file once',
        pages.length > 1 && text(actual.sort()) === text(files.sort()),
        { pages: pages.length, paths: actual.length }
      );
    },
  ],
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
      const provenOnly = callersOf('isolated.js#disconnected');
      run.check(
        'the default floor drops exactly the guesses',
        provenOnly.length === 0,
        provenOnly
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
      const pages = walkPages(graph, 'graphQuery', {
        queries: [{ operation: 'map', path: 'sem' }],
        responseChars: budget,
      });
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
      const focus = `sem/${EXPECT.semCycle[0]}`;
      const ranked = graph('graphQuery', {
        queries: [{ operation: 'map', path: 'sem', target: focus, limit: 100 }],
      });
      const around = rowsOf(ranked);
      run.check(
        'target ranks around its files',
        text(first(ranked).around) === text([focus]) &&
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
