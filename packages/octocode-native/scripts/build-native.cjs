#!/usr/bin/env node
/**
 * Builds and stages the native `octocode-mcp` binary (CLI and MCP server).
 *
 * Usage:
 *   build-native.cjs [--release [--all-grammars | [--no-default-grammars] [--grammar NAME]...]]
 *   build-native.cjs --release --target <platform> [--target <platform>...]
 *   build-native.cjs --release --all [--jobs N]
 *   build-native.cjs --check [--target <platform>... | --all] [--jobs N]
 *
 *   build-native.cjs --pgo | --pgo-use <file.profdata> | --lto-fat   (release; see below)
 *
 * --pgo: instrumented release build, a deterministic training workload, llvm-profdata
 * merge, then the optimized build; host-executable targets only, never with --debug.
 * --pgo-use applies an existing profile in one build. --lto-fat overrides the release
 * LTO through `--config` (Cargo.toml stays thin). Raw and merged profiles live under
 * .octocode/tmp/pgo-<platform>-<pid>/ and are removed when the build ends.
 *
 * No --target builds for the host and stages the binary into npm/<host>/,
 * where the launcher (`octocode-mcp`) finds it. A --target build
 * stages it into npm/<platform>/. Cross targets use cargo-zigbuild (Linux)
 * or cargo-xwin (Windows).
 *
 * --check type-checks the same selection for each platform through the same
 * cross tool (its C build scripts included) without linking or staging: the
 * fast loop for platform-specific code (`cfg(windows)`, `cfg(target_os)`).
 *
 * Each platform's cargo job holds a machine-wide build slot (build-slot.cjs).
 * With --target or --all every platform job runs to its end whatever the others
 * do, then one table states each platform's result, time and first error line;
 * the exit is 1 when any failed. SIGINT and SIGTERM stop every job.
 */
'use strict';

const { spawn, spawnSync } = require('child_process');
const { existsSync, mkdirSync, readFileSync, readdirSync, rmSync, statSync } = require('fs');
const { availableParallelism, homedir, totalmem } = require('os');
const { parseArgs, stripVTControlCharacters } = require('util');
const { join, relative, resolve: resolvePath } = require('path');
const { NATIVE_BINARY, PLATFORMS, executableName, getPlatformSuffix } = require('../bin/platform.cjs');
const { slotCount, withSlot } = require('./build-slot.cjs');
const { expectedFingerprint, isDebugBuild, stageFile, verifyBinaryRuns } = require('./stage-binary.cjs');
const { finishCargoRun, isCargoProgress, parseCargoLine } = require('./target-hygiene.cjs');

const ROOT = join(__dirname, '..');
// The CLI manifest owns the names accepted by Cargo. The upstream TypeScript
// crate has separate TypeScript and TSX entry points.
function grammarNames() {
  const manifest = readFileSync(join(ROOT, 'crates/cli/Cargo.toml'), 'utf8');
  return [...manifest.matchAll(/^tree-sitter-([a-z-]+) = \["octocode-native\/tree-sitter-\1"\]/gm)].map(m => m[1]);
}

/** A command-line mistake: `main` prints it with the usage text and exits 2. */
class UsageError extends Error {}

function usage(message) {
  if (message) console.error(`build-native: ${message}`);
  console.error(
    'Usage: build-native.cjs [--release | --check | --debug] [--target <platform>... | --all] [--jobs N]\n' +
      '       [--all-grammars | [--no-default-grammars] [--grammar NAME]...] (release only, dev builds include all)\n' +
      '       [--lto-fat] [--pgo | --pgo-use <file.profdata>]   (PGO and --lto-fat imply --release)\n' +
      `Platforms: ${Object.keys(PLATFORMS).join(', ')}`,
  );
  process.exit(2);
}

