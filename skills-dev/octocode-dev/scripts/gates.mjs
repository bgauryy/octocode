#!/usr/bin/env node
// The release gate set as one command: `node skills-dev/octocode-dev/scripts/dev.mjs gates`.
//
// A small dependency graph instead of a hand-written chain of commands:
//   1. build        the host binary every later gate reads; beside it the sibling core's
//                   tests and typecheck, which touch nothing the build does and time out when
//                   they share the machine with the Rust suite
//   2. side by side deny, shear, native script tests, dev script tests, docs:rust,
//                   check:cross, contract check, config tests, mcp tests, docs, skills
//                   (at most one target/-locking Cargo writer per stage so slots never idle on .cargo-lock;
//                   check:cross type-checks a Windows and a Linux target through their cross tools in
//                   target/platforms/<platform>/, dirs no other gate writes, so it takes the slot docs:rust leaves)
//   3. check        lint/typecheck + the clippy ratchet & release-feature cargo check, alone on target/;
//                   beside it e2e local, every local tool's end-to-end cases on the host binary of
//                   stage 1, through the CLI and one MCP session (dev e2e --tier local)
//   4. test:rust    the Rust unit + nextest suite, alone on target/ and CPU
// Every gate runs to its end whatever the others do, except that a failed build
// skips the rest (they would only repeat its failure). Output goes to one log per
// gate in the run's folder under <repo>/.octocode/tmp/gates/; the summary table
// states each gate's exit, time and the line that counts. Exit 0 only when every
// gate passed.
import { spawn } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { ROOT } from './lib/workspaces.mjs';

const DEV = path.join(path.dirname(fileURLToPath(import.meta.url)), 'dev.mjs');
const CORE = path.resolve(
  ROOT,
  '..',
  'octocode-mcp-host',
  'packages',
  'octocode-core'
);

const BUILD_NATIVE = path.join(
  ROOT,
  'packages',
  'octocode-native',
  'scripts',
  'build-native.cjs'
);
/**
 * The cross targets every gate run type-checks: Windows covers non-unix `cfg`,
 * Linux glibc covers unix outside macOS. Keys of `PLATFORMS` (bin/platform.cjs).
 */
export const CROSS_TARGETS = ['win32-x64-msvc', 'linux-x64-gnu'];

const dev = (...args) => ['node', [DEV, ...args]];
const yarn = (...args) => ['yarn', args];
const last = pattern => log => log.match(pattern)?.at(-1)?.trim();
/** build-native's failed platform rows (platform, result, seconds, first error), else its summary line. */
const platformFailures = log => {
  const failed = log.match(/^\S+ +failed +\d+\.\d +.*$/gm);
  return failed
    ? failed.map(row => row.replace(/ {2,}/g, ' · ')).join(' | ')
    : last(/^build-native: .*$/gm)(log);
};

/**
 * The gates by stage. A stage starts when the one before it has ended; the gates
 * of a stage run side by side. `fact` picks the line of a gate's log worth
 * reading in the summary; `cwd` defaults to the repository root.
 */
