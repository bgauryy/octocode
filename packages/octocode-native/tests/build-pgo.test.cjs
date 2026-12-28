'use strict';

const assert = require('node:assert/strict');
const { test } = require('node:test');
const { existsSync, mkdirSync, rmSync, writeFileSync } = require('node:fs');
const { join, resolve } = require('node:path');
const build = require('../scripts/build-native.cjs');
const { PLATFORMS, getPlatformSuffix } = require('../bin/platform.cjs');

const REPO = resolve(__dirname, '..', '..', '..');
const SCRATCH = join(REPO, '.octocode', 'tmp', 'b165-tests');
const host = getPlatformSuffix();

const fresh = name => {
  const dir = join(SCRATCH, name);
  rmSync(dir, { recursive: true, force: true });
  mkdirSync(dir, { recursive: true });
  return dir;
};

test.after(() => rmSync(SCRATCH, { recursive: true, force: true }));

test('parseOptions: --pgo, --pgo-use (both spellings) and --lto-fat imply release', () => {
  assert.equal(build.parseOptions(['--pgo']).release, true);
  assert.equal(build.parseOptions(['--pgo']).pgo, true);
  assert.equal(build.parseOptions(['--lto-fat']).ltoFat, true);
  assert.equal(build.parseOptions(['--lto-fat']).release, true);
  for (const argv of [['--pgo-use=a.profdata'], ['--pgo-use', 'a.profdata']]) {
    const options = build.parseOptions(argv);
    assert.equal(options.pgoUse, resolve('a.profdata'));
    assert.equal(options.release, true);
    assert.equal(options.pgo, false);
  }
  const plain = build.parseOptions([]);
  assert.deepEqual([plain.release, plain.pgo, plain.pgoUse, plain.ltoFat], [false, false, null, false]);
});

test('parseOptions refuses PGO and LTO with --debug or --check, and exclusive combinations', () => {
  for (const argv of [
    ['--pgo', '--debug'],
    ['--pgo-use=x', '--debug'],
    ['--lto-fat', '--debug'],
    ['--pgo', '--check'],
    ['--pgo', '--pgo-use=x'],
    ['--debug', '--release'],
    ['--all', '--target', host],
    ['--jobs', '0'],
    ['--target', 'nope'],
  ]) {
    assert.throws(() => build.parseOptions(argv), build.UsageError, argv.join(' '));
  }
  assert.throws(() => build.parseOptions(['--pgo', '--debug']), /--debug/);
});

test('hostsCommand: --lto-fat is a Cargo --config override on release builds only', () => {
  const release = build.hostsCommand(null, { release: true, ltoFat: true }, '/t').args;
  assert.ok(release.includes('profile.release.lto="fat"'));
  assert.ok(!build.hostsCommand(null, { release: true }, '/t').args.some(a => a.includes('lto')));
  assert.ok(!build.hostsCommand(null, { ltoFat: true }, '/t').args.some(a => a.includes('lto')));
});

test('hostsCommand: extra rustflags join the path remaps in the target config', () => {
  const { args } = build.hostsCommand(null, { release: true, rustflags: build.pgoUseFlags('/p/m.profdata') }, '/t');
  const config = args.find(a => a.includes('.rustflags='));
  const flags = JSON.parse(config.slice(config.indexOf('=') + 1));
  assert.ok(flags.some(f => f.startsWith('--remap-path-prefix=')));
  assert.ok(flags.includes('-Cprofile-use=/p/m.profdata'));
  assert.ok(flags.includes('-Cllvm-args=-pgo-warn-missing-function'));
});

test('composePgoRustflags keeps what the caller set, in the variable Cargo reads', () => {
  const flags = build.pgoGenerateFlags('/raw');
  const vpFlag = '-Cllvm-args=-vp-counters-per-site=4';
  assert.deepEqual(build.composePgoRustflags({}, flags), { env: {}, configFlags: flags });
  const encoded = build.composePgoRustflags({ CARGO_ENCODED_RUSTFLAGS: '-Dwarnings\x1f-Ctarget-cpu=native' }, flags);
  assert.equal(encoded.env.CARGO_ENCODED_RUSTFLAGS, ['-Dwarnings', '-Ctarget-cpu=native', '-Cprofile-generate=/raw', vpFlag].join('\x1f'));
  assert.deepEqual(encoded.configFlags, []);
  const plain = build.composePgoRustflags({ RUSTFLAGS: '-D warnings  -Clink-arg=-s' }, flags);
  assert.equal(plain.env.CARGO_ENCODED_RUSTFLAGS, ['-D', 'warnings', '-Clink-arg=-s', '-Cprofile-generate=/raw', vpFlag].join('\x1f'));
  // A path with a space survives: it is one encoded flag.
  const spaced = build.composePgoRustflags({}, build.pgoGenerateFlags('/a b/raw'));
  assert.deepEqual(spaced.configFlags, ['-Cprofile-generate=/a b/raw', vpFlag]);
  // Encoded flags win over plain, as in Cargo.
  assert.ok(build.composePgoRustflags({ CARGO_ENCODED_RUSTFLAGS: 'x', RUSTFLAGS: 'y' }, flags).env.CARGO_ENCODED_RUSTFLAGS.startsWith('x\x1f'));
});