/** Parses the command line into build options; throws a UsageError on a bad combination. */
function parseOptions(argv) {
  let values;
  try {
    ({ values } = parseArgs({
      args: argv,
      options: {
        release: { type: 'boolean', default: false },
        debug: { type: 'boolean', default: false },
        check: { type: 'boolean', default: false },
        all: { type: 'boolean', default: false },
        target: { type: 'string', multiple: true, default: [] },
        grammar: { type: 'string', multiple: true, default: [] },
        'no-default-grammars': { type: 'boolean', default: false },
        'all-grammars': { type: 'boolean', default: false },
        jobs: { type: 'string' },
        pgo: { type: 'boolean', default: false },
        'pgo-use': { type: 'string' },
        'lto-fat': { type: 'boolean', default: false },
      },
    }));
  } catch (error) {
    throw new UsageError(error.message);
  }
  const { debug, check, all, target, jobs, pgo, 'lto-fat': ltoFat } = values;
  const pgoUse = values['pgo-use'];
  if (all && target.length) throw new UsageError('--all and --target are exclusive');
  if (check && values.release) throw new UsageError('--check and --release are exclusive');
  if (debug && values.release) throw new UsageError('--debug and --release are exclusive');
  if (pgo && pgoUse !== undefined) throw new UsageError('--pgo and --pgo-use are exclusive');
  if (pgoUse !== undefined && !pgoUse) throw new UsageError('--pgo-use needs a .profdata path');
  const optimized = pgo || pgoUse !== undefined || ltoFat;
  const grammars = [...new Set(values.grammar)];
  const noDefaultGrammars = values['no-default-grammars'];
  const allGrammars = values['all-grammars'];
  if (allGrammars && (noDefaultGrammars || grammars.length))
    throw new UsageError('--all-grammars and individual grammar selection are exclusive');
  if ((grammars.length || noDefaultGrammars || allGrammars) && !values.release && !optimized)
    throw new UsageError('grammar selection requires --release');
  if (grammars.length) {
    const available = grammarNames();
    for (const name of grammars) {
      if (!available.includes(name)) throw new UsageError(`unknown grammar ${name}: choose ${available.join(' or ')}`);
    }
  }
  if (optimized && debug) throw new UsageError('--pgo, --pgo-use and --lto-fat are release-only optimizations: they cannot combine with --debug');
  if (optimized && check) throw new UsageError('--pgo, --pgo-use and --lto-fat build a binary: they cannot combine with --check');
  const targets = all ? Object.keys(PLATFORMS) : target;
  for (const platform of targets) if (!PLATFORMS[platform]) throw new UsageError(`unknown platform ${platform}`);
  const jobCount = jobs === undefined ? null : Number(jobs);
  if (jobCount !== null && !(Number.isInteger(jobCount) && jobCount > 0)) throw new UsageError('--jobs must be a positive integer');
  return {
    release: values.release || optimized,
    grammars,
    noDefaultGrammars,
    allGrammars,
    check,
    all,
    targets,
    jobs: jobCount,
    pgo,
    pgoUse: pgoUse === undefined ? null : resolvePath(pgoUse),
    ltoFat,
  };
}

const hostPlatform = getPlatformSuffix();

/**
 * A target of another OS or CPU than the host needs a cross linker. A
 * libc-only difference (musl on a glibc host of the same CPU) links with the
 * host toolchain plus musl-tools.
 */
function needsCrossLinker(platform) {
  const host = PLATFORMS[hostPlatform];
  const target = PLATFORMS[platform];
  return !host || host.os !== target.os || host.arch !== target.arch;
}

function formatSeconds(ms) {
  return `${(ms / 1000).toFixed(1)}s`;
}

const running = new Set();

/** A diagnostic's head line: rustc's `error[E0425]: …`, Cargo's `error: …`, a cross tool's `Error: …`. */
const ERROR_LINE = /^error(?:\[E\d+\])?:/i;
/** The location rustc prints on the line under a diagnostic's head: `  --> crates/x/src/y.rs:12:5`. */
const LOCATION_LINE = /^\s*-->\s*(\S.*)$/;

/**
 * The first error line of one command's output with the location under it, if
 * any (`error[E0425]: cannot find value `x` (crates/x/src/y.rs:12:5)`), else null.
 */
function firstErrorLine(lines) {
  const plain = lines.map(line => stripVTControlCharacters(line));
  const at = plain.findIndex(line => ERROR_LINE.test(line));
  if (at < 0) return null;
  const location = LOCATION_LINE.exec(plain[at + 1] ?? '')?.[1];
  return location ? `${plain[at].trim()} (${location.trim()})` : plain[at].trim();
}

/**
 * Spawn with line-prefixed output so concurrent platform builds stay readable.
 * Cargo JSON messages on stdout go to `messages` instead of the terminal, and
 * its per-crate progress lines are dropped. A failed run rejects with an error
 * whose `firstError` is the first error line it printed (null: none).
 */
function run(label, command, args, env, messages = []) {
  const started = Date.now();
  console.log(`[${label}] $ ${command} ${args.join(' ')}`);
  return new Promise((resolve, reject) => {
    const child = spawn(command, args, { cwd: ROOT, env, stdio: ['ignore', 'pipe', 'pipe'] });
    running.add(child);
    const printed = [];
    for (const stream of [child.stdout, child.stderr]) {
      let pending = '';
      const print = line => {
        const rest = stream === child.stdout ? parseCargoLine(line, messages) : line;
        if (rest === null || isCargoProgress(rest)) return;
        printed.push(rest);
        process.stdout.write(`[${label}] ${rest}\n`);
      };
      stream.setEncoding('utf8');
      stream.on('data', chunk => {
        const lines = (pending + chunk).split('\n');
        pending = lines.pop();
        for (const line of lines) print(line);
      });
      stream.on('end', () => pending && print(pending));
    }
    child.on('error', error => {
      running.delete(child);
      reject(new Error(`[${label}] could not start ${command}: ${error.message}`));
    });
    child.on('close', (code, signal) => {
      running.delete(child);
      if (code === 0) {
        console.log(`[${label}] done in ${formatSeconds(Date.now() - started)}`);
        resolve();
      } else {
        reject(Object.assign(new Error(`[${label}] ${command} exited ${code ?? signal}`), { firstError: firstErrorLine(printed) }));
      }
    });
  });
}

/**
 * Host builds keep `target/` (warm with test/lint artifacts). Each explicit
 * platform gets its own dir so platforms never contend on one Cargo lock.
 */
function targetDir(platform) {
  return platform ? join(ROOT, 'target', 'platforms', platform) : join(ROOT, 'target');
}

