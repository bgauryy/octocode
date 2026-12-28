'use strict';

const assert = require('node:assert/strict');
const { test } = require('node:test');
const {
  mkdirSync,
  mkdtempSync,
  readFileSync,
  readdirSync,
  statSync,
  writeFileSync,
  rmSync,
} = require('node:fs');
const { join } = require('node:path');
const { tmpdir } = require('node:os');

const json = path => JSON.parse(readFileSync(path, 'utf8'));

test('every native build script routes through build-native.cjs', () => {
  const scripts = json(join(__dirname, '..', 'package.json')).scripts;
  const { PLATFORMS } = require('../bin/platform.cjs');
  const driver = 'node scripts/build-native.cjs';
  assert.equal(scripts.build, `${driver} --release`);
  assert.equal(scripts['build:dev'], driver);
  assert.equal(
    scripts['build:all'],
    `yarn clean:binaries && ${driver} --release --all`
  );
  assert.equal(scripts['build:target'], `${driver} --release --target`);
  assert.equal(scripts['check:target'], `${driver} --check --target`);
  for (const platform of Object.keys(PLATFORMS))
    assert.equal(scripts[`build:${platform}`], undefined, platform);
  for (const [name, command] of Object.entries(scripts)) {
    if (name.startsWith('build'))
      assert.doesNotMatch(command, /cargo build|--only/, name);
  }
});

test('every package script that compiles Rust holds a build slot', () => {
  const scripts = json(join(__dirname, '..', 'package.json')).scripts;
  const compiles =
    /\bcargo (?:build|check|clippy|hack|llvm-cov|mutants|nextest|test)\b/;
  const slotted = Object.entries(scripts).filter(([, command]) =>
    compiles.test(command)
  );
  assert.ok(slotted.length > 0);
  for (const [name, command] of slotted)
    assert.match(command, /^node scripts\/build-slot\.cjs -- cargo /, name);
});

test('test:rust and coverage:rust run the selections, and bacon test jobs repeat them', () => {
  const { SELECTIONS } = require('../scripts/rust-tests.cjs');
  const scripts = json(join(__dirname, '..', 'package.json')).scripts;
  assert.equal(scripts['test:rust'], 'node scripts/rust-tests.cjs');
  assert.equal(
    scripts['coverage:rust'],
    'node scripts/rust-tests.cjs --coverage'
  );
  assert.ok(SELECTIONS.length > 0);
  for (const selection of SELECTIONS) assert.equal(selection[0], '--locked');
  const bacon = readFileSync(
    join(__dirname, '..', 'bacon.toml'),
    'utf8'
  ).replace(/,\s+/g, ', ');
  for (const selection of SELECTIONS) {
    assert.ok(
      bacon.includes(selection.map(arg => JSON.stringify(arg)).join(', ')),
      selection.join(' ')
    );
  }
});

test('libtest skips exactly what nextest runs, and every run reuses one selection', () => {
  const {
    SELECTIONS,
    PROCESS_TESTS,
    PROCESS_FILTER,
    UNIT,
    RUNS,
    buildArgs,
    runArgs,
    unitTestArgs,
  } = require('../scripts/rust-tests.cjs');
  // libtest's --skip matches a literal piece anywhere in a name, as an unanchored nextest
  // regex does only while the piece holds no regex syntax.
  for (const name of PROCESS_TESTS)
    assert.doesNotMatch(name, /[\\^$.*+?()[\]{}|/]/, name);
  assert.equal(PROCESS_FILTER, `test(/${PROCESS_TESTS.join('|')}/)`);
  assert.deepEqual(
    unitTestArgs(UNIT),
    PROCESS_TESTS.flatMap(name => ['--skip', name])
  );
  assert.ok(SELECTIONS.includes(UNIT.selection));
  assert.deepEqual(
    buildArgs(UNIT).slice(-UNIT.selection.length),
    UNIT.selection
  );
  for (const run of RUNS) {
    const args = runArgs(run);
    assert.equal(args[args.indexOf('-E') + 1], PROCESS_FILTER, run.name);
    assert.ok(SELECTIONS.includes(run.selection), run.name);
  }
});

test('the process-heavy group names only tests the nextest run holds', () => {
  const { PROCESS_TESTS } = require('../scripts/rust-tests.cjs');
  const nextest = readFileSync(
    join(__dirname, '..', '.config', 'nextest.toml'),
    'utf8'
  );
  const group = /^filter = '(.+)'\ntest-group = "process-heavy"$/m.exec(
    nextest
  );
  assert.ok(group, 'nextest.toml assigns the process-heavy group');
  const pieces = [...group[1].matchAll(/test\(\/(.+?)\/\)/g)].flatMap(
    ([, regex]) => regex.split('|').map(piece => piece.replace(/^\^/, ''))
  );
  assert.ok(pieces.length > 0);
  for (const piece of pieces) assert.ok(PROCESS_TESTS.includes(piece), piece);
});