test('resolveLlvmProfdata prefers LLVM_PROFDATA, rustup, PATH, then xcrun, and names the install otherwise', () => {
  const calls = [];
  const run = answers => (command, args) => {
    calls.push([command, ...args].join(' '));
    return answers[[command, ...args].join(' ')] ?? { ok: false, stdout: '' };
  };
  const libdir = { 'rustc --print target-libdir': { ok: true, stdout: '/sys/lib/rustlib/x/lib\n' } };
  const rustupBin = join('/sys/lib/rustlib/x/lib', '..', 'bin', 'llvm-profdata');

  assert.equal(build.resolveLlvmProfdata({ env: { LLVM_PROFDATA: '/env/lp' }, exists: () => true, run: run({}) }), '/env/lp');
  assert.equal(calls.length, 0, 'the env var needs no probe');
  assert.throws(() => build.resolveLlvmProfdata({ env: { LLVM_PROFDATA: '/gone' }, exists: () => false, run: run({}) }), /missing file: \/gone/);

  assert.equal(build.resolveLlvmProfdata({ env: {}, platform: 'linux', exists: p => p === rustupBin, run: run(libdir) }), rustupBin);
  const exe = join('/sys/lib/rustlib/x/lib', '..', 'bin', 'llvm-profdata.exe');
  assert.equal(build.resolveLlvmProfdata({ env: {}, platform: 'win32', exists: p => p === exe, run: run(libdir) }), exe);

  const onPath = run({ 'llvm-profdata --version': { ok: true, stdout: 'LLVM' } });
  assert.equal(build.resolveLlvmProfdata({ env: {}, platform: 'linux', exists: () => false, run: onPath }), 'llvm-profdata');

  const xcrun = run({ 'xcrun --find llvm-profdata': { ok: true, stdout: '/xc/llvm-profdata\n' } });
  assert.equal(build.resolveLlvmProfdata({ env: {}, platform: 'darwin', exists: p => p === '/xc/llvm-profdata', run: xcrun }), '/xc/llvm-profdata');
  // xcrun is a macOS fallback only.
  assert.throws(() => build.resolveLlvmProfdata({ env: {}, platform: 'linux', exists: () => true, run: xcrun }), /rustup component add llvm-tools/);
  assert.throws(() => build.resolveLlvmProfdata({ env: {}, platform: 'darwin', exists: () => false, run: run({}) }), /rustup component add llvm-tools/);
});

test('pgoRefusal: --debug, --check and targets this host cannot run', () => {
  assert.equal(build.pgoRefusal(host, { release: true }), null);
  assert.match(build.pgoRefusal(host, { release: false }), /--debug/);
  assert.match(build.pgoRefusal(host, { release: true, check: true }), /--check/);
  const hostSpec = PLATFORMS[host];
  const foreign = Object.keys(PLATFORMS).find(p => PLATFORMS[p].os !== hostSpec.os || PLATFORMS[p].arch !== hostSpec.arch);
  assert.match(build.pgoRefusal(foreign, { release: true }), /cannot execute/);
});

test('pgoScratchDir lives under the repo .octocode/tmp, never the system temp dir', () => {
  const dir = build.pgoScratchDir('linux-x64-gnu', 42);
  assert.equal(dir, join(REPO, '.octocode', 'tmp', 'pgo-linux-x64-gnu-42'));
  assert.ok(dir.startsWith(join(REPO, '.octocode', 'tmp')));
});