/**
 * The oldest glibc a cross-linked gnu artifact runs on: Node 24's own floor
 * (nodejs/node BUILDING.md, platform list), so the binary runs wherever Node
 * does. cargo-zigbuild reads it from the target suffix; without it zig links
 * hard GLIBC_2.29/2.30 version requirements (libm `pow`/`log`, and std's
 * weak `gettid`). A native Linux build links the host's glibc instead.
 */
const GLIBC_FLOOR = '2.28';

/**
 * The oldest macOS a darwin artifact runs on, for rustc and every C build
 * script; Rust's own default for Apple Silicon.
 */
const MACOS_FLOOR = '11.0';

/**
 * Release artifacts name no path of the machine that built them. Rust paths
 * map through `--remap-path-prefix` (the last matching prefix wins, so the
 * most specific comes last). C and C++ use the same prefixes for __FILE__.
 */
function pathRemaps() {
  const repo = join(ROOT, '..', '..');
  const cargoHome = process.env.CARGO_HOME || join(homedir(), '.cargo');
  const maps = [[homedir(), '/home'], [cargoHome, '/cargo'], [repo, '/octocode']];
  const rustflags = maps.map(([from, to]) => `--remap-path-prefix=${from}=${to}`);
  const cflags = maps.map(([from, to]) => `-ffile-prefix-map=${from}=${to}`);
  return { rustflags, cflags };
}

/**
 * The Cargo invocation for `platform` (null: the host) as `{ command, args,
 * env }`; env holds only the variables it adds. `rustflags` (release only) join
 * the path remaps in the target's `--config` rustflags; `ltoFat` overrides the
 * profile's LTO.
 */
function hostsCommand(platform, { release = false, check = false, ltoFat = false, grammars = [], noDefaultGrammars = false, allGrammars = false, rustflags: extraRustflags = [] }, dir) {
  const target = platform && PLATFORMS[platform];
  const shipped = target || PLATFORMS[hostPlatform];
  const env = {};
  // `--config` arrays join the config file's: the Windows crt-static flags stay.
  const releaseConfig = [];
  if (release) {
    const { rustflags, cflags } = pathRemaps();
    releaseConfig.push('--config', `target.${shipped.triple}.rustflags=${JSON.stringify([...rustflags, ...extraRustflags])}`);
    // Fat LTO for this build only: a --config override, Cargo.toml stays thin.
    if (ltoFat) releaseConfig.push('--config', 'profile.release.lto="fat"');
    if (shipped.os !== 'win32') {
      env.CFLAGS = env.CXXFLAGS = [process.env.CFLAGS, '-fno-unwind-tables', '-fno-asynchronous-unwind-tables', ...cflags].filter(Boolean).join(' ');
    } else if (platform && needsCrossLinker(platform)) {
      // clang-cl reads CL for both C and C++. Setting TARGET_CFLAGS instead
      // would replace cargo-xwin's SDK include paths.
      const remaps = cflags.map(flag => `"/clang:${flag}"`);
      env.CL = [process.env.CL, ...remaps].filter(Boolean).join(' ');
    }
    if (shipped.os === 'darwin') env.MACOSX_DEPLOYMENT_TARGET = MACOS_FLOOR;
  }
  const subcommand = check ? 'check' : 'build';
  let command = 'cargo';
  let cargo = [subcommand];
  let triple = target?.triple;
  if (target && needsCrossLinker(platform)) {
    // `cargo zigbuild` is only the build subcommand; check is `cargo-zigbuild check`.
    if (target.os === 'linux') {
      [command, cargo] = ['cargo-zigbuild', [check ? 'check' : 'zigbuild']];
      if (target.libc === 'gnu') triple = `${target.triple}.${GLIBC_FLOOR}`;
    } else if (target.os === 'win32') cargo = ['xwin', subcommand];
  }
  const args = [
    ...cargo,
    '--locked',
    '-p', 'octocode-cli',
    '--bins',
    // Dev builds share compiled crates with `test:rust` (see crates/runtime `dev-unify`).
    ...(release ? ['--release', ...releaseConfig] : ['--features', 'octocode-native/dev-unify']),
    ...(noDefaultGrammars ? ['--no-default-features'] : []),
    ...(allGrammars ? ['--features', 'all-grammars'] : []),
    ...(grammars.length ? ['--features', grammars.map(name => `tree-sitter-${name}`).join(',')] : []),
    ...(target ? ['--target', triple] : []),
    '--target-dir', dir,
    // Lists every unit's outputs, fresh ones included: target-hygiene.cjs records them.
    '--message-format=json-render-diagnostics',
  ];
  return { command, args, env };
}