test('runtime trust checks that launch recording servers run in isolated processes', () => {
  const { PROCESS_TESTS } = require('../scripts/rust-tests.cjs');
  const nextest = readFileSync(join(__dirname, '..', '.config', 'nextest.toml'), 'utf8');
  for (const module of [
    'lsp_search::tests::fetched_code',
    'lsp_search::tests::build_scripts_gate',
  ]) {
    assert.ok(PROCESS_TESTS.includes(module), `${module} must not share a libtest process`);
    assert.ok(nextest.includes(module), `${module} must share the child-process concurrency budget`);
  }
});

test('cargo dev-test is the first Rust test selection under libtest', () => {
  const { SELECTIONS } = require('../scripts/rust-tests.cjs');
  const config = readFileSync(
    join(__dirname, '..', '.cargo', 'config.toml'),
    'utf8'
  );
  const alias =
    /^dev-test = "test (.+) --config=target\.'cfg\(all\(\)\)'\.runner=\\"scripts\/test-watchdog\.cjs\\""$/m.exec(
      config
    );
  assert.ok(alias, 'the dev-test alias is defined, with its stuck-test runner');
  assert.deepEqual(alias[1].split(/\s+/), SELECTIONS[0]);
});

test('the main Rust test selection covers every workspace crate with tests', () => {
  const { existsSync } = require('node:fs');
  const { SELECTIONS } = require('../scripts/rust-tests.cjs');
  const rootManifest = readFileSync(
    join(__dirname, '..', 'Cargo.toml'),
    'utf8'
  );
  const membersLine = /^members = \[([^\]]+)\]/m.exec(rootManifest);
  assert.ok(membersLine, 'workspace members declared');
  const members = [...membersLine[1].matchAll(/"([^"]+)"/g)].map(
    ([, dir]) => dir
  );
  const selected = new Set();
  for (let i = 0; i < SELECTIONS[0].length; i += 1) {
    if (SELECTIONS[0][i] === '-p') selected.add(SELECTIONS[0][i + 1]);
  }
  for (const dir of members) {
    const manifest = readFileSync(
      join(__dirname, '..', dir, 'Cargo.toml'),
      'utf8'
    );
    const name = /^name = "([^"]+)"/m.exec(manifest)?.[1];
    assert.ok(name, dir);
    const hasTestsDir = existsSync(join(__dirname, '..', dir, 'tests'));
    const libTestDisabled = /^\[lib\][\s\S]*?^test = false$/m.test(manifest);
    if (libTestDisabled && !hasTestsDir) continue;
    assert.ok(
      selected.has(name),
      `${name} (${dir}) has runnable tests and must appear in SELECTIONS[0]`
    );
  }
});

test('host build selects the CLI crate in one locked cargo invocation', () => {
  const { PLATFORMS } = require('../bin/platform.cjs');
  const { GLIBC_FLOOR, hostsCommand } = require('../scripts/build-native.cjs');
  for (const platform of [null, ...Object.keys(PLATFORMS)]) {
    for (const mode of [{ release: true }, { check: true }]) {
      const { command, args } = hostsCommand(platform, mode, '/tmp/hosts');
      const line = args.join(' ');
      assert.match(command, /^cargo(-zigbuild)?$/);
      assert.match(line, /-p octocode-cli --bins/);
      assert.match(line, /--locked/);
      assert.match(line, /--target-dir \/tmp\/hosts/);
      assert.doesNotMatch(line, /--all-features/);
      assert.equal(line.includes('--release'), Boolean(mode.release), line);
      if (platform)
        assert.match(
          line,
          new RegExp(`--target ${PLATFORMS[platform].triple}`)
        );
      // A check never links: every cross tool runs its `check` subcommand.
      if (mode.check)
        assert.ok([args[0], args[1]].includes('check'), `${command} ${line}`);
      // zigbuild links gnu targets against Node's glibc floor, not zig's default.
      if (command === 'cargo-zigbuild' && PLATFORMS[platform].libc === 'gnu') {
        assert.match(
          line,
          new RegExp(
            `--target ${PLATFORMS[platform].triple}\\.${GLIBC_FLOOR.replace('.', '\\.')} `
          )
        );
      }
    }
  }
});

