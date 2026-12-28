import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import fs from 'node:fs';
import { createRequire } from 'node:module';
import os from 'node:os';
import path from 'node:path';
import { test } from 'node:test';
import {
  currentHost,
  loadRefusal,
  otherOs,
  parseSums,
  platformTarball,
  smokeRelease,
  STEPS,
  sumProblems,
  warmServers,
} from '../scripts/smoke-release.mjs';

const { PLATFORMS, executableName, platformPackageName } = createRequire(
  import.meta.url
)('../bin/platform.cjs');

const host = currentHost();
const foreign = Object.keys(PLATFORMS).find(
  platform => PLATFORMS[platform].os !== host.os
);
// The fake binary is a Node script with a shebang: a POSIX host of a published platform runs it.
const skip =
  host.os === 'win32' || !host.suffix
    ? 'needs a POSIX host that is a published platform'
    : false;

const stem = platform =>
  platformPackageName(platform).replace(/^@/, '').replace('/', '-');

const standard = ['typescript', 'typescriptreact', 'javascript', 'python', 'go', 'rust', 'java', 'c', 'asm'];
const components = {
  languageId: null,
  extensions: ['vue', 'svelte'],
  graphFacts: true,
  structuralSearch: false,
  syntaxTree: false,
};
const inventory = languages => [
  ...languages.map(languageId => ({ languageId, structuralSearch: true, syntaxTree: true })),
  components,
];

/** A stand-in for the native binary: the smoke steps, plus the warm server a CLI call leaves. */
const fakeBinary = (version, failStep) => `#!/usr/bin/env node
const { spawn } = require('node:child_process');
const fs = require('node:fs');
const path = require('node:path');
const [command, ...rest] = process.argv.slice(2);
if (command === ${JSON.stringify(failStep ?? null)}) {
  console.error(command + ': boom');
  process.exit(1);
}
switch (command) {
  case '--version':
    console.log('octocode-mcp ${version}+0123abcd');
    break;
  case 'schema':
    console.log(JSON.stringify({ tools: [{ name: 'localSearch' }], grammarCapabilities: ${JSON.stringify(inventory(standard))} }));
    break;
  case 'config':
    console.log(JSON.stringify({ home: path.join(process.env.HOME, '.octocode') }));
    break;
  case 'localFetch': {
    const { queries } = JSON.parse(rest[0]);
    const results = queries.map(({ path, view }, index) => ({
      index, data: { minified: view === 'compact', content: fs.readFileSync(path, 'utf8').split('*/').at(-1) }
    }));
    console.log(JSON.stringify({ results }));
    break;
  }
  case 'localSearch': {
    spawn(process.execPath, [__filename, 'serve', '--socket', path.join(process.env.TMPDIR, 's.sock')], {
      detached: true,
      stdio: 'ignore',
    }).unref();
    const marker = JSON.parse(rest[0]).queries[0].rgCommand.split(' ').at(-2);
    for (const name of fs.readdirSync('.'))
      fs.readFileSync(name, 'utf8').split('\\n').forEach((line, index) => {
        if (line.includes(marker)) console.log(name + ':' + (index + 1) + ':' + line);
      });
    break;
  }
  case 'serve':
    setInterval(() => {}, 1000);
    break;
  default:
    process.exit(2);
}
`;

/** A release dir of fake platform tarballs (plus a launcher tarball) with its SHA256SUMS. */
function fakeRelease(t, platforms, { failStep, version = '9.8.7' } = {}) {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), 'smoke-release-'));
  t.after(() => fs.rmSync(root, { recursive: true, force: true }));
  const packages = path.join(root, 'packages');
  fs.mkdirSync(packages);
  for (const platform of platforms) {
    const src = path.join(root, 'src', platform, 'package');
    fs.mkdirSync(src, { recursive: true });
    fs.writeFileSync(
      path.join(src, 'package.json'),
      JSON.stringify({ name: platformPackageName(platform), version })
    );
    fs.writeFileSync(
      path.join(src, executableName(PLATFORMS[platform].os)),
      fakeBinary(version, failStep),
      { mode: 0o755 }
    );
    execFileSync('tar', [
      '-czf',
      path.join(packages, `${stem(platform)}-${version}.tgz`),
      '-C',
      path.dirname(src),
      'package',
    ]);
  }
  fs.writeFileSync(
    path.join(packages, `octocodeai-octocode-mcp-${version}.tgz`),
    'launcher'
  );
  writeSums(packages);
  return { packages, scratchRoot: path.join(root, 'scratch') };
}

function writeSums(packages) {
  const lines = fs
    .readdirSync(packages)
    .filter(name => name.endsWith('.tgz'))
    .map(
      name =>
        `${createHash('sha256')
          .update(fs.readFileSync(path.join(packages, name)))
          .digest('hex')}  ${name}`
    );
  fs.writeFileSync(path.join(packages, 'SHA256SUMS'), `${lines.join('\n')}\n`);
}