function stageBinary(platform, explicitTarget, release, dir, packageDir = join(ROOT, 'npm', platform)) {
  const profile = release ? 'release' : 'debug';
  const built = explicitTarget ? join(dir, PLATFORMS[platform].triple, profile) : join(dir, profile);
  mkdirSync(packageDir, { recursive: true });
  const file = executableName(PLATFORMS[platform].os);
  const source = join(built, file);
  const destination = join(packageDir, file);
  let verify;
  if (platform === hostPlatform) {
    const { version } = require(join(packageDir, 'package.json'));
    const expected = `${NATIVE_BINARY} ${version}+${expectedFingerprint().slice(0, 8)}`;
    verify = candidate => {
      const reported = verifyBinaryRuns(candidate, version);
      if (reported !== expected) {
        throw new Error(`Binary contract fingerprint mismatch for ${source}: reports '${reported}', expected '${expected}' from the generated tool contract. Rebuild the native host against the current contract.`);
      }
    };
  }
  // The launchers run the staged binary, so a dev build must replace it; say so when it was a release.
  const replacesRelease = !release && statSync(destination, { throwIfNoEntry: false })?.isFile() && !isDebugBuild(readFileSync(destination));
  stageFile(source, destination, { executable: true, verify });
  if (replacesRelease) {
    console.warn(`WARNING: ${destination} was a release binary; this dev build replaced it. Rebuild it (build:publish) before packing a release: check-outputs --all and pack-release refuse a debug build.`);
  }
  return [destination];
}

/**
 * The build dir a staged platform build leaves for deletion, else null. A
 * release `--all` build is the release line's one-off: its per-platform dirs
 * (0.5-0.7 GB each) are not reused before the next release, while `target/`
 * holds the host's warm dev, test and lint builds and stays.
 */
function buildDirToDrop(platform, explicitTarget, options) {
  return explicitTarget && options.all && options.release && !options.check ? targetDir(platform) : null;
}

/**
 * cargo-xwin keeps one cache for every target and process (the MSVC CRT and
 * SDK, cmake toolchain files, and a `clang-cl` symlink to clang that it deletes
 * and recreates on every run: rust-cross/cargo-xwin src/compiler/clang_cl.rs).
 * Two runs at once fail ("Failed to setup clang-cl symlink ... File exists"),
 * or one deletes the compiler the other's C build scripts call, so each
 * cargo-xwin job holds this machine-wide lock for its whole run.
 */
const XWIN_LOCK = { kind: 'xwin', count: 1 };

/**
 * Queue order for concurrent builds: `win32-*` targets share the one xwin lock, so back to back they
 * would leave a worker waiting. Alternate them with the other targets (windows first, as the slowest);
 * each group keeps its own order, and any windows left over once the others run out stay together.
 */
function orderTargetsForParallelism(targets) {
  const windows = targets.filter(target => target.startsWith('win32-'));
  const others = targets.filter(target => !target.startsWith('win32-'));
  const ordered = [];
  for (let i = 0; i < windows.length || i < others.length; i++) {
    if (i < windows.length) ordered.push(windows[i]);
    if (i < others.length) ordered.push(others[i]);
  }
  return ordered;
}

/** The machine-wide lock a job's cross tool needs beside its build slot, else null. */
function crossToolLock({ command, args }) {
  return command === 'cargo' && args[0] === 'xwin' ? XWIN_LOCK : null;
}

/**
 * Each cross tool a platform job can run: the call that proves it works on this
 * machine, and the command that installs it. zig is found the way
 * cargo-zigbuild finds it (`python -m ziglang`, then `zig`:
 * rust-cross/cargo-zigbuild src/zig/locate.rs), so its probe goes through
 * cargo-zigbuild and only runs once cargo-zigbuild itself answered.
 */
const CROSS_TOOLS = {
  'cargo-zigbuild': { probe: ['cargo-zigbuild', ['--version']], install: 'cargo install --locked cargo-zigbuild' },
  zig: { probe: ['cargo-zigbuild', ['zig', 'cc', '--', '--version']], install: 'pip3 install ziglang (or brew install zig)' },
  'cargo-xwin': { probe: ['cargo', ['xwin', '--version']], install: 'cargo install --locked cargo-xwin' },
};

/** The cross tools a job's Cargo invocation runs, in the order each needs the one before. */
function crossTools(invocation) {
  if (invocation.command === 'cargo-zigbuild') return ['cargo-zigbuild', 'zig'];
  return crossToolLock(invocation) ? ['cargo-xwin'] : [];
}

const probed = new Map();

/** Runs `command args` once per process from the package root: `{ ok, stdout }`. */
function probeCommand(command, args) {
  const key = [command, ...args].join(' ');
  if (!probed.has(key)) {
    const result = spawnSync(command, args, { cwd: ROOT, encoding: 'utf8', stdio: ['ignore', 'pipe', 'pipe'] });
    probed.set(key, { ok: !result.error && result.status === 0, stdout: result.stdout ?? '' });
  }
  return probed.get(key);
}

/**
 * What an explicit `platform` job lacks on this machine, one `<what> is missing:
 * <install command>` each, checked before it waits for a build slot. Each cross
 * tool's own call decides; the Rust target is checked only where rustup answers
 * (without rustup, Cargo's own error names a missing target).
 */
function missingTools(platform, options, probe = probeCommand) {
  const missing = [];
  for (const tool of crossTools(hostsCommand(platform, options, targetDir(platform)))) {
    if (!probe(...CROSS_TOOLS[tool].probe).ok) {
      missing.push(`${tool} is missing: ${CROSS_TOOLS[tool].install}`);
      break;
    }
  }
  const { triple } = PLATFORMS[platform];
  const installed = probe('rustup', ['target', 'list', '--installed']);
  if (installed.ok && !installed.stdout.split('\n').some(line => line.trim() === triple)) {
    missing.push(`Rust target ${triple} is missing: rustup target add ${triple}`);
  }
  return missing;
}

