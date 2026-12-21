#!/usr/bin/env node
// What each public Octocode channel serves now, against this repository's manifests. npm's `latest` of the
// launcher defines the release. Read-only: a channel that needs the owner prints the commands that fix it, and
// nothing here runs one.
//
//   node skills-dev/octocode-dev/scripts/dev.mjs channels
//
// Exit 1 when users get an old, missing or uninstallable Octocode, or an old name installs with no deprecation;
// 2 when the only doubt is a channel that did not answer.
import { readdirSync, readFileSync } from 'node:fs';
import { createRequire } from 'node:module';
import path from 'node:path';
import { REGISTRY, TAP } from './brew-formula.mjs';
import { isMainModule } from './lib/entrypoint.mjs';
import { githubToken } from './lib/github-token.mjs';
import { ROOT } from './lib/workspaces.mjs';

const require = createRequire(import.meta.url);
const { NATIVE_BINARY, PLATFORMS, platformPackageName } = require(path.join(ROOT, 'packages/octocode-native/bin/platform.cjs'));

/** npm names that shipped an earlier Octocode and get no new versions, by the workspace folder that replaces them. No manifest records them. */
const SUPERSEDED = {
  'octocode-mcp': [
    'octocode',
    'octocode-mcp',
    'octocode-cli',
    'octocode-mcp-local',
    '@octocodeai/local',
    '@octocodeai/mcp',
    '@octocodeai/octocode-native',
  ],
  'octocode-browser-tools': ['@octocodeai/octocode-chrome-devtools'],
};
/** The host marketplaces' catalogs: each names the plugin's npm package and version, and each plugin pins the launcher. */
const CATALOGS = ['.claude-plugin/marketplace.json', '.agents/plugins/marketplace.json'];
const FAILED = ['stale', 'missing', 'broken', 'superseded'];
/** Where the tap's fix clones it. */
const TAP_CLONE = '.octocode/tmp/homebrew-tap';

const readJson = file => JSON.parse(readFileSync(path.join(ROOT, file), 'utf8'));
const newer = (left, right) => left.localeCompare(right, 'en', { numeric: true }) > 0;

/** The channels this repository owns, from its manifests. */
export function readRepo() {
  const manifests = readdirSync(path.join(ROOT, 'packages'))
    .flatMap(folder => {
      try {
        return [{ ...readJson(`packages/${folder}/package.json`), dir: `packages/${folder}` }];
      } catch {
        return []; // A folder without a package.json is not a package.
      }
    });
  const at = folder => manifests.find(pkg => pkg.dir === `packages/${folder}`);
  const launcher = at('octocode-mcp');
  const extension = manifests.find(pkg => pkg.engines?.vscode);
  const server = 'packages/octocode-mcp/server.json';
  const listed = new Map(CATALOGS.flatMap(file => readJson(file).plugins.map(({ source }) => [source.package, source.version])));
  return {
    slug: new URL(launcher.repository.url.replace(/^git\+/, '')).pathname.slice(1).replace(/\.git$/, ''),
    launcher,
    platforms: Object.keys(PLATFORMS).map(platform => platformPackageName(platform)),
    packages: manifests
      .filter(pkg => !pkg.private && pkg !== launcher && pkg !== extension)
      .map(pkg => ({ ...pkg, version: listed.get(pkg.name) ?? pkg.version, pinsLauncher: listed.has(pkg.name) })),
    extension: { ...extension, publish: extension.scripts.publish },
    server: { ...readJson(server), file: server },
    superseded: Object.fromEntries(
      Object.entries(SUPERSEDED).flatMap(([folder, names]) => names.map(name => [name, at(folder).name]))
    ),
  };
}

/**
 * One row per channel: `{ channel, serves, expected, verdict, note?, fix?, after? }`. `ask(url, init?)` returns
 * the parsed answer, null for a 404, and throws when the channel did not answer. `after` names the launcher
 * version a fix needs on npm first.
 */
