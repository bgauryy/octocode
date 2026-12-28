import assert from 'node:assert/strict';
import { test } from 'node:test';
import { auditChannels, exitCode, ownerCommands, readRepo } from './release-channels.mjs';

const LAUNCHER = '@octocodeai/octocode-mcp';
const GRAPH = '@octocodeai/octocode-graph';
const RELEASE = '20.3.2';
const PLATFORM = '@octocodeai/octocode-native-linux-x64-gnu';

/** A registry document that serves `versions`, the last one as `latest`. */
const packument = (versions, latest = {}) => {
  const newest = versions.at(-1);
  return {
    'dist-tags': { latest: newest },
    versions: Object.fromEntries(versions.map(version => [version, { version, ...(version === newest ? latest : {}) }])),
  };
};
const formula = (name, version) => `url "https://registry.npmjs.org/${name}/-/${name.split('/').at(-1)}-${version}.tgz"`;

/** The repository's side, with the smallest manifests that have each kind of channel. */
const repo = (overrides = {}) => ({
  slug: 'owner/repo',
  launcher: { name: LAUNCHER, version: RELEASE, dir: 'packages/launcher' },
  platforms: [PLATFORM],
  packages: [{ name: GRAPH, version: '0.1.0', dir: 'packages/graph' }],
  extension: { name: 'ext', publisher: 'pub', version: '2.0.0', dir: 'packages/ext', publish: 'vsce publish' },
  server: { name: 'io.github.owner/server', version: RELEASE, file: 'packages/launcher/server.json' },
  superseded: { 'old-octocode': LAUNCHER },
  ...overrides,
});

/** Every channel up to date. Keys match the end of the asked URL. */
const current = () => ({
  [`registry.npmjs.org/${LAUNCHER}`]: packument([RELEASE], { gitHead: 'abc123', optionalDependencies: { [PLATFORM]: RELEASE } }),
  [`registry.npmjs.org/${PLATFORM}`]: packument([RELEASE]),
  [`registry.npmjs.org/${GRAPH}`]: packument(['0.1.0'], { dependencies: { [LAUNCHER]: '^20.3.0' } }),
  'registry.npmjs.org/old-octocode': { ...packument(['1.0.0'], { deprecated: 'moved' }) },
  'homebrew-octocode/contents/Formula': [{ name: 'octocode-mcp.rb', download_url: 'https://raw.test/octocode-mcp.rb' }],
  'raw.test/octocode-mcp.rb': formula(PLATFORM, RELEASE),
  'versions/latest': { server: { version: RELEASE } },
  'releases/latest': { tag_name: RELEASE },
  extensionquery: { results: [{ extensions: [{ versions: [{ version: '2.0.0' }] }] }] },
  'open-vsx.org/api/pub/ext': { version: '2.0.0' },
});
const asker = answers => async url => {
  const key = Object.keys(answers).find(suffix => decodeURIComponent(url).endsWith(suffix));
  assert.ok(key, `unexpected request ${url}`);
  if (answers[key] instanceof Error) throw answers[key];
  return answers[key];
};
const audit = async (changes = {}, overrides) => {
  const rows = await auditChannels(repo(overrides), asker({ ...current(), ...changes }));
  return { rows, row: channel => rows.find(row => row.channel.includes(channel)) };
};

test('channels that all serve the release pass and ask nothing of the owner', async () => {
  const { rows } = await audit();
  assert.deepEqual(rows.filter(row => row.verdict !== 'ok'), []);
  assert.equal(exitCode(rows), 0);
  assert.deepEqual(ownerCommands(rows), []);
});

test('an old name that installs without a deprecation fails with the command that deprecates it', async () => {
  const { rows, row } = await audit({ 'registry.npmjs.org/old-octocode': packument(['1.0.0']) });
  assert.equal(row('old-octocode').verdict, 'superseded');
  assert.match(row('old-octocode').fix.join('\n'), new RegExp(`^npm deprecate 'old-octocode' '[^']*${LAUNCHER}[^']*'$`));
  assert.equal(exitCode(rows), 1);
});

test('one version left undeprecated is still an install of the old name', async () => {
  const partly = packument(['1.0.0', '1.1.0'], { deprecated: 'moved' });
  const { row } = await audit({ 'registry.npmjs.org/old-octocode': partly });
  assert.equal(row('old-octocode').verdict, 'superseded');
});

test('an old name nobody can install needs nothing', async () => {
  const { row } = await audit({ 'registry.npmjs.org/old-octocode': null });
  assert.equal(row('old-octocode').verdict, 'ok');
});

test('each channel that follows the release is stale on any other version', async () => {
  const { rows, row } = await audit({
    'versions/latest': { server: { version: '7.0.9' } },
    'releases/latest': { tag_name: 'v9.1.1' },
  });
  assert.equal(row('MCP Registry').verdict, 'stale');
  assert.equal(row('GitHub Releases').verdict, 'stale');
  assert.match(row('GitHub Releases').fix.join('\n'), /gh release create 20\.3\.2 .*--target abc123/);
  assert.equal(exitCode(rows), 1);
});