// ── Profile-guided optimization (opt-in: --pgo, --pgo-use) ────────────────────
// Modeled on astral-sh/ruff's workflow: an instrumented release build runs a
// deterministic workload, `llvm-profdata merge` folds the raw profiles into one
// .profdata, and the optimized build applies it.

const REPO_ROOT = join(ROOT, '..', '..');
const PROFDATA_HINT = 'llvm-profdata not found. Install it with: rustup component add llvm-tools (or set LLVM_PROFDATA to its path)';

/**
 * The `llvm-profdata` executable: `LLVM_PROFDATA`, then the active rustup
 * toolchain's `llvm-tools` component (`<sysroot>/lib/rustlib/<host>/bin`, the
 * sibling of `rustc --print target-libdir`), then `PATH`, then `xcrun` on
 * macOS. `The `{ env, platform, exists, run }` arguments inject the process boundary for tests. Throws with an install hint.
 */
function resolveLlvmProfdata({ env = process.env, platform = process.platform, exists = existsSync, run: exec = defaultRun } = {}) {
  const exe = platform === 'win32' ? 'llvm-profdata.exe' : 'llvm-profdata';
  if (env.LLVM_PROFDATA) {
    if (!exists(env.LLVM_PROFDATA)) throw new Error(`LLVM_PROFDATA points at a missing file: ${env.LLVM_PROFDATA}`);
    return env.LLVM_PROFDATA;
  }
  const libdir = exec('rustc', ['--print', 'target-libdir']);
  if (libdir.ok && libdir.stdout.trim()) {
    const candidate = join(libdir.stdout.trim(), '..', 'bin', exe);
    if (exists(candidate)) return candidate;
  }
  if (exec(exe, ['--version']).ok) return exe;
  if (platform === 'darwin') {
    const found = exec('xcrun', ['--find', 'llvm-profdata']);
    const path = found.stdout.trim();
    if (found.ok && path && exists(path)) return path;
  }
  throw new Error(PROFDATA_HINT);
}

/** `{ ok, stdout }` for one command run synchronously. */
function defaultRun(command, args) {
  const result = spawnSync(command, args, { encoding: 'utf8', stdio: ['ignore', 'pipe', 'ignore'] });
  return { ok: !result.error && result.status === 0, stdout: result.stdout ?? '' };
}

/** Scratch for one PGO run's raw and merged profiles: always under the repo's `.octocode/tmp`. */
function pgoScratchDir(platform, pid = process.pid) {
  return join(REPO_ROOT, '.octocode', 'tmp', `pgo-${platform}-${pid}`);
}

/** rustc flags for the instrumented stage (4 value-profile counters per indirect call site avoids counter exhaustion). */
function pgoGenerateFlags(profrawDir) {
  return [`-Cprofile-generate=${profrawDir}`, '-Cllvm-args=-vp-counters-per-site=4'];
}

/** rustc flags that apply a merged profile; a function the profile lacks is warned about. */
function pgoUseFlags(profdata) {
  return [`-Cprofile-use=${profdata}`, '-Cllvm-args=-pgo-warn-missing-function'];
}

/**
 * Adds `flags` to the rustflags the caller's environment already sets
 * (`CARGO_ENCODED_RUSTFLAGS`, else `RUSTFLAGS`: Cargo then ignores the config
 * rustflags, so what the caller set, `-D warnings` and target flags included,
 * must stay). Returns `{ env, configFlags }`: the variable to set, else the
 * flags for the `--config` rustflags array that carries the path remaps.
 */
function composePgoRustflags(base, flags) {
  const SEP = '\x1f';
  if (base.CARGO_ENCODED_RUSTFLAGS) {
    return { env: { CARGO_ENCODED_RUSTFLAGS: [base.CARGO_ENCODED_RUSTFLAGS, ...flags].join(SEP) }, configFlags: [] };
  }
  if (base.RUSTFLAGS?.trim()) {
    const existing = base.RUSTFLAGS.trim().split(/\s+/);
    return { env: { CARGO_ENCODED_RUSTFLAGS: [...existing, ...flags].join(SEP) }, configFlags: [] };
  }
  return { env: {}, configFlags: flags };
}

/** Why `--pgo` cannot train a `platform` build on this host, else null: the instrumented binary must run here. */
function pgoRefusal(platform, options) {
  if (options.check) return '--pgo builds a binary: it cannot combine with --check';
  if (!options.release) return '--pgo is a release-only optimization: it cannot combine with --debug';
  if (platform !== hostPlatform && needsCrossLinker(platform)) {
    return `--pgo trains by running the instrumented binary, which ${process.platform}-${process.arch} cannot execute for ${platform}; build it on a ${platform} host and pass the profile with --pgo-use`;
  }
  return null;
}

/**
 * The queries the training workload sends, as `[tool, arguments]` pairs. They
 * cover the schema, the ripgrep prefilter and parser, the Tree-sitter
 * grammars (tree, symbols, structural match) and the file reader and sanitizer.
 */