test('release grammars are independent opt-ins on every platform', () => {
  const { parseOptions, hostsCommand } = require('../scripts/build-native.cjs');
  const { PLATFORMS } = require('../bin/platform.cjs');
  const grammars = ['typescript', 'tsx', 'javascript', 'python', 'go', 'rust', 'java', 'c', 'asm', 'css', 'scss', 'cpp', 'c-sharp', 'cuda', 'scala'];
  for (const platform of [null, ...Object.keys(PLATFORMS)]) {
    const build = (...flags) => hostsCommand(platform, parseOptions(['--release', ...flags]), 'target').args;
    assert.ok(build('--no-default-grammars').includes('--no-default-features'));
    assert.ok(!build('--no-default-grammars').includes('--features'));
    assert.ok(build('--all-grammars').includes('all-grammars'));
    for (const name of grammars) {
      const args = build('--no-default-grammars', '--grammar', name, '--grammar', name);
      assert.ok(args.includes('--no-default-features'));
      assert.equal(args[args.indexOf('--features') + 1], `tree-sitter-${name}`);
    }
    for (const selected of [[], ['cuda'], ['scala'], ['cuda', 'scala'], ['cpp', 'c-sharp']]) {
      const options = parseOptions(['--release', ...selected.flatMap(g => ['--grammar', g])]);
      const { args } = hostsCommand(platform, options, 'target');
      assert.equal(args.includes('--features'), selected.length > 0);
      if (selected.length) {
        assert.deepEqual(args[args.indexOf('--features') + 1].split(','), selected.map(g => `tree-sitter-${g}`));
      }
    }
  }
  assert.throws(() => parseOptions(['--release', '--grammar', 'unknown']), /unknown grammar/);
  assert.throws(() => parseOptions(['--grammar', 'cuda']), /--release/);
  assert.throws(() => parseOptions(['--no-default-grammars']), /--release/);
  assert.throws(() => parseOptions(['--release', '--all-grammars', '--grammar', 'rust']), /exclusive/);
  assert.throws(() => parseOptions(['--release', '--all-grammars', '--no-default-grammars']), /exclusive/);
});

test('every cargo-xwin job, build or check, holds one exclusive machine-wide lock', () => {
  const { PLATFORMS } = require('../bin/platform.cjs');
  const {
    crossToolLock,
    hostsCommand,
  } = require('../scripts/build-native.cjs');
  const kinds = new Set();
  for (const platform of [null, ...Object.keys(PLATFORMS)]) {
    for (const mode of [{ release: true }, { check: true }, {}]) {
      const command = hostsCommand(platform, mode, '/tmp/hosts');
      const lock = crossToolLock(command);
      const label = `${platform} ${JSON.stringify(mode)}: ${command.command} ${command.args[0]}`;
      // cargo-xwin rewrites its one shared cache (the clang-cl symlink) on every run.
      if (command.args[0] === 'xwin') {
        assert.equal(lock?.count, 1, label);
        kinds.add(lock.kind);
      } else {
        assert.equal(lock, null, label);
      }
    }
  }
  // Two Windows CPUs: at least one is a cross build on any host, and every xwin job shares the one lock.
  assert.equal(kinds.size, 1, [...kinds].join(', '));
});

test('orderTargetsForParallelism never queues two win32 targets back to back while others remain', () => {
  const { orderTargetsForParallelism } = require('../scripts/build-native.cjs');
  const { PLATFORMS } = require('../bin/platform.cjs');
  const targets = Object.keys(PLATFORMS);
  const ordered = orderTargetsForParallelism(targets);
  assert.deepEqual([...ordered].sort(), [...targets].sort());
  const isWin = target => target.startsWith('win32-');
  const others = targets.filter(target => !isWin(target)).length;
  const wins = targets.length - others;
  assert.ok(wins >= 2 && others >= wins - 1);
  for (let i = 1; i < ordered.length; i++) assert.ok(!(isWin(ordered[i]) && isWin(ordered[i - 1])), ordered.join());
  assert.deepEqual(orderTargetsForParallelism(['a', 'b']), ['a', 'b']);
});