const quiet = () => {};

test('SHA256SUMS: a changed, missing or unlisted tarball stops the run before anything is unpacked', async t => {
  const { packages, scratchRoot } = fakeRelease(t, [foreign]);
  assert.deepEqual(sumProblems(packages), []);
  const platformFile = `${stem(foreign)}-9.8.7.tgz`;
  fs.appendFileSync(path.join(packages, platformFile), 'x');
  fs.writeFileSync(path.join(packages, 'extra-1.0.0.tgz'), 'extra');
  fs.rmSync(path.join(packages, 'octocodeai-octocode-mcp-9.8.7.tgz'));
  assert.deepEqual(sumProblems(packages).toSorted(), [
    'extra-1.0.0.tgz is not in SHA256SUMS',
    'octocodeai-octocode-mcp-9.8.7.tgz is listed but missing',
    `${platformFile} does not match its SHA256SUMS hash`,
  ]);
  const result = await smokeRelease({
    packages,
    scratchRoot,
    platforms: [foreign],
    log: quiet,
  });
  assert.equal(result.code, 1);
  assert.deepEqual(result.rows, []);
  assert.ok(!fs.existsSync(scratchRoot), 'nothing was unpacked');
});

test(
  'the host binary passes all smoke steps, another OS is not runnable, and no process or scratch stays',
  { skip },
  async t => {
    const { packages, scratchRoot } = fakeRelease(t, [host.suffix, foreign]);
    const lines = [];
    const result = await smokeRelease({
      packages,
      scratchRoot,
      platforms: [host.suffix, foreign],
      log: line => lines.push(line),
    });
    assert.equal(result.code, 0, lines.join('\n'));
    const [own, other] = result.rows;
    assert.equal(own.result, 'pass');
    assert.deepEqual(
      Object.keys(own.steps),
      STEPS.map(step => step.name)
    );
    assert.ok(Object.values(own.steps).every(state => state === 'pass'));
    assert.ok(
      own.notes.includes('stopped 1 warm server(s) by PID'),
      own.notes.join('; ')
    );
    assert.equal(other.result, 'not runnable');
    assert.deepEqual(other.steps, {});
    assert.match(other.notes[0], /^not runnable here: .*binary; this host is /);
    // One table row per platform, under one header.
    const table = lines.at(-1).split('\n');
    assert.equal(table.length, 3);
    assert.match(
      table[0],
      /^platform\s+result\s+--version\s+schema\s+config --json\s+localSearch\s+compact\s+note$/
    );
    assert.deepEqual(
      warmServers(scratchRoot),
      [],
      'every warm server was stopped'
    );
    assert.ok(!fs.existsSync(scratchRoot), 'the scratch dir is removed');
  }
);

test(
  'a failed step fails its platform and the run; the other steps still run',
  { skip },
  async t => {
    const { packages, scratchRoot } = fakeRelease(t, [host.suffix], {
      failStep: 'schema',
    });
    const result = await smokeRelease({
      packages,
      scratchRoot,
      platforms: [host.suffix],
      log: quiet,
    });
    assert.equal(result.code, 1);
    const [row] = result.rows;
    assert.equal(row.result, 'FAIL');
    assert.equal(row.steps.schema, 'FAIL');
    assert.deepEqual(
      STEPS.map(step => step.name).filter(name => row.steps[name] === 'pass'),
      STEPS.map(step => step.name).filter(name => name !== 'schema')
    );
    assert.ok(row.notes.includes('schema: exit 1: schema: boom'), row.notes);
  }
);

test('a platform without its tarball fails the run; one not runnable here never does', async t => {
  const { packages, scratchRoot } = fakeRelease(t, [foreign]);
  const missing = Object.keys(PLATFORMS).find(platform => platform !== foreign);
  const result = await smokeRelease({
    packages,
    scratchRoot,
    platforms: [foreign, missing],
    log: quiet,
  });
  assert.equal(result.code, 1);
  assert.deepEqual(
    result.rows.map(row => row.result),
    ['not runnable', 'FAIL']
  );
  assert.match(
    result.rows[1].notes[0],
    new RegExp(`no ${platformPackageName(missing)} tarball`)
  );
  const alone = await smokeRelease({
    packages,
    scratchRoot,
    platforms: [foreign],
    log: quiet,
  });
  assert.equal(alone.code, 0);
});