function pgoTrainingCalls({ noDefaultGrammars = false, grammars = [] } = {}) {
  const queries = {
    localSearch: [
      { rgCommand: "rg -c 'pub fn' packages/octocode-native/crates" },
      { rgCommand: "rg -n -C 2 'fn main' packages/octocode-native/crates/cli/src" },
      { rgCommand: "rg -l -i 'TODO|FIXME' packages/octocode-native/scripts" },
    ],
    structureSearch: [
      { operation: 'tree', path: 'packages/octocode-native/crates/io', maxDepth: 2 },
      { operation: 'symbols', path: 'packages/octocode-native/scripts/build-native.cjs' },
      { operation: 'symbols', path: 'packages/octocode-native/crates/io/src/lib.rs' },
      { operation: 'match', path: 'packages/octocode-native/scripts', parser: 'javascript', rule: { pattern: 'require($A)' }, limit: 20 },
      { operation: 'match', path: 'packages/octocode-native/crates/io/src', parser: 'rust', rule: { kind: 'function_item' }, limit: 20 },
    ],
    localFetch: [
      { path: 'packages/octocode-native/scripts/build-native.cjs', matchString: ['hostsCommand'], block: true },
      { path: 'packages/octocode-native/crates/io/src/lib.rs', ranges: [{ startLine: 1, endLine: 80 }] },
      { path: 'packages/octocode-native/package.json' },
    ],
  };
  if (noDefaultGrammars) {
    const enabled = name => grammars.includes(name);
    queries.structureSearch = queries.structureSearch.filter(query => {
      if (query.operation === 'tree') return true;
      return enabled(query.parser ?? (query.path.endsWith('.rs') ? 'rust' : 'javascript'));
    });
    if (!enabled('javascript')) queries.localFetch[0].block = false;
  }
  return [
    ['schema', []],
    ...Object.entries(queries).map(([tool, list]) => [tool, [JSON.stringify({ queries: list })]]),
  ];
}

/**
 * Builds the newline-delimited MCP stdio JSON-RPC session for the tool calls in
 * `calls`, so the instrumented binary executes every local engine path in-process
 * and flushes its `.profraw` counters on stdin EOF.
 */
function buildPgoMcpSession(calls) {
  const lines = [
    JSON.stringify({
      jsonrpc: '2.0',
      id: 0,
      method: 'initialize',
      params: { protocolVersion: '2024-11-05', capabilities: {}, clientInfo: { name: 'octocode-pgo', version: '1.0.0' } },
    }),
    JSON.stringify({ jsonrpc: '2.0', method: 'notifications/initialized' }),
  ];
  let id = 1;
  for (const [tool, args] of calls) {
    if (tool === 'schema' || !args[0]) continue;
    lines.push(JSON.stringify({
      jsonrpc: '2.0',
      id: id++,
      method: 'tools/call',
      params: { name: tool, arguments: JSON.parse(args[0]) },
    }));
  }
  return `${lines.join('\n')}\n`;
}

/**
 * Runs the instrumented `bin` through the deterministic workload from the repo
 * root: CLI calls, one in-process `mcp` stdio batch (which flushes all engine
 * crate counters on EOF), and `auth logout` under the isolated `HOME` so any
 * warm server started during CLI calls stops cleanly and flushes its `.profraw`
 * before `llvm-profdata merge` runs. Returns the call count.
 */
function runPgoTrainingWorkload({ bin, scratch, profrawDir, cwd = REPO_ROOT, spawnFn = spawnSync, calls = pgoTrainingCalls() }) {
  const home = join(scratch, 'home');
  mkdirSync(home, { recursive: true });
  const env = {
    ...process.env,
    HOME: home,
    USERPROFILE: home,
    OCTOCODE_HOME: join(home, '.octocode'),
    OCTOCODE_ENABLE_LOCAL: '1',
    LLVM_PROFILE_FILE: join(profrawDir, 'octocode-%p-%m.profraw'),
  };
  let ran = 0;
  for (const [tool, args] of calls) {
    const result = spawnFn(bin, [tool].concat(args), { cwd, env, encoding: 'utf8', stdio: ['ignore', 'ignore', 'pipe'] });
    if (result.error) throw new Error(`PGO training could not start ${bin}: ${result.error.message}`);
    if (result.status !== 0) console.warn('[pgo]', tool, 'exited', result.status ?? result.signal, '(its profile still counts)');
    ran++;
  }
  const mcpResult = spawnFn(bin, ['mcp'], {
    cwd,
    env,
    input: buildPgoMcpSession(calls),
    encoding: 'utf8',
    stdio: ['pipe', 'ignore', 'pipe'],
  });
  if (mcpResult.error) throw new Error(`PGO training could not start ${bin} mcp: ${mcpResult.error.message}`);
  ran++;
  // Stop any warm server started under scratch/home so it flushes its .profraw and leaves no orphan daemon.
  spawnFn(bin, ['auth', 'logout'], { cwd, env, encoding: 'utf8', stdio: ['ignore', 'ignore', 'ignore'] });
  return ran;
}

