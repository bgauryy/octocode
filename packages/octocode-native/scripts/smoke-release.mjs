#!/usr/bin/env node
// Smoke-tests the packed release tarballs (`pack-release.cjs --out <dir>`) on this machine:
//
//   node packages/octocode-native/scripts/smoke-release.mjs --packages <dir>
//
// 1. SHA256SUMS: every file it lists has that hash, and every tarball in <dir> is listed;
//    otherwise exit 1 before anything runs.
// 2. Each PLATFORMS package tarball is unpacked into a scratch dir under
//    <repo>/.octocode/tmp/smoke-release/, removed at the end.
// 3. A binary this machine runs gets smoke checks, each with a private HOME and TMPDIR:
//    `--version` (reports the tarball's version), `schema` (lists localSearch),
//    `config --json` (its home is the private one) and one `localSearch` call that finds a
//    fixture line. Compact reads exercise both stylesheet grammars. A warm server a step starts is stopped by its PID.
// 4. A binary for another OS is not started: `not runnable here: <reason>`. One for this OS
//    and another CPU or libc is started; the OS's refusal to load it (ENOEXEC, EBADARCH) is
//    the reason, so Rosetta or a static musl binary is detected, never assumed.
//
// One table; exit 1 when a platform failed (no tarball, or a failed step), never for a
// platform that is not runnable here.
import { spawnSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import fs from 'node:fs';
import { createRequire } from 'node:module';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { isolatedEnv, reportsVersion } from './upgrade-path-lib.mjs';

const require = createRequire(import.meta.url);
const {
  PLATFORMS,
  executableName,
  getPlatformSuffix,
  platformPackageName,
} = require('../bin/platform.cjs');

const REPO = path.resolve(
  fileURLToPath(import.meta.url),
  '..',
  '..',
  '..',
  '..'
);
/** Where each run's scratch dir goes. */
export const SCRATCH_ROOT = path.join(
  REPO,
  '.octocode',
  'tmp',
  'smoke-release'
);
const USAGE =
  'Usage: node packages/octocode-native/scripts/smoke-release.mjs --packages <dir>';
/** A hang detector, not a work limit: each step reads one fixture file. */
const STEP_TIMEOUT_MS = 120_000;
const STOP_GRACE_MS = 5_000;
const MARKER = 'octocode-release-smoke-marker';
const FIXTURE = 'smoke.txt';
const STYLESHEETS = ['smoke.css', 'smoke.scss'];
const STYLE_RULE = 'padding: 5px';
const STYLE_SOURCE = `.some-class {
  /* this ordinary comment should disappear from a compact view */
  ${STYLE_RULE};
  margin: 12px;
  border: 1px solid red;
}
`;
const VERSION = String.raw`(\d+\.\d+\.\d+(?:-[0-9A-Za-z.-]+)?)`;

/** `<hash>  <file>` lines of a SHA256SUMS file, as a Map from file to hash. */
export function parseSums(text) {
  const sums = new Map();
  for (const line of text.split('\n')) {
    const match = /^([0-9a-f]{64}) [ *](.+)$/.exec(line.trim());
    if (match) sums.set(match[2], match[1]);
  }
  return sums;
}

const sha256 = file =>
  createHash('sha256').update(fs.readFileSync(file)).digest('hex');

/** Every way `dir`'s tarballs differ from its SHA256SUMS, one sentence each; empty when they match. */
export function sumProblems(dir) {
  const sumsFile = path.join(dir, 'SHA256SUMS');
  if (!fs.existsSync(sumsFile)) return [`${sumsFile} does not exist`];
  const sums = parseSums(fs.readFileSync(sumsFile, 'utf8'));
  const problems = [];
  for (const [file, hash] of sums) {
    const full = path.join(dir, file);
    if (!fs.existsSync(full)) problems.push(`${file} is listed but missing`);
    else if (sha256(full) !== hash)
      problems.push(`${file} does not match its SHA256SUMS hash`);
  }
  for (const name of fs.readdirSync(dir)) {
    if (name.endsWith('.tgz') && !sums.has(name))
      problems.push(`${name} is not in SHA256SUMS`);
  }
  return problems;
}

/** The tarball `npm pack` names for `platform`'s package among `names`, with its version, or null. */
export function platformTarball(names, platform) {
  const stem = platformPackageName(platform)
    .replace(/^@/, '')
    .replace('/', '-');
  const pattern = new RegExp(`^${stem}-${VERSION}\\.tgz$`);
  for (const name of names) {
    const match = pattern.exec(name);
    if (match) return { file: name, version: match[1] };
  }
  return null;
}

/** The machine this runs on: its PLATFORMS suffix (null: none), OS and CPU. */
export function currentHost() {
  return {
    suffix: getPlatformSuffix(),
    os: process.platform,
    arch: process.arch,
  };
}

const hostLabel = host =>
  PLATFORMS[host.suffix]?.label ?? `${host.os}-${host.arch}`;

/** Why `platform`'s binary is not started on `host` at all: it is built for another OS. Null: try it. */
export function otherOs(platform, host) {
  const target = PLATFORMS[platform];
  return target.os === host.os
    ? null
    : `${target.label} binary; this host is ${hostLabel(host)}`;
}

/**
 * Why the OS refused to load `platform`'s binary on `host`, from the spawn error of its
 * first run, or null when the error is not such a refusal (then the run failed).
 */
export function loadRefusal(error, platform, host) {
  if (!error) return null;
  const target = PLATFORMS[platform];
  if (error.code === 'ENOEXEC')
    return `ENOEXEC: this host cannot load a ${target.label} binary`;
  // macOS EBADARCH (86), which Node does not name.
  if (host.os === 'darwin' && error.errno === -86) {
    const rosetta =
      target.arch === 'x64' && host.arch === 'arm64'
        ? '; Rosetta 2 is not installed (softwareupdate --install-rosetta)'
        : '';
    return `EBADARCH: Bad CPU type in executable${rosetta}`;
  }
  // The file exists, so ENOENT names its missing program loader (a glibc binary on musl).
  if (error.code === 'ENOENT' && target.libc && target.libc !== host.libc)
    return `ENOENT: this host has no ${target.libc} program loader`;
  return null;
}

/** One run of `binary args`, never throwing. */
function runStep(binary, args, { cwd, env }) {
  const started = Date.now();
  const result = spawnSync(binary, args, {
    cwd,
    env,
    encoding: 'utf8',
    timeout: STEP_TIMEOUT_MS,
    windowsHide: true,
    maxBuffer: 64 * 1024 * 1024,
  });
  return {
    status: result.status,
    signal: result.signal,
    error: result.error,
    ms: Date.now() - started,
    stdout: result.stdout ?? '',
    stderr: result.stderr ?? '',
  };
}

const firstLine = text =>
  String(text).trim().split('\n')[0]?.slice(0, 200) ?? '';

/** Release steps: name, arguments, and the check of a run that exited 0 (null: passed, else why not). */
export const STEPS = [
  {
    name: '--version',
    args: () => ['--version'],
    check: (run, ctx) =>
      reportsVersion(run.stdout, ctx.version)
        ? null
        : `reports "${firstLine(run.stdout)}", not ${ctx.version}`,
  },
  {
    name: 'schema',
    args: () => ['schema', '--view', 'full', '--json'],
    check: run => {
      let schema;
      try {
        schema = JSON.parse(run.stdout);
      } catch {
        return 'invalid schema JSON';
      }
      if (!Array.isArray(schema?.tools) || !schema.tools.some(t => t?.name === 'localSearch'))
        return 'lists no localSearch';
      if (!Array.isArray(schema.grammarCapabilities)) return 'missing grammar inventory';
      // Graph-only providers have no structural language ID. Verify their
      // exact release coverage separately so an optional provider cannot slip in.
      const graph = schema.grammarCapabilities.filter(g => g?.languageId === null);
      const [components] = graph;
      if (graph.length !== 1 ||
          components.graphFacts !== true ||
          components.structuralSearch !== false ||
          components.syntaxTree !== false ||
          !Array.isArray(components.extensions) ||
          components.extensions.length !== 2 ||
          !components.extensions.includes('vue') ||
          !components.extensions.includes('svelte'))
        return 'expected only the Vue/Svelte graph provider';
      const parsers = schema.grammarCapabilities.filter(g => g?.languageId !== null);
      if (parsers.some(g => typeof g?.languageId !== 'string' ||
          g.structuralSearch !== true || g.syntaxTree !== true))
        return 'invalid structural grammar';
      const languages = new Set(parsers.map(g => g.languageId));
      // Independent release contract. CSS and SCSS only provide compact views.
      const standard = ['typescript', 'typescriptreact', 'javascript', 'python', 'go', 'rust', 'java', 'c', 'asm'];
      if (languages.size !== parsers.length) return 'duplicate grammar';
      for (const id of standard) {
        if (!languages.has(id)) return `missing standard grammar ${id}`;
      }
      for (const id of languages) {
        if (!standard.includes(id)) return `includes optional or unknown grammar ${id}`;
      }
      return null;
    },
  },
  {
    name: 'config --json',
    args: () => ['config', '--json'],
    check: (run, ctx) => {
      let home;
      try {
        ({ home } = JSON.parse(run.stdout));
      } catch {
        return `prints no JSON: "${firstLine(run.stdout)}"`;
      }
      return typeof home === 'string' && home.startsWith(ctx.home + path.sep)
        ? null
        : `home ${home} is not under the private HOME ${ctx.home}`;
    },
  },
  {
    name: 'localSearch',
    args: () => [
      'localSearch',
      JSON.stringify({ queries: [{ rgCommand: `rg -F ${MARKER} .` }] }),
    ],
    check: run =>
      run.stdout.includes(`${FIXTURE}:1:`) && run.stdout.includes(MARKER)
        ? null
        : `no hit on ${FIXTURE}:1: "${firstLine(run.stdout)}"`,
  },
  {
    name: 'compact',
    args: () => [
      'localFetch',
      JSON.stringify({ queries: STYLESHEETS.map(file => ({ path: file, view: 'compact' })) }),
      '--json',
    ],
    check: run => {
      let response;
      try {
        response = JSON.parse(run.stdout);
      } catch {
        return 'invalid localFetch JSON';
      }
      for (const [index, file] of STYLESHEETS.entries()) {
        const data = response?.results?.[index]?.data;
        // A whitespace-only fallback can also say minified. Only a parser
        // can remove a comment while keeping the declaration.
        if (!data?.minified || typeof data.content !== 'string'
          || data.content.includes('/*') || !data.content.includes(STYLE_RULE))
          return `missing compact grammar for ${file}`;
      }
      return null;
    },
  },
];

/** Why one step's run did not pass, or null. */
function stepProblem(step, run, ctx) {
  if (run.error?.code === 'ETIMEDOUT')
    return `no answer within ${STEP_TIMEOUT_MS / 1000} s`;
  if (run.error) return `did not start: ${run.error.message}`;
  if (run.status !== 0)
    return `exit ${run.status ?? run.signal}: ${firstLine(run.stderr || run.stdout)}`;
  return step.check(run, ctx);
}

/**
 * `pid` and command of every live warm server (`<binary> serve …`) whose binary sits under
 * `root`, from a `ps -axo pid=,command=` listing.
 */
export function warmServers(root, listing = processListing()) {
  let real = root;
  try {
    real = fs.realpathSync(root);
  } catch {
    // root may already be removed when checking post-cleanup state
  }
  const roots = [...new Set([root, real])];
  const servers = [];
  for (const line of listing.split('\n')) {
    const match = /^\s*(\d+)\s+(.*)$/.exec(line);
    if (!match) continue;
    for (const prefix of roots) {
      const at = match[2].indexOf(prefix + path.sep);
      // The binary's path under root holds no space; its first argument follows it.
      if (
        at >= 0 &&
        /^\S+ serve(\s|$)/.test(match[2].slice(at + prefix.length + 1))
      ) {
        servers.push({ pid: Number(match[1]), command: match[2] });
        break;
      }
    }
  }
  return servers;
}

function processListing() {
  if (process.platform === 'win32') return '';
  return (
    spawnSync('ps', ['-axo', 'pid=,command='], {
      encoding: 'utf8',
      maxBuffer: 2 ** 28,
    }).stdout ?? ''
  );
}

const alive = pid => {
  try {
    process.kill(pid, 0);
    return true;
  } catch (error) {
    return error.code === 'EPERM';
  }
};

const pause = ms => new Promise(resolve => setTimeout(resolve, ms));

/** Stops each warm server of a binary under `root` by PID (SIGTERM, then SIGKILL); returns how many. */
export async function stopWarmServers(root) {
  const servers = warmServers(root);
  for (const { pid } of servers) {
    try {
      process.kill(pid, 'SIGTERM');
    } catch {
      // already gone
    }
  }
  const deadline = Date.now() + STOP_GRACE_MS;
  while (servers.some(({ pid }) => alive(pid)) && Date.now() < deadline)
    await pause(100);
  for (const server of servers.filter(({ pid }) => alive(pid))) {
    try {
      process.kill(server.pid, 'SIGKILL');
    } catch {
      // already gone
    }
  }
  return servers.length;
}

/** Smoke-tests one platform's tarball; resolves with its table row. */
async function smokePlatform(platform, tarball, { packages, scratch, host }) {
  const row = { platform, steps: {}, notes: [] };
  if (!tarball) {
    row.result = 'FAIL';
    row.notes.push(
      `no ${platformPackageName(platform)} tarball in ${packages}`
    );
    return row;
  }
  const otherSystem = otherOs(platform, host);
  if (otherSystem) {
    row.result = 'not runnable';
    row.notes.push(`not runnable here: ${otherSystem}`);
    return row;
  }
  const dir = path.join(scratch, platform);
  const dirs = {
    home: path.join(dir, 'home'),
    tmp: path.join(dir, 'tmp'),
    work: path.join(dir, 'work'),
  };
  for (const made of Object.values(dirs))
    fs.mkdirSync(made, { recursive: true });
  fs.writeFileSync(path.join(dirs.work, FIXTURE), `${MARKER}\n`);
  for (const file of STYLESHEETS)
    fs.writeFileSync(path.join(dirs.work, file), STYLE_SOURCE);
  const unpacked = spawnSync(
    'tar',
    ['-xzf', path.join(packages, tarball.file), '-C', dir],
    {
      encoding: 'utf8',
    }
  );
  const manifestFile = path.join(dir, 'package', 'package.json');
  if (unpacked.status !== 0 || !fs.existsSync(manifestFile)) {
    row.result = 'FAIL';
    row.notes.push(
      `tar could not unpack ${tarball.file}: ${firstLine(unpacked.stderr || unpacked.error?.message)}`
    );
    return row;
  }
  const manifest = JSON.parse(fs.readFileSync(manifestFile, 'utf8'));
  if (
    manifest.name !== platformPackageName(platform) ||
    manifest.version !== tarball.version
  ) {
    row.result = 'FAIL';
    row.notes.push(
      `${tarball.file} holds ${manifest.name}@${manifest.version}`
    );
    return row;
  }
  const binary = path.join(
    dir,
    'package',
    executableName(PLATFORMS[platform].os)
  );
  const env = isolatedEnv(process.env, {
    home: dirs.home,
    tmp: dirs.tmp,
    npmCache: path.join(dirs.home, '.npm'),
    globalPrefix: path.join(dirs.home, '.npm-global'),
  });
  const ctx = { version: tarball.version, home: dirs.home };
  try {
    for (const step of STEPS) {
      const run = runStep(binary, step.args(), { cwd: dirs.work, env });
      if (step === STEPS[0] && platform !== host.suffix) {
        const refusal = loadRefusal(run.error, platform, {
          ...host,
          libc: PLATFORMS[host.suffix]?.libc ?? null,
        });
        if (refusal) {
          row.result = 'not runnable';
          row.notes.push(`not runnable here: ${refusal}`);
          return row;
        }
      }
      const problem = stepProblem(step, run, ctx);
      row.steps[step.name] = problem ? 'FAIL' : 'pass';
      if (problem) row.notes.push(`${step.name}: ${problem}`);
      else if (step === STEPS[0]) row.notes.push(firstLine(run.stdout));
    }
  } finally {
    const stopped = await stopWarmServers(dir);
    if (stopped) row.notes.push(`stopped ${stopped} warm server(s) by PID`);
  }
  row.result = Object.values(row.steps).every(state => state === 'pass')
    ? 'pass'
    : 'FAIL';
  return row;
}

/** The result table: one row per platform, a column per step. */
export function table(rows) {
  const header = [
    'platform',
    'result',
    ...STEPS.map(step => step.name),
    'note',
  ];
  const cells = [
    header,
    ...rows.map(row => [
      row.platform,
      row.result,
      ...STEPS.map(step => row.steps[step.name] ?? '-'),
      row.notes.join('; '),
    ]),
  ];
  const widths = header.map((_, column) =>
    Math.max(...cells.map(cell => cell[column].length))
  );
  return cells
    .map(cell =>
      cell
        .map((text, column) =>
          column < header.length - 1 ? text.padEnd(widths[column]) : text
        )
        .join('  ')
        .trimEnd()
    )
    .join('\n');
}

/**
 * Smoke-tests every platform tarball in `packages`; resolves with `{ code, rows, problems }`
 * (code 1: a checksum problem or a failed platform). `platforms` and `host` are for tests.
 */
export async function smokeRelease({
  packages,
  scratchRoot = SCRATCH_ROOT,
  platforms = Object.keys(PLATFORMS),
  host = currentHost(),
  log = console.log,
}) {
  const problems = sumProblems(packages);
  if (problems.length) {
    for (const problem of problems) log(`SHA256SUMS: ${problem}`);
    return { code: 1, rows: [], problems };
  }
  log(`SHA256SUMS: every tarball in ${packages} matches`);
  fs.mkdirSync(scratchRoot, { recursive: true });
  const scratch = fs.mkdtempSync(path.join(scratchRoot, 'run-'));
  const names = fs.readdirSync(packages);
  const rows = [];
  // Interrupted: stop this run's warm servers by PID and drop its scratch dir.
  const onSignal = signal => {
    for (const { pid } of warmServers(scratch)) {
      try {
        process.kill(pid, 'SIGTERM');
      } catch {
        // already gone
      }
    }
    fs.rmSync(scratch, { recursive: true, force: true });
    process.exit(signal === 'SIGINT' ? 130 : 143);
  };
  process.on('SIGINT', onSignal);
  process.on('SIGTERM', onSignal);
  try {
    for (const platform of platforms) {
      rows.push(
        await smokePlatform(platform, platformTarball(names, platform), {
          packages,
          scratch,
          host,
        })
      );
    }
  } finally {
    await stopWarmServers(scratch);
    process.removeListener('SIGINT', onSignal);
    process.removeListener('SIGTERM', onSignal);
    fs.rmSync(scratch, { recursive: true, force: true });
    try {
      fs.rmdirSync(scratchRoot);
    } catch {
      // another run's scratch dir is still there
    }
  }
  log(table(rows));
  return {
    code: rows.some(row => row.result === 'FAIL') ? 1 : 0,
    rows,
    problems,
  };
}

function parseArgs(argv) {
  if (argv.length !== 2 || argv[0] !== '--packages') throw new Error(USAGE);
  return { packages: path.resolve(argv[1]) };
}

if (
  process.argv[1] &&
  path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)
) {
  let options;
  try {
    options = parseArgs(process.argv.slice(2));
  } catch (error) {
    console.error(error.message);
    process.exit(2);
  }
  const { code } = await smokeRelease(options);
  process.exit(code);
}