test('a failed platform job never stops another: every platform reports, at most `jobs` at a time', async () => {
  const { runPlatformJobs } = require('../scripts/build-native.cjs');
  const { PLATFORMS } = require('../bin/platform.cjs');
  const platforms = Object.keys(PLATFORMS);
  const [failing, ...rest] = platforms;
  for (const jobs of [1, 2, platforms.length + 1]) {
    let active = 0;
    let peak = 0;
    const ran = [];
    let clock = 0;
    const results = await runPlatformJobs(
      platforms,
      jobs,
      async platform => {
        active++;
        peak = Math.max(peak, active);
        ran.push(platform);
        // Yield, so the other workers run while this job is in flight.
        await new Promise(resolve => setImmediate(resolve));
        clock += 1000;
        active--;
        if (platform === failing) {
          throw Object.assign(new Error(`[${platform}:check] cargo exited 101`), { firstError: 'error[E0425]: cannot find value `x` (src/a.rs:1:2)' });
        }
        if (platform === rest[0]) throw new Error(`[${platform}:check] could not start cargo-zigbuild`);
      },
      () => clock,
    );
    assert.deepEqual(ran.toSorted(), platforms.toSorted(), `jobs ${jobs}: every platform ran`);
    assert.ok(peak <= jobs, `jobs ${jobs}: peak ${peak}`);
    assert.deepEqual(results.map(result => result.platform), platforms, 'one result per platform, in the given order');
    assert.equal(results[0].error, 'error[E0425]: cannot find value `x` (src/a.rs:1:2)', 'the first error line, not the exit message');
    assert.equal(results[1].error, `[${rest[0]}:check] could not start cargo-zigbuild`, 'no error line: the message');
    assert.deepEqual(results.filter(result => result.ok).map(result => result.platform), rest.slice(1));
    for (const result of results) assert.ok(result.ms >= 0);
  }
});

test('the platform summary lists every platform once and exits 1 only when one failed', () => {
  const { platformSummary } = require('../scripts/build-native.cjs');
  const ok = { platform: 'linux-x64-gnu', ok: true, ms: 30_100 };
  const failed = { platform: 'win32-x64-msvc', ok: false, ms: 41_250, error: 'error[E0433]: failed to resolve (crates/x/src/y.rs:3:5)' };
  const mixed = platformSummary([failed, ok], 42_000);
  assert.equal(mixed.code, 1);
  const lines = mixed.text.split('\n');
  assert.match(lines[0], /^platform\s+result\s+seconds\s+first error$/);
  assert.match(lines[1], /^win32-x64-msvc\s+failed\s+41\.3\s+error\[E0433\]: failed to resolve \(crates\/x\/src\/y\.rs:3:5\)$/);
  assert.match(lines[2], /^linux-x64-gnu\s+ok\s+30\.1$/);
  assert.equal(lines.at(-1), 'build-native: 1 of 2 platform(s) failed in 42.0s');
  // The columns line up: every row's result starts where the header's does.
  assert.equal(new Set(lines.slice(0, 3).map(line => line.search(/(result|ok|failed)\b/))).size, 1);
  const green = platformSummary([ok], 30_100);
  assert.equal(green.code, 0);
  assert.equal(green.text.split('\n').at(-1), 'build-native: 1 platform(s) ok in 30.1s');
});

test('the first error line is the first error diagnostic of the output, with the location under it', () => {
  const { firstErrorLine } = require('../scripts/build-native.cjs');
  assert.equal(
    firstErrorLine([
      'warning: unused import: `std::io`',
      '  --> crates/engine/src/a.rs:1:5',
      '\u001b[1merror[E0425]\u001b[0m: cannot find function `getuid` in crate `libc`',
      '  --> crates/engine/src/process.rs:12:5',
      'error: could not compile `octocode-engine` (lib) due to 1 previous error',
    ]),
    'error[E0425]: cannot find function `getuid` in crate `libc` (crates/engine/src/process.rs:12:5)',
  );
  assert.equal(firstErrorLine(['Error: Failed to find zig', '', 'Caused by:']), 'Error: Failed to find zig');
  assert.equal(firstErrorLine(['error: no such command: `xwin`']), 'error: no such command: `xwin`');
  assert.equal(firstErrorLine(['warning: x', 'Finished `dev` profile']), null);
});