/** The `.profraw` files in `dir`. */
function listProfraw(dir) {
  return readdirSync(dir).filter(name => name.endsWith('.profraw')).map(name => join(dir, name));
}

/** `llvm-profdata merge` of every `.profraw` in `profrawDir` into `output`; throws when there is none or the merge fails. */
function mergeProfiles({ llvmProfdata, profrawDir, output, spawnFn = spawnSync }) {
  const raws = listProfraw(profrawDir);
  if (!raws.length) throw new Error(`PGO training wrote no .profraw files under ${profrawDir}: the binary was not instrumented`);
  const result = spawnFn(llvmProfdata, ['merge', '-o', output, ...raws], { encoding: 'utf8', stdio: ['ignore', 'inherit', 'pipe'] });
  if (result.error) throw new Error(`could not run ${llvmProfdata}: ${result.error.message}`);
  if (result.status !== 0) throw new Error(`llvm-profdata merge exited ${result.status ?? result.signal}: ${(result.stderr ?? '').trim()}`);
  return raws.length;
}

/**
 * One cargo job for `platform` (null: the host) in build dir `dir`, under its
 * build slot (and its cross tool's lock). `flags` are extra rustflags that
 * join the caller's. Only a recorded job updates the target dir's keep list.
 */
async function cargoJob({ label, stage, selection, target, options, dir, flags = [], record = true }) {
  const { env: flagEnv, configFlags } = composePgoRustflags(process.env, flags);
  const { command, args, env } = hostsCommand(target, { ...options, rustflags: configFlags }, dir);
  const build = () => withSlot(`build-native ${selection}`, async slot => {
    const messages = [];
    const startedMs = Date.now();
    let success = false;
    try {
      await run(`${label}:${stage}`, command, args, { ...slot.env, ...env, ...flagEnv }, messages);
      success = true;
    } finally {
      if (record) finishCargoRun({ selection, messages, success, startedMs, targetRoot: targetDir(null), log: line => console.log(`[${label}] ${line}`) });
    }
  });
  // The cross-tool lock comes first, so a job waiting on it holds no build slot.
  const lock = crossToolLock({ command, args });
  await (lock ? withSlot(`build-native ${selection}`, build, lock) : build());
}

/**
 * The three PGO stages for one platform: an instrumented release build (its own
 * build dir), the training workload, `llvm-profdata merge`; resolves with the
 * merged `.profdata` path. The scratch dir is the caller's to remove.
 */
async function trainProfile({ label, platform, target, options, scratch }) {
  const llvmProfdata = resolveLlvmProfdata();
  const profrawDir = join(scratch, 'profraw');
  mkdirSync(profrawDir, { recursive: true });
  const instrumentDir = join(ROOT, 'target', `pgo-instrument-${platform}`);
  try {
    console.log(`[${label}] PGO 1/3: instrumented release build`);
    await cargoJob({ label, stage: 'pgo-instrument', selection: `pgo-instrument-${platform}`, target, options, dir: instrumentDir, flags: pgoGenerateFlags(profrawDir), record: false });
    const built = target ? join(instrumentDir, PLATFORMS[platform].triple, 'release') : join(instrumentDir, 'release');
    console.log(`[${label}] PGO 2/3: training workload`);
    const calls = runPgoTrainingWorkload({ bin: join(built, executableName(PLATFORMS[platform].os)), scratch, profrawDir, calls: pgoTrainingCalls(options) });
    const merged = join(scratch, 'merged.profdata');
    const files = mergeProfiles({ llvmProfdata, profrawDir, output: merged });
    console.log(`[${label}] PGO: merged ${files} profile(s) from ${calls} calls into ${relative(REPO_ROOT, merged)}`);
    return merged;
  } finally {
    rmSync(instrumentDir, { recursive: true, force: true });
  }
}

async function buildPlatform(platform, explicitTarget, options) {
  const label = explicitTarget ? platform : 'host';
  const target = explicitTarget ? platform : null;
  if (target) {
    const missing = missingTools(target, options);
    if (missing.length) throw new Error(missing.join('; '));
  }
  if (options.pgo) {
    const refusal = pgoRefusal(platform, options);
    if (refusal) throw new Error(refusal);
  }
  const dir = targetDir(target);
  const mode = options.check ? 'check' : options.release ? 'build-release' : 'build-dev';
  const scratch = options.pgo ? pgoScratchDir(platform) : null;
  try {
    let flags = options.pgoUse ? pgoUseFlags(options.pgoUse) : [];
    if (options.pgoUse && !existsSync(options.pgoUse)) throw new Error(`--pgo-use file not found: ${options.pgoUse}`);
    if (options.pgo) flags = pgoUseFlags(await trainProfile({ label, platform, target, options, scratch }));
    if (options.pgo) console.log(`[${label}] PGO 3/3: optimized release build`);
    await cargoJob({ label, stage: options.check ? 'check' : 'build', selection: `${mode}-${target ?? 'host'}`, target, options, dir, flags });
  } finally {
    if (scratch) rmSync(scratch, { recursive: true, force: true });
  }
  if (options.check) return;

  const staged = stageBinary(platform, explicitTarget, options.release, dir);
  for (const artifact of staged) console.log(`[${label}] staged ${relative(ROOT, artifact)}`);
  const drop = buildDirToDrop(platform, explicitTarget, options);
  if (drop) {
    rmSync(drop, { recursive: true, force: true });
    console.log(`[${label}] removed ${relative(ROOT, drop)}`);
  }
}