export async function auditChannels({ slug, launcher, platforms, packages, extension, server, superseded }, ask) {
  const asked = new Map();
  const npm = name => {
    if (!asked.has(name)) asked.set(name, ask(`${REGISTRY}/${name.replace('/', '%2f')}`));
    return asked.get(name);
  };
  const latest = doc => doc?.versions[doc['dist-tags'].latest];
  const release = async () => {
    const served = latest(await npm(launcher.name));
    if (!served) throw new Error(`${launcher.name} is not on npm`);
    return served;
  };
  const next = `${launcher.name}@${launcher.version}`;
  const follows = async (serves, fix) => {
    const { version } = await release();
    return { serves, expected: version, verdict: serves === version ? 'ok' : serves ? 'stale' : 'missing', fix };
  };
  const versus = (serves, expected) =>
    !serves ? 'missing' : newer(expected, serves) ? 'stale' : newer(serves, expected) ? 'ahead' : 'ok';

  const launcherRow = async () => {
    const served = await release();
    const row = { serves: served.version, expected: served.version, verdict: 'ok' };
    if (served.version !== launcher.version) row.note = `the workspace is at ${launcher.version}, not promoted yet`;
    for (const name of platforms) {
      if (served.optionalDependencies?.[name] !== served.version || !(await npm(name))?.versions[served.version]) {
        return { ...row, verdict: 'broken', note: `${name} is not pinned and published at ${served.version}`, fix: ['# Restore the last good dist-tag: packages/octocode-native/docs/PUBLISHING.md, Rollback'] };
      }
    }
    return row;
  };

  const packageRow = async pkg => {
    const served = latest(await npm(pkg.name));
    const row = { serves: served?.version, expected: pkg.version, verdict: versus(served?.version, pkg.version) };
    if (row.verdict === 'ahead') return { ...row, note: 'raise the workspace version before the next publish' };
    if (row.verdict !== 'ok') {
      const waits = pkg.pinsLauncher && (await release()).version !== launcher.version;
      return {
        ...row,
        ...(pkg.pinsLauncher && { note: 'the marketplace install asks npm for this version and fails' }),
        fix: [`(cd ${pkg.dir} && npm publish --access public)`],
        ...(waits && { after: next }),
      };
    }
    for (const [name, range] of Object.entries(served.dependencies ?? {})) {
      if (name !== launcher.name && !packages.some(other => other.name === name)) continue;
      const floor = range.replace(/^[~^]/, '');
      const major = floor.split('.')[0];
      const versions = Object.keys((await npm(name))?.versions ?? {});
      if (!versions.some(version => version.split('.')[0] === major && !newer(floor, version))) {
        return { ...row, verdict: 'broken', note: `does not install: npm has no ${name}@${range}`, fix: [`# Publish ${name} ${floor}: nothing to change in ${pkg.name}`] };
      }
    }
    return row;
  };

  const supersededRow = async (name, replacement) => {
    const doc = await npm(name);
    const live = Object.values(doc?.versions ?? {}).some(version => !version.deprecated);
    return {
      serves: latest(doc)?.version,
      expected: 'deprecated',
      verdict: live ? 'superseded' : 'ok',
      fix: [`npm deprecate '${name}' 'Moved to ${replacement}. Run: npx -y ${replacement}'`],
    };
  };

  const tapRow = async () => {
    const { version } = await release();
    const entries = ((await ask(`https://api.github.com/repos/${TAP}/contents/Formula`)) ?? []).filter(entry => entry.name.endsWith('.rb'));
    const formulas = await Promise.all(entries.map(async entry => ({
      name: entry.name.slice(0, -3),
      version: /-(\d[^/"]*)\.tgz"/.exec(await ask(entry.download_url))?.[1],
    })));
    const retired = formulas.map(formula => formula.name).filter(name => name !== NATIVE_BINARY);
    const current = formulas.some(formula => formula.name === NATIVE_BINARY && formula.version === version);
    const renames = JSON.stringify(Object.fromEntries(retired.map(name => [name, NATIVE_BINARY])));
    return {
      serves: formulas.map(formula => `${formula.name} ${formula.version}`).join(', '),
      expected: `${NATIVE_BINARY} ${version}`,
      verdict: !formulas.length ? 'missing' : current && !retired.length ? 'ok' : 'stale',
      fix: [
        `node skills-dev/octocode-dev/scripts/dev.mjs brew:formula ${version}`,
        `gh repo clone ${TAP} ${TAP_CLONE}`,
        `cp packages/octocode-native/homebrew/${NATIVE_BINARY}.rb ${TAP_CLONE}/Formula/`,
        ...retired.map(name => `git -C ${TAP_CLONE} rm Formula/${name}.rb`),
        ...(retired.length ? [`echo '${renames}' > ${TAP_CLONE}/formula_renames.json`] : []),
        `git -C ${TAP_CLONE} add -A && git -C ${TAP_CLONE} commit -m '${NATIVE_BINARY} ${version}' && git -C ${TAP_CLONE} push`,
      ],
    };
  };

  const registryRow = async () => {
    const answer = await ask(`https://registry.modelcontextprotocol.io/v0.1/servers/${encodeURIComponent(server.name)}/versions/latest`);
    const row = await follows(answer?.server.version, ['mcp-publisher login github', `mcp-publisher publish ${server.file}`]);
    const from = answer?.server.packages?.map(pkg => `${pkg.identifier}@${pkg.version}`).join(', ');
    return { ...row, ...(from && row.verdict !== 'ok' && { note: `installs ${from}` }), ...(server.version !== row.expected && { after: next }) };
  };

  const releasesRow = async () => {
    const { version, gitHead } = await release();
    const served = (await ask(`https://api.github.com/repos/${slug}/releases/latest`))?.tag_name.replace(/^v/, '');
    return follows(served, [
      `gh release create ${version} --repo ${slug}${gitHead ? ` --target ${gitHead}` : ''} --title ${version} --notes 'npx -y ${launcher.name}@${version}. Changes: https://github.com/${slug}/blob/main/docs/V20.md'`,
    ]);
  };

  const vsix = `${extension.dir}/${extension.name}-${extension.version}.vsix`;
  const pack = `yarn workspace ${extension.name} run package`;
  const storeRow = (serves, publish) => ({ serves, expected: extension.version, verdict: versus(serves, extension.version), fix: [pack, publish] });
  const marketplaceRow = async () => {
    const answer = await ask('https://marketplace.visualstudio.com/_apis/public/gallery/extensionquery', {
      method: 'POST',
      headers: { accept: 'application/json;api-version=7.2-preview.1', 'content-type': 'application/json' },
      // filterType 7: by full name. Flags 1: include versions.
      body: JSON.stringify({ filters: [{ criteria: [{ filterType: 7, value: `${extension.publisher}.${extension.name}` }] }], flags: 1 }),
    });
    return storeRow(answer?.results[0].extensions[0]?.versions[0].version, `${extension.publish} -i ${vsix}`);
  };
  const openVsxRow = async () =>
    storeRow((await ask(`https://open-vsx.org/api/${extension.publisher}/${extension.name}`))?.version, `npx -y ovsx publish ${vsix}`);

  const channels = [
    [`npm ${launcher.name}`, launcherRow],
    ...Object.entries(superseded).map(([name, replacement]) => [`npm ${name}`, () => supersededRow(name, replacement)]),
    [`Homebrew ${TAP}`, tapRow],
    [`GitHub Releases ${slug}`, releasesRow],
    ['VS Code Marketplace', marketplaceRow],
    ['Open VSX', openVsxRow],
    ['MCP Registry', registryRow],
    ...packages.map(pkg => [`npm ${pkg.name}`, () => packageRow(pkg)]),
  ];
  return Promise.all(channels.map(async ([channel, probe]) => {
    try {
      return { channel, ...(await probe()) };
    } catch (error) {
      return { channel, verdict: 'unknown', note: `no answer: ${error.cause?.code ?? error.message}` };
    }
  }));
}

export function exitCode(rows) {
  if (rows.some(row => FAILED.includes(row.verdict))) return 1;
  return rows.some(row => row.verdict === 'unknown') ? 2 : 0;
}

/** The fixes of the failed rows, once each, in table order: those that can run now, then those that wait for a launcher version. */
export function ownerCommands(rows) {
  const groups = new Map();
  for (const { verdict, fix = [], after } of rows) {
    if (!FAILED.includes(verdict)) continue;
    const commands = groups.get(after) ?? new Set();
    for (const command of fix) commands.add(command);
    groups.set(after, commands);
  }
  return [...groups]
    .map(([after, commands]) => ({ after, commands: [...commands] }))
    .toSorted((left, right) => Number(left.after !== undefined) - Number(right.after !== undefined));
}

/** Asks one channel: JSON, or the text of a formula; null for a 404. */
async function askChannel(url, init = {}) {
  const token = url.startsWith('https://api.github.com/') ? githubToken() : undefined;
  const response = await fetch(url, {
    ...init,
    headers: { ...init.headers, ...(token && { authorization: `Bearer ${token}` }) },
    signal: AbortSignal.timeout(30_000),
  });
  if (response.status === 404) return null;
  if (!response.ok) throw new Error(`${new URL(url).host}: HTTP ${response.status}`);
  return url.endsWith('.rb') ? response.text() : response.json();
}

async function main() {
  const rows = await auditChannels(readRepo(), askChannel);
  const header = { channel: 'Channel', serves: 'Serves', expected: 'Should serve', verdict: 'Verdict', note: 'Note' };
  const columns = ['channel', 'serves', 'expected', 'verdict'];
  const width = Object.fromEntries(columns.map(key => [key, Math.max(...[header, ...rows].map(row => (row[key] || '-').length))]));
  for (const row of [header, ...rows]) {
    console.log([...columns.map(key => (row[key] || '-').padEnd(width[key])), row.note ?? ''].join('  ').trimEnd());
  }
  for (const { after, commands } of ownerCommands(rows)) {
    console.log(`\n${after ? `Owner, once ${after} is on npm` : 'Owner, now'}:`);
    for (const command of commands) console.log(`  ${command}`);
  }
  process.exitCode = exitCode(rows);
}

if (isMainModule(import.meta.url)) await main();