test('the training workload covers schema, localSearch, structureSearch tree/symbols/match and localFetch', () => {
  const calls = build.pgoTrainingCalls();
  assert.deepEqual(calls.map(([tool]) => tool), ['schema', 'localSearch', 'structureSearch', 'localFetch']);
  const queries = tool => JSON.parse(calls.find(([name]) => name === tool)[1][0]).queries;
  assert.ok(queries('localSearch').some(q => q.rgCommand === "rg -c 'pub fn' packages/octocode-native/crates"));
  assert.deepEqual([...new Set(queries('structureSearch').map(q => q.operation))].sort(), ['match', 'symbols', 'tree']);
  // Every path it reads exists in the repo, so the run is deterministic.
  for (const q of [...queries('structureSearch'), ...queries('localFetch')]) {
    assert.ok(existsSync(join(REPO, q.path)), q.path);
  }
});

test('PGO training only exercises the selected parsers in a custom release', () => {
  for (const grammars of [[], ['typescript'], ['rust'], ['javascript'], ['javascript', 'rust']]) {
    const calls = build.pgoTrainingCalls({ noDefaultGrammars: true, grammars });
    const queries = tool => JSON.parse(calls.find(([name]) => name === tool)[1][0]).queries;
    const structure = queries('structureSearch');
    assert.ok(structure.some(q => q.operation === 'tree'));
    for (const parser of ['rust', 'javascript']) {
      assert.equal(structure.some(q => q.parser === parser), grammars.includes(parser));
      const extension = parser === 'rust' ? '.rs' : '.cjs';
      assert.equal(structure.some(q => q.operation === 'symbols' && q.path.endsWith(extension)), grammars.includes(parser));
    }
    assert.equal(queries('localFetch').some(q => q.block), grammars.includes('javascript'));
  }
});

test('runPgoTrainingWorkload runs every call from the repo root with isolated HOME and a profile target', () => {
  const scratch = fresh('workload');
  const profrawDir = join(scratch, 'profraw');
  const seen = [];
  const spawnFn = (bin, args, options) => {
    seen.push({ bin, args, options });
    return { status: 0 };
  };
  const ran = build.runPgoTrainingWorkload({ bin: '/x/octocode-mcp', scratch, profrawDir, spawnFn });
  assert.equal(ran, build.pgoTrainingCalls().length + 1);
  // CLI calls + 1 in-process MCP stdio batch + 1 auth logout stop call.
  assert.equal(seen.length, ran + 1);
  const mcpCall = seen[seen.length - 2];
  assert.deepEqual(mcpCall.args, ['mcp']);
  assert.equal(mcpCall.options.env.OCTOCODE_ENABLE_LOCAL, '1');
  assert.match(mcpCall.options.input, /"method":"tools\/call"/);
  assert.deepEqual(seen[seen.length - 1].args, ['auth', 'logout']);
  for (const { bin, options } of seen) {
    assert.equal(bin, '/x/octocode-mcp');
    assert.equal(options.cwd, REPO);
    assert.equal(options.env.HOME, join(scratch, 'home'));
    assert.ok(options.env.LLVM_PROFILE_FILE.startsWith(profrawDir));
    assert.ok(existsSync(options.env.HOME));
  }
  assert.throws(
    () => build.runPgoTrainingWorkload({ bin: '/x', scratch, profrawDir, spawnFn: () => ({ error: new Error('ENOENT') }) }),
    /could not start/,
  );
});

test('mergeProfiles hands every .profraw to llvm-profdata merge and fails clearly otherwise', () => {
  const dir = fresh('merge');
  assert.throws(() => build.mergeProfiles({ llvmProfdata: 'lp', profrawDir: dir, output: join(dir, 'o') }), /no \.profraw/);
  writeFileSync(join(dir, 'a.profraw'), '');
  writeFileSync(join(dir, 'b.profraw'), '');
  writeFileSync(join(dir, 'ignored.txt'), '');
  let seen;
  const count = build.mergeProfiles({
    llvmProfdata: 'lp',
    profrawDir: dir,
    output: join(dir, 'm.profdata'),
    spawnFn: (bin, args) => ((seen = [bin, args]), { status: 0 }),
  });
  assert.equal(count, 2);
  assert.deepEqual(seen[1].slice(0, 3), ['merge', '-o', join(dir, 'm.profdata')]);
  assert.deepEqual(seen[1].slice(3).sort(), [join(dir, 'a.profraw'), join(dir, 'b.profraw')]);
  assert.throws(
    () => build.mergeProfiles({ llvmProfdata: 'lp', profrawDir: dir, output: 'o', spawnFn: () => ({ status: 1, stderr: 'bad' }) }),
    /exited 1: bad/,
  );
});