test('a cross job names what it lacks and how to install it before it takes a build slot', () => {
  const { missingTools, hostsCommand } = require('../scripts/build-native.cjs');
  const { PLATFORMS } = require('../bin/platform.cjs');
  const options = { check: true };
  const installedTriples = Object.values(PLATFORMS).map(({ triple }) => triple).join('\n');
  const probeWith = (absent, triples = installedTriples) => (command, args) => {
    const call = [command, ...args].join(' ');
    if (call === 'rustup target list --installed') return { ok: true, stdout: `${triples}\n` };
    return { ok: !absent.some(prefix => call.startsWith(prefix)), stdout: '' };
  };
  for (const platform of Object.keys(PLATFORMS)) {
    const { command, args } = hostsCommand(platform, options, '/tmp/t');
    const missing = missingTools(platform, options, probeWith(['cargo-zigbuild', 'cargo xwin']));
    if (command === 'cargo-zigbuild') assert.deepEqual(missing, ['cargo-zigbuild is missing: cargo install --locked cargo-zigbuild'], platform);
    else if (args[0] === 'xwin') assert.deepEqual(missing, ['cargo-xwin is missing: cargo install --locked cargo-xwin'], platform);
    else assert.deepEqual(missing, [], platform);
    if (command === 'cargo-zigbuild') {
      // zig is probed through cargo-zigbuild, so it is named only once cargo-zigbuild answers.
      assert.match(missingTools(platform, options, probeWith(['cargo-zigbuild zig']))[0], /^zig is missing: .*ziglang/);
    }
    const { triple } = PLATFORMS[platform];
    assert.deepEqual(missingTools(platform, options, probeWith(['cargo-zigbuild', 'cargo xwin'], 'other-triple')).at(-1), `Rust target ${triple} is missing: rustup target add ${triple}`);
    // Without rustup, Cargo's own error names a missing target.
    const noRustup = (tool, toolArgs) => (tool === 'rustup' ? { ok: false, stdout: '' } : probeWith([])(tool, toolArgs));
    assert.deepEqual(missingTools(platform, options, noRustup), [], platform);
  }
});

test('only a staged release --all build drops its platform build dir; target/ itself never', () => {
  const { buildDirToDrop, targetDir } = require('../scripts/build-native.cjs');
  const all = { all: true, release: true, check: false };
  assert.equal(
    buildDirToDrop('linux-x64-musl', true, all),
    targetDir('linux-x64-musl')
  );
  assert.equal(buildDirToDrop('darwin-arm64', false, all), null);
  for (const options of [
    { ...all, all: false },
    { ...all, release: false },
    { ...all, release: false, check: true },
  ]) {
    assert.equal(
      buildDirToDrop('linux-x64-musl', true, options),
      null,
      JSON.stringify(options)
    );
  }
});

test('release builds remap build paths and pin the macOS floor; dev and check builds add nothing', () => {
  const os = require('os');
  const { PLATFORMS } = require('../bin/platform.cjs');
  const { MACOS_FLOOR, hostsCommand } = require('../scripts/build-native.cjs');
  for (const [platform, target] of Object.entries(PLATFORMS)) {
    const { args, env } = hostsCommand(
      platform,
      { release: true },
      '/tmp/hosts'
    );
    const config = args[args.indexOf('--config') + 1];
    assert.ok(config.startsWith(`target.${target.triple}.rustflags=`), config);
    const flags = JSON.parse(config.slice(config.indexOf('=') + 1));
    assert.ok(
      flags.some(flag =>
        flag.startsWith(`--remap-path-prefix=${os.homedir()}=`)
      ),
      platform
    );
    assert.equal(
      env.MACOSX_DEPLOYMENT_TARGET,
      target.os === 'darwin' ? MACOS_FLOOR : undefined,
      platform
    );
    if (args[0] === 'xwin') {
      // Setting TARGET_CFLAGS replaces xwin's SDK include paths.
      assert.equal(env.TARGET_CFLAGS, undefined);
      assert.equal(env.TARGET_CXXFLAGS, undefined);
      for (const flag of flags) {
        const map = flag.replace('--remap-path-prefix=', '/clang:-ffile-prefix-map=');
        assert.ok(env.CL?.includes(map), `${platform} CL missing ${map}`);
      }
    } else {
      assert.equal(env.CL, undefined, platform);
    }
    assert.equal(
      env.CFLAGS?.includes(`-ffile-prefix-map=${os.homedir()}=`) ?? false,
      target.os !== 'win32',
      platform
    );
    assert.equal(
      env.CFLAGS?.includes('-fno-unwind-tables -fno-asynchronous-unwind-tables') ?? false,
      target.os !== 'win32',
      platform
    );
    for (const mode of [{}, { check: true }]) {
      const plain = hostsCommand(platform, mode, '/tmp/hosts');
      assert.ok(!plain.args.includes('--config'), platform);
      assert.deepEqual(plain.env, {}, platform);
    }
  }
});

test('host and platform builds never share a target dir', () => {
  const { PLATFORMS } = require('../bin/platform.cjs');
  const { targetDir } = require('../scripts/build-native.cjs');
  const dirs = [
    targetDir(null),
    ...Object.keys(PLATFORMS).map(platform => targetDir(platform)),
  ];
  assert.equal(new Set(dirs).size, dirs.length);
});