/**
 * Concurrent platform builds. Each one ends in serial work (the engine's
 * codegen-units = 1, then thin LTO), so most cores idle under one build; memory
 * bounds them, at a few GB peak per release link. Measured 2026-10-25 on 12
 * cores / 32 GB, 8 platforms: 3 jobs 751 s (31% CPU), 4 jobs 521 s (45% CPU),
 * peak RSS 2.9-3.9 GB, no swap-outs. A job past the build slot count only waits.
 */
function defaultJobs(count) {
  const byCpu = Math.max(1, Math.floor(availableParallelism() / 2));
  const byMemory = Math.max(1, Math.floor(totalmem() / (8 * 1024 ** 3)));
  return Math.min(count, byCpu, byMemory, slotCount());
}

/**
 * Runs `job(platform)` for every platform, `jobs` at a time. Each job runs to
 * its end whatever the others do: a failed platform never stops another. Resolves
 * with one `{ platform, ok, ms, error }` per platform, in `platforms` order;
 * `error` is the failed command's first error line, else its message.
 */
async function runPlatformJobs(platforms, jobs, job, now = Date.now) {
  const results = [];
  let next = 0;
  const worker = async () => {
    while (next < platforms.length) {
      const index = next++;
      const platform = platforms[index];
      const started = now();
      try {
        await job(platform);
        results[index] = { platform, ok: true, ms: now() - started };
      } catch (error) {
        results[index] = { platform, ok: false, ms: now() - started, error: error.firstError ?? error.message };
      }
    }
  };
  await Promise.all(Array.from({ length: Math.min(jobs, platforms.length) }, worker));
  return results;
}

/** One table of platform results (platform, ok or failed, seconds, first error line) and the exit code: 1 when any failed. */
function platformSummary(results, elapsedMs) {
  const rows = [
    ['platform', 'result', 'seconds', 'first error'],
    ...results.map(({ platform, ok, ms, error }) => [platform, ok ? 'ok' : 'failed', (ms / 1000).toFixed(1), error ?? '']),
  ];
  const widths = [0, 1, 2].map(column => Math.max(...rows.map(row => row[column].length)));
  const table = rows.map(row => row.map((cell, column) => (column < 3 ? cell.padEnd(widths[column]) : cell)).join('  ').trimEnd());
  const failed = results.filter(result => !result.ok).length;
  const outcome = failed ? `${failed} of ${results.length} platform(s) failed` : `${results.length} platform(s) ok`;
  return { text: `${table.join('\n')}\nbuild-native: ${outcome} in ${formatSeconds(elapsedMs)}`, code: failed ? 1 : 0 };
}

async function main() {
  let options;
  try {
    options = parseOptions(process.argv.slice(2));
  } catch (error) {
    if (error instanceof UsageError) usage(error.message);
    throw error;
  }
  if (!hostPlatform && !options.targets.length) usage(`unsupported host ${process.platform}-${process.arch}`);
  const started = Date.now();
  const onSignal = signal => {
    for (const child of running) child.kill(signal);
    process.exit(130);
  };
  process.on('SIGINT', onSignal);
  process.on('SIGTERM', onSignal);

  if (!options.targets.length) {
    try {
      await buildPlatform(hostPlatform, false, options);
    } catch (error) {
      console.error(error.message);
      process.exit(1);
    }
    console.log(`build-native finished in ${formatSeconds(Date.now() - started)}`);
    return;
  }
  const queue = orderTargetsForParallelism(options.targets);
  const jobs = options.jobs ?? defaultJobs(queue.length);
  console.log(`${options.check ? 'checking' : 'building'} ${queue.join(', ')} with ${jobs} concurrent platform job(s)`);
  const results = await runPlatformJobs(queue, jobs, async platform => {
    try {
      await buildPlatform(platform, true, options);
    } catch (error) {
      console.error(`[${platform}] failed: ${error.message}`);
      throw error;
    }
  });
  const inTargetOrder = results.toSorted((a, b) => options.targets.indexOf(a.platform) - options.targets.indexOf(b.platform));
  const { text, code } = platformSummary(inTargetOrder, Date.now() - started);
  console.log(`\n${text}`);
  process.exitCode = code;
}

if (require.main === module) main();
else
  module.exports = {
    GLIBC_FLOOR,
    MACOS_FLOOR,
    UsageError,
    composePgoRustflags,
    listProfraw,
    mergeProfiles,
    parseOptions,
    pgoGenerateFlags,
    pgoRefusal,
    pgoScratchDir,
    pgoTrainingCalls,
    pgoUseFlags,
    resolveLlvmProfdata,
    runPgoTrainingWorkload,
    buildDirToDrop,
    crossToolLock,
    firstErrorLine,
    hostsCommand,
    missingTools,
    orderTargetsForParallelism,
    platformSummary,
    runPlatformJobs,
    stageBinary,
    targetDir,
  };