test('a tap that holds only a retired formula gets the generated one and a rename', async () => {
  const { row } = await audit({
    'homebrew-octocode/contents/Formula': [{ name: 'octocode.rb', download_url: 'https://raw.test/octocode.rb' }],
    'raw.test/octocode.rb': formula('octocode', '2.0.0'),
  });
  assert.equal(row('Homebrew').verdict, 'stale');
  assert.equal(row('Homebrew').serves, 'octocode 2.0.0');
  const fix = row('Homebrew').fix.join('\n');
  assert.match(fix, /brew:formula 20\.3\.2/);
  assert.match(fix, /rm Formula\/octocode\.rb/);
  assert.match(fix, /\{"octocode":"octocode-mcp"\}/);
});

test('both extension stores are compared with the extension manifest', async () => {
  const { row } = await audit({ extensionquery: { results: [{ extensions: [] }] }, 'open-vsx.org/api/pub/ext': { version: '1.0.3' } });
  assert.equal(row('VS Code Marketplace').verdict, 'missing');
  assert.equal(row('Open VSX').verdict, 'stale');
});

test('a package npm does not serve is missing, and one ahead of the workspace is told apart', async () => {
  const missing = await audit({ [`registry.npmjs.org/${GRAPH}`]: null });
  assert.equal(missing.row(GRAPH).verdict, 'missing');
  assert.equal(exitCode(missing.rows), 1);
  const ahead = await audit({ [`registry.npmjs.org/${GRAPH}`]: packument(['0.1.0', '0.2.0']) });
  assert.equal(ahead.row(GRAPH).verdict, 'ahead');
  assert.equal(exitCode(ahead.rows), 0);
});

test('a package whose Octocode dependency npm cannot resolve is broken, though its version matches', async () => {
  const { rows, row } = await audit({ [`registry.npmjs.org/${GRAPH}`]: packument(['0.1.0'], { dependencies: { [LAUNCHER]: '^20.4.0' } }) });
  assert.equal(row(GRAPH).verdict, 'broken');
  assert.match(row(GRAPH).note, /\^20\.4\.0/);
  assert.equal(exitCode(rows), 1);
});

test('a launcher whose platform package is missing or pinned to another version is broken', async () => {
  const gone = await audit({ [`registry.npmjs.org/${PLATFORM}`]: packument(['20.1.0']) });
  assert.equal(gone.row(LAUNCHER).verdict, 'broken');
  const skewed = packument([RELEASE], { optionalDependencies: { [PLATFORM]: '20.1.0' } });
  assert.equal((await audit({ [`registry.npmjs.org/${LAUNCHER}`]: skewed })).row(LAUNCHER).verdict, 'broken');
});

test('a channel that does not answer is unknown, never ok', async () => {
  const { rows, row } = await audit({ 'open-vsx.org/api/pub/ext': new Error('HTTP 503') });
  assert.equal(row('Open VSX').verdict, 'unknown');
  assert.match(row('Open VSX').note, /503/);
  assert.equal(exitCode(rows), 2);
});

test('without the release, everything that follows it is unknown', async () => {
  const { rows, row } = await audit({ [`registry.npmjs.org/${LAUNCHER}`]: new Error('offline') });
  for (const channel of [LAUNCHER, 'Homebrew', 'MCP Registry', 'GitHub Releases']) assert.equal(row(channel).verdict, 'unknown', channel);
  assert.notEqual(exitCode(rows), 0);
});

test('a fix that pins an unpublished launcher waits for it', async () => {
  const next = '20.4.0';
  const { rows, row } = await audit(
    { [`registry.npmjs.org/${GRAPH}`]: null, 'versions/latest': null, 'registry.npmjs.org/old-octocode': packument(['1.0.0']) },
    {
      launcher: { name: LAUNCHER, version: next, dir: 'packages/launcher' },
      packages: [{ name: GRAPH, version: '0.1.0', dir: 'packages/graph', pinsLauncher: true }],
      server: { name: 'io.github.owner/server', version: next, file: 'packages/launcher/server.json' },
    },
  );
  // An unpublished workspace version is not a defect of the release users get.
  assert.equal(row(LAUNCHER).verdict, 'ok');
  for (const channel of [GRAPH, 'MCP Registry']) assert.equal(row(channel).after, `${LAUNCHER}@${next}`, channel);
  const groups = ownerCommands(rows);
  assert.deepEqual(groups.map(group => group.after), [undefined, `${LAUNCHER}@${next}`]);
  assert.match(groups[0].commands.join('\n'), /npm deprecate/);
});

test('the repository side comes from its manifests', () => {
  const found = readRepo();
  assert.equal(found.launcher.name, LAUNCHER);
  assert.equal(found.server.version, found.launcher.version);
  const names = found.packages.map(pkg => pkg.name);
  assert.ok(names.includes(GRAPH));
  // The marketplace catalogs install these by name and version; both pin the launcher.
  for (const plugin of ['@octocodeai/claude-plugin', '@octocodeai/codex-plugin']) {
    assert.ok(found.packages.find(pkg => pkg.name === plugin)?.pinsLauncher, plugin);
  }
  // The launcher has its own row and the extension is not an npm package.
  assert.ok(!names.includes(LAUNCHER) && !names.includes(found.extension.name));
  // A superseded name is never one this repository still publishes.
  for (const old of Object.keys(found.superseded)) assert.ok(!names.includes(old) && old !== LAUNCHER, old);
});