test('stageFile replaces the destination inode instead of overwriting it', t => {
  const { stageFile } = require('../scripts/stage-binary.cjs');
  const root = mkdtempSync(join(tmpdir(), 'octocode-stage-'));
  t.after(() => rmSync(root, { recursive: true, force: true }));
  writeFileSync(join(root, 'source'), 'new');
  writeFileSync(join(root, 'destination'), 'old');
  const before = statSync(join(root, 'destination')).ino;
  stageFile(join(root, 'source'), join(root, 'destination'), {
    executable: true,
  });
  assert.equal(readFileSync(join(root, 'destination'), 'utf8'), 'new');
  assert.notEqual(statSync(join(root, 'destination')).ino, before);
  assert.deepEqual(readdirSync(root).sort(), ['destination', 'source']);
});

test('stageFile keeps unchanged bytes on their existing inode', t => {
  const { stageFile } = require('../scripts/stage-binary.cjs');
  const root = mkdtempSync(join(tmpdir(), 'octocode-stage-'));
  t.after(() => rmSync(root, { recursive: true, force: true }));
  const source = join(root, 'source');
  const destination = join(root, 'destination');
  const original = Buffer.alloc(128 * 1024 + 3, 65);
  writeFileSync(source, original);
  stageFile(source, destination, { executable: true });
  const first = statSync(destination);
  stageFile(source, destination, { executable: true });
  assert.equal(statSync(destination).ino, first.ino);
  assert.equal(statSync(destination).mtimeMs, first.mtimeMs);
  const changed = Buffer.from(original);
  changed[64 * 1024 + 1] = 66;
  writeFileSync(source, changed);
  stageFile(source, destination, { executable: true });
  assert.notEqual(statSync(destination).ino, first.ino);
  assert.deepEqual(readFileSync(destination), changed);
  assert.deepEqual(readdirSync(root).sort(), ['destination', 'source']);
});

test(
  'host staging rejects a stale contract before replacing the destination',
  { skip: process.platform === 'win32' },
  t => {
    const { stageBinary } = require('../scripts/build-native.cjs');
    const {
      NATIVE_BINARY,
      executableName,
      getPlatformSuffix,
    } = require('../bin/platform.cjs');
    const { fingerprint: contractFingerprint } = json(
      join(
        __dirname,
        '..',
        '..',
        'octocode-config',
        'contract',
        'tool-contract.json'
      )
    );
    const platform = getPlatformSuffix();
    const root = mkdtempSync(join(tmpdir(), 'octocode-contract-stage-'));
    t.after(() => rmSync(root, { recursive: true, force: true }));
    const target = join(root, 'target');
    const packageDir = join(root, 'package');
    const file = executableName(process.platform);
    const candidate = join(target, 'debug', file);
    const destination = join(packageDir, file);
    mkdirSync(join(target, 'debug'), { recursive: true });
    mkdirSync(packageDir);
    const version = '1.2.3';
    writeFileSync(
      join(packageDir, 'package.json'),
      JSON.stringify({ version })
    );
    writeFileSync(destination, 'previous binary');
    const first = statSync(destination);
    const fingerprint = contractFingerprint.slice(0, 8);
    const stale = (fingerprint[0] === '0' ? '1' : '0') + fingerprint.slice(1);
    const report = suffix =>
      writeFileSync(
        candidate,
        `#!/usr/bin/env node\nif (process.argv[2] === '--version') console.log(${JSON.stringify(`${NATIVE_BINARY} ${version}${suffix}`)});\n`,
        { mode: 0o755 }
      );

    for (const suffix of [`+${stale}`, '']) {
      report(suffix);
      assert.throws(
        () => stageBinary(platform, false, false, target, packageDir),
        error => {
          assert.match(error.message, /contract fingerprint mismatch/i);
          assert.ok(
            error.message.includes(`${NATIVE_BINARY} ${version}${suffix}`)
          );
          assert.ok(
            error.message.includes(`${NATIVE_BINARY} ${version}+${fingerprint}`)
          );
          return true;
        }
      );
      assert.equal(readFileSync(destination, 'utf8'), 'previous binary');
      assert.equal(statSync(destination).ino, first.ino);
      assert.deepEqual(
        readdirSync(packageDir).sort(),
        [file, 'package.json'].sort()
      );
    }

    report(`+${fingerprint}`);
    assert.deepEqual(stageBinary(platform, false, false, target, packageDir), [
      destination,
    ]);
    assert.deepEqual(readFileSync(destination), readFileSync(candidate));
  }
);