export const STAGES = [
  [
    {
      name: 'build:dev',
      run: dev('build:dev'),
      fact: last(/^build: .*$/gm),
      stops: true,
    },
    {
      name: 'core tests',
      run: yarn('vitest', 'run'),
      cwd: CORE,
      fact: last(/Tests\s+.*$/gm),
      needs: CORE,
    },
    { name: 'core typecheck', run: yarn('typecheck'), cwd: CORE, needs: CORE },
  ],
  [
    {
      name: 'deny',
      run: yarn('workspace', '@octocodeai/octocode-native', 'deny'),
      fact: last(/^advisories .*$/gm),
    },
    {
      name: 'shear',
      run: yarn('workspace', '@octocodeai/octocode-native', 'shear'),
    },
    {
      name: 'native scripts',
      run: yarn('workspace', '@octocodeai/octocode-native', 'test:scripts'),
      fact: last(/ℹ pass \d+/gm),
    },
    {
      name: 'dev scripts',
      run: dev('test:scripts'),
      fact: last(/ℹ pass \d+/gm),
    },
    { name: 'docs:rust', run: dev('docs:rust') },
    {
      name: 'check:cross',
      run: [
        'node',
        [
          BUILD_NATIVE,
          '--check',
          ...CROSS_TARGETS.flatMap(target => ['--target', target]),
        ],
      ],
      fact: platformFailures,
    },
    {
      name: 'check:tool-contract',
      run: yarn('workspace', '@octocodeai/config', 'check:tool-contract'),
    },
    {
      name: 'config tests',
      run: yarn('workspace', '@octocodeai/config', 'test'),
      fact: last(/Tests\s+.*$/gm),
    },
    {
      name: 'mcp tests',
      run: yarn('workspace', '@octocodeai/octocode-mcp', 'test'),
      fact: last(/Tests\s+.*$/gm),
    },
    {
      name: 'graph tests',
      run: yarn('workspace', '@octocodeai/octocode-graph', 'test:run'),
      fact: last(/ℹ pass \d+/gm),
    },
    { name: 'docs:verify', run: dev('docs:verify') },
    { name: 'skills:check', run: dev('skills:check') },
  ],
  [
    { name: 'check', run: dev('check'), fact: last(/^rust-lint: .*$/gm) },
    {
      name: 'e2e local',
      run: dev('e2e', '--tier', 'local'),
      fact: log => {
        const count = pattern => (log.match(pattern) ?? []).length;
        return log.includes('\nledger: ')
          ? `${count(/^FAIL /gm)} failed, ${count(/^UNVERIFIED /gm)} unverified checks`
          : undefined;
      },
    },
  ],
  [
    {
      name: 'test:rust',
      run: yarn('test:rust'),
      fact: log =>
        [last(/^=== binaries: .*$/gm)(log), last(/Summary \[.*$/gm)(log)]
          .filter(Boolean)
          .join(' | ') || undefined,
    },
  ],
];

/** Every gate run's log folder sits here, one folder per run. */
export const RUNS = path.join(ROOT, '.octocode', 'tmp', 'gates');
// A run folder holds this file, naming its process, until the run ends.
const OWNER = 'owner.pid';

/** A new run folder under `runs`, named by its start time and marked as written by `pid`. */
export function startRun(
  runs = RUNS,
  { now = new Date(), pid = process.pid } = {}
) {
  fs.mkdirSync(runs, { recursive: true });
  try {
    fs.closeSync(
      fs.openSync(path.join(path.dirname(runs), '.metadata_never_index'), 'a')
    );
  } catch {
    // best-effort Spotlight exclusion
  }
  const dir = fs.mkdtempSync(
    path.join(runs, `${now.toISOString().replace(/[:.]/g, '-')}-`)
  );
  fs.writeFileSync(path.join(dir, OWNER), String(pid));
  return dir;
}

/** Mark a run folder finished: nothing writes to it any more. */
export const finishRun = dir =>
  fs.rmSync(path.join(dir, OWNER), { force: true });

const processAlive = pid => {
  try {
    process.kill(pid, 0);
    return true;
  } catch (error) {
    return error.code === 'EPERM';
  }
};

/**
 * Remove every run folder under `runs` except `keep` and those a live process still writes. A gate run is the
 * owner's, so the newest run is the only one worth reading; an interrupted run's folder names a dead process.
 */
export function pruneRuns(runs, keep, alive = processAlive) {
  for (const entry of fs.readdirSync(runs, { withFileTypes: true })) {
    const dir = path.join(runs, entry.name);
    if (!entry.isDirectory() || dir === keep) continue;
    let owner = 0;
    try {
      owner = Number(fs.readFileSync(path.join(dir, OWNER), 'utf8'));
    } catch {
      // finished: no owner file
    }
    if (Number.isInteger(owner) && owner > 0 && alive(owner)) continue;
    fs.rmSync(dir, { recursive: true, force: true });
  }
}

/** Run one gate into its log; resolves with its row for the summary. */
function runGate(gate, logDir) {
  const log = path.join(
    logDir,
    `${gate.name.replace(/[^a-z0-9]+/gi, '-')}.log`
  );
  if (gate.needs && !fs.existsSync(gate.needs)) {
    return Promise.resolve({
      gate,
      state: 'skipped',
      note: `${path.relative(ROOT, gate.needs)} is not checked out`,
      log,
    });
  }
  const started = Date.now();
  const out = fs.openSync(log, 'w');
  const [command, args] = gate.run;
  return new Promise(resolve => {
    const child = spawn(command, args, {
      cwd: gate.cwd ?? ROOT,
      stdio: ['ignore', out, out],
    });
    const done = (code, note) => {
      fs.closeSync(out);
      const seconds = Math.round((Date.now() - started) / 1000);
      const text = fs.readFileSync(log, 'utf8');
      resolve({
        gate,
        state: code === 0 ? 'pass' : 'FAIL',
        seconds,
        note: note ?? gate.fact?.(text),
        log,
      });
    };
    child.on('error', error => done(1, `did not start: ${error.message}`));
    child.on('close', code => done(code ?? 1));
  });
}

function summary(rows) {
  const width = Math.max(...rows.map(({ gate }) => gate.name.length));
  return rows
    .map(({ gate, state, seconds, note }) => {
      const time = seconds === undefined ? '' : `${seconds}s`;
      return `${state.padEnd(7)} ${gate.name.padEnd(width)}  ${time.padStart(5)}  ${note ?? ''}`.trimEnd();
    })
    .join('\n');
}

async function main() {
  const logDir = startRun();
  pruneRuns(RUNS, logDir);
  console.log(`gates: logs in ${logDir}`);
  const rows = [];
  let stopped;
  for (const stage of STAGES) {
    if (stopped) {
      rows.push(
        ...stage.map(gate => ({
          gate,
          state: 'skipped',
          note: `${stopped} failed`,
        }))
      );
      continue;
    }
    console.log(`gates: ${stage.map(gate => gate.name).join(', ')}`);
    const ended = await Promise.all(stage.map(gate => runGate(gate, logDir)));
    rows.push(...ended);
    stopped = ended.find(({ gate, state }) => gate.stops && state === 'FAIL')
      ?.gate.name;
  }
  console.log(`\n${summary(rows)}`);
  const failed = rows.filter(({ state }) => state === 'FAIL');
  for (const { gate, log } of failed) console.log(`\n${gate.name}: ${log}`);
  finishRun(logDir);
  process.exit(failed.length === 0 ? 0 : 1);
}

if (
  process.argv[1] &&
  path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)
)
  await main();