test('the OS refusing to load a binary is why it is not runnable; any other start error is a failure', () => {
  const mac = {
    suffix: 'darwin-arm64',
    os: 'darwin',
    arch: 'arm64',
    libc: null,
  };
  assert.match(
    loadRefusal(
      { errno: -86, code: 'Unknown system error -86' },
      'darwin-x64',
      mac
    ),
    /^EBADARCH: .*Rosetta 2 is not installed \(softwareupdate --install-rosetta\)$/
  );
  assert.match(
    loadRefusal({ code: 'ENOEXEC', errno: -8 }, 'linux-arm64-gnu', {
      suffix: 'linux-x64-gnu',
      os: 'linux',
      arch: 'x64',
      libc: 'gnu',
    }),
    /^ENOEXEC: this host cannot load a Linux ARM64 \(glibc\) binary$/
  );
  const alpine = {
    suffix: 'linux-x64-musl',
    os: 'linux',
    arch: 'x64',
    libc: 'musl',
  };
  assert.match(
    loadRefusal({ code: 'ENOENT' }, 'linux-x64-gnu', alpine),
    /no gnu program loader/
  );
  // A binary that started, or failed for another reason (a lost exec bit), is judged by its steps.
  assert.equal(loadRefusal(undefined, 'linux-x64-gnu', alpine), null);
  assert.equal(loadRefusal({ code: 'EACCES' }, 'linux-x64-gnu', alpine), null);
  assert.equal(otherOs('darwin-x64', mac), null, 'same OS: try it');
  assert.match(
    otherOs('win32-x64-msvc', mac),
    /^Windows x64 \(MSVC\) binary; this host is macOS/
  );
});

test('release smoke rejects custom parser builds and missing standard optional dependencies', () => {
  const schema = STEPS.find(step => step.name === 'schema');
  const checkRows = grammarCapabilities => schema.check({
    stdout: JSON.stringify({
      tools: [{ name: 'localSearch' }],
      grammarCapabilities,
    }),
  });
  const check = languages => checkRows(inventory(languages));
  assert.equal(check(standard), null);
  const parsers = inventory(standard).slice(0, -1);
  assert.match(checkRows(parsers), /graph/);
  assert.match(checkRows([...parsers, components, components]), /graph/);
  for (const change of [
    { extensions: ['sql'] }, { extensions: ['vue', 'vue'] },
    { graphFacts: false }, { structuralSearch: true }, { syntaxTree: true },
  ]) assert.match(checkRows([...parsers, { ...components, ...change }]), /graph/);
  assert.match(checkRows([...inventory(standard), {}]), /grammar/);
  assert.match(checkRows([{ ...parsers[0], structuralSearch: false }, ...parsers.slice(1), components]), /grammar/);
  assert.match(check([...standard, standard[0]]), /duplicate/);
  for (const name of ['cpp', 'csharp', 'cuda', 'scala', 'unexpected']) assert.match(check([...standard, name]), /optional/);
  for (const name of standard) assert.match(check(standard.filter(id => id !== name)), /missing/);
});

test('compact smoke rejects either missing compact-only parser', () => {
  const step = STEPS.find(candidate => candidate.name === 'compact');
  const { queries } = JSON.parse(step.args()[1]);
  assert.deepEqual(queries.map(q => q.path.split('.').at(-1)), ['css', 'scss']);
  for (const { path: file } of queries) {
    const results = queries.map((q, index) => ({
      index, data: { minified: true, content: q.path === file ? '/* still here */ padding: 5px' : 'padding: 5px' },
    }));
    assert.ok(step.check({ stdout: JSON.stringify({ results }) }).includes(file));
  }
});

test('warm servers are found by their binary under the run root, never by name alone', () => {
  const root = '/r/smoke-release/run-1';
  const listing = [
    `  101 ${root}/darwin-arm64/package/octocode-mcp serve --socket /tmp/octocode-501/serve-1.sock`,
    `  102 /usr/bin/node ${root}/darwin-arm64/package/octocode-mcp serve --socket /t/s.sock`,
    `  103 /home/u/.local/bin/octocode-mcp serve --socket /tmp/octocode-501/serve-2.sock`,
    `  104 ${root}/darwin-arm64/package/octocode-mcp localSearch {"queries":[{"rgCommand":"rg serve ."}]}`,
    `  105 ${root}-other/darwin-arm64/package/octocode-mcp serve`,
  ].join('\n');
  assert.deepEqual(
    warmServers(root, listing).map(server => server.pid),
    [101, 102]
  );
});

test('each platform tarball is told apart by its exact package name; SHA256SUMS accepts both separators', () => {
  const names = [
    'octocodeai-octocode-native-linux-arm64-musl-20.4.0.tgz',
    'octocodeai-octocode-native-linux-arm64-gnu-20.4.0-rc.1.tgz',
    'octocodeai-octocode-mcp-20.4.0.tgz',
  ];
  assert.deepEqual(platformTarball(names, 'linux-arm64-gnu'), {
    file: names[1],
    version: '20.4.0-rc.1',
  });
  assert.equal(platformTarball(names, 'linux-arm64-musl').version, '20.4.0');
  assert.equal(platformTarball(names, 'linux-x64-gnu'), null);
  const hash = 'a'.repeat(64);
  assert.deepEqual(
    [...parseSums(`${hash}  a.tgz\n${hash} *b.tgz\nnot a line\n`)],
    [
      ['a.tgz', hash],
      ['b.tgz', hash],
    ]
  );
});