test('foreign staging copies the target artifact without trying to run it', t => {
  const { stageBinary } = require('../scripts/build-native.cjs');
  const {
    PLATFORMS,
    executableName,
    getPlatformSuffix,
  } = require('../bin/platform.cjs');
  const platform = Object.keys(PLATFORMS).find(
    name => name !== getPlatformSuffix()
  );
  const { triple, os } = PLATFORMS[platform];
  const root = mkdtempSync(join(tmpdir(), 'octocode-foreign-stage-'));
  t.after(() => rmSync(root, { recursive: true, force: true }));
  const built = join(root, triple, 'release');
  const packageDir = join(root, 'package');
  const file = executableName(os);
  mkdirSync(built, { recursive: true });
  writeFileSync(join(built, file), 'foreign binary fixture');

  const destination = join(packageDir, file);
  assert.deepEqual(stageBinary(platform, true, true, root, packageDir), [
    destination,
  ]);
  assert.equal(readFileSync(destination, 'utf8'), 'foreign binary fixture');
});

test('a dev build that replaces a staged release binary warns, and one over a dev build stays quiet', t => {
  const { stageBinary } = require('../scripts/build-native.cjs');
  const { DEBUG_BUILD_MARKER } = require('../scripts/stage-binary.cjs');
  const {
    PLATFORMS,
    executableName,
    getPlatformSuffix,
  } = require('../bin/platform.cjs');
  const platform = Object.keys(PLATFORMS).find(
    name => name !== getPlatformSuffix()
  );
  const { triple, os } = PLATFORMS[platform];
  const root = mkdtempSync(join(tmpdir(), 'octocode-dev-over-release-'));
  t.after(() => rmSync(root, { recursive: true, force: true }));
  const file = executableName(os);
  const packageDir = join(root, 'package');
  const destination = join(packageDir, file);
  mkdirSync(join(root, triple, 'debug'), { recursive: true });
  mkdirSync(packageDir);
  writeFileSync(
    join(root, triple, 'debug', file),
    `debug build ${DEBUG_BUILD_MARKER}`
  );
  writeFileSync(destination, 'release build');
  const warn = t.mock.method(console, 'warn', () => {});

  stageBinary(platform, true, false, root, packageDir);
  assert.equal(warn.mock.callCount(), 1);
  assert.ok(warn.mock.calls[0].arguments.join(' ').includes(destination));
  assert.match(warn.mock.calls[0].arguments.join(' '), /release binary/);
  assert.equal(
    readFileSync(destination, 'utf8'),
    `debug build ${DEBUG_BUILD_MARKER}`
  );

  stageBinary(platform, true, false, root, packageDir);
  assert.equal(warn.mock.callCount(), 1);
});

test(
  'verifyBinaryRuns requires the staged binary to report the package version',
  { skip: process.platform === 'win32' },
  t => {
    const { verifyBinaryRuns } = require('../scripts/stage-binary.cjs');
    const root = mkdtempSync(join(tmpdir(), 'octocode-smoke-'));
    t.after(() => rmSync(root, { recursive: true, force: true }));
    const bin = join(root, 'octocode-mcp');
    writeFileSync(bin, '#!/bin/sh\necho "octocode-mcp 1.2.3"\n', {
      mode: 0o755,
    });
    verifyBinaryRuns(bin, '1.2.3');
    assert.throws(
      () => verifyBinaryRuns(bin, '1.3.0'),
      /reports 'octocode-mcp 1\.2\.3', expected 'octocode-mcp 1\.3\.0'/
    );
  }
);

test(
  'verifyBinaryRuns accepts the contract fingerprint suffix and rejects other suffixes',
  { skip: process.platform === 'win32' },
  t => {
    const { verifyBinaryRuns } = require('../scripts/stage-binary.cjs');
    const root = mkdtempSync(join(tmpdir(), 'octocode-smoke-'));
    t.after(() => rmSync(root, { recursive: true, force: true }));
    const reporting = (name, output) => {
      const bin = join(root, name);
      writeFileSync(bin, `#!/bin/sh\necho "${output}"\n`, { mode: 0o755 });
      return bin;
    };
    verifyBinaryRuns(
      reporting('fingerprint', 'octocode-mcp 1.2.3+01a553b7'),
      '1.2.3'
    );
    assert.throws(
      () =>
        verifyBinaryRuns(
          reporting('wrong', 'octocode-mcp 1.3.0+01a553b7'),
          '1.2.3'
        ),
      /expected 'octocode-mcp 1\.2\.3'/
    );
    assert.throws(
      () =>
        verifyBinaryRuns(
          reporting('suffix', 'octocode-mcp 1.2.3+nothex'),
          '1.2.3'
        ),
      /expected 'octocode-mcp 1\.2\.3'/
    );
    // Another program name is not this binary, whatever version it reports.
    assert.throws(
      () =>
        verifyBinaryRuns(
          reporting('other', 'octocode 1.2.3+01a553b7'),
          '1.2.3'
        ),
      /expected 'octocode-mcp 1\.2\.3'/
    );
  }
);

test('runForwardingSignals passes exit codes through and maps signal deaths to 128+N', async () => {
  const { runForwardingSignals } = require('../bin/launch-native.cjs');
  assert.equal(
    await runForwardingSignals(process.execPath, ['-e', 'process.exit(7)']),
    7
  );
  assert.equal(
    await runForwardingSignals(process.execPath, [
      '-e',
      "process.kill(process.pid, 'SIGTERM')",
    ]),
    128 + require('node:os').constants.signals.SIGTERM
  );
  await assert.rejects(
    runForwardingSignals(join(tmpdir(), 'octocode-no-such-binary'), [])
  );
});

test('takeSignals owns the forwarded signals until restore', () => {
  const { takeSignals } = require('../bin/launch-native.cjs');
  const previous = () => {};
  process.on('SIGHUP', previous);
  const handler = () => {};
  const restore = takeSignals(handler);
  assert.deepEqual(process.listeners('SIGHUP'), [handler]);
  restore();
  restore();
  assert.deepEqual(process.listeners('SIGHUP'), [previous]);
  process.removeListener('SIGHUP', previous);
});

test('takeSignals preserves .once listeners and handles concurrent out-of-order restores', () => {
  const { takeSignals } = require('../bin/launch-native.cjs');
  let onceCalls = 0;
  const onceFn = () => {
    onceCalls += 1;
  };
  process.once('SIGHUP', onceFn);
  const handlerA = () => {};
  const handlerB = () => {};
  const restoreA = takeSignals(handlerA);
  const restoreB = takeSignals(handlerB);
  assert.deepEqual(process.listeners('SIGHUP'), [handlerA, handlerB]);
  // Out-of-order restore: A finishes before B without restoring originals or stripping B.
  restoreA();
  assert.deepEqual(process.listeners('SIGHUP'), [handlerB]);
  restoreB();
  assert.deepEqual(process.listeners('SIGHUP'), [onceFn]);
  // Verify .once semantics survived restore: emitting twice fires onceFn only once.
  process.emit('SIGHUP', 'SIGHUP');
  process.emit('SIGHUP', 'SIGHUP');
  assert.equal(onceCalls, 1);
  assert.deepEqual(process.listeners('SIGHUP'), []);
});

test('concurrent runForwardingSignals calls restore cleanly without leaking handlers', async () => {
  const { runForwardingSignals } = require('../bin/launch-native.cjs');
  const previous = () => {};
  process.on('SIGHUP', previous);
  try {
    const [a, b] = await Promise.all([
      runForwardingSignals(process.execPath, [
        '-e',
        'setTimeout(() => process.exit(2), 40)',
      ]),
      runForwardingSignals(process.execPath, [
        '-e',
        'setTimeout(() => process.exit(3), 10)',
      ]),
    ]);
    assert.deepEqual([a, b], [2, 3]);
    assert.deepEqual(process.listeners('SIGHUP'), [previous]);
  } finally {
    process.removeListener('SIGHUP', previous);
  }
});

test('each platform package ships exactly the staged binary', () => {
  const { PLATFORMS, executableName } = require('../bin/platform.cjs');
  for (const [platform, { os }] of Object.entries(PLATFORMS)) {
    const files = json(
      join(__dirname, '..', 'npm', platform, 'package.json')
    ).files;
    assert.deepEqual(
      [...files].sort(),
      [executableName(os), 'README.md'].sort(),
      platform
    );
  }
});

// A skill root cargo does not watch leaves the old skill embedded in an incremental build.
test('the skill generator tells cargo to watch every root it embeds', async t => {
  const { PACKAGE_SKILLS } =
    await import('../../octocode-mcp/scripts/stage-skills.mjs');
  const repository = join(__dirname, '..', '..', '..');
  const output = mkdtempSync(join(tmpdir(), 'embed-skills-'));
  t.after(() => rmSync(output, { recursive: true, force: true }));
  const run = require('node:child_process').spawnSync(
    process.execPath,
    [join(__dirname, '..', 'scripts', 'embed-skills.mjs'), output],
    { encoding: 'utf8' }
  );
  assert.equal(run.status, 0, run.stderr);
  const watched = run.stdout
    .split('\n')
    .filter(line => line.startsWith('cargo::rerun-if-changed='))
    .map(line => line.slice('cargo::rerun-if-changed='.length));
  for (const root of ['skills', ...PACKAGE_SKILLS])
    assert.ok(
      watched.includes(join(repository, root)),
      `${root} is not watched`
    );
});
