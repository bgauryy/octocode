#!/usr/bin/env node
/**
 * Derived, never authored: the DXT manifest's `tools` list (every tool the
 * public catalog exposes over MCP, with core's short description, the gate
 * env var from the config contract and the tool presets that list it) and the
 * release version of manifest.json and server.json, which is package.json's.
 *
 *   node scripts/sync-manifest.mjs          rewrite manifest.json and server.json
 *   node scripts/sync-manifest.mjs --check  fail when either is stale
 */
import { readFileSync, writeFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { configFieldEnvName, TOOL_PRESETS } from '@octocodeai/config';
import {
  getPublicToolCatalog,
  TOOL_NAMES,
  TOOL_POLICIES,
  toolPackage,
} from '@octocodeai/config/schema';

const check = process.argv.includes('--check');

function gateEnv(fieldPath) {
  const name = configFieldEnvName(fieldPath);
  if (!name) throw new Error(`config field ${fieldPath} has no env binding`);
  return name;
}

const presetEnv = gateEnv('tools.preset');
// The variable that turns each section on for MCP, as native's `section_setting` states it; the external section needs none.
const sectionEnv = {
  local: gateEnv('local.enabled'),
  security: gateEnv('tools.enableSecurity'),
  clasify: gateEnv('classification.api'),
};
const cloneEnv = gateEnv('tools.enableClone');

function describe(tool) {
  const text = tool.title;
  const requiredEnv = [];
  const section = sectionEnv[TOOL_POLICIES[tool.name].section];
  if (section) requiredEnv.push(section);
  if (tool.name === TOOL_NAMES.GITHUB_CLONE_REPO) requiredEnv.push(cloneEnv);
  if (!requiredEnv.length) return text;
  // A preset stands in for the section switches, never for a credential: clasify still needs its key.
  const presets =
    TOOL_POLICIES[tool.name].section === 'clasify'
      ? []
      : Object.entries(TOOL_PRESETS)
          .filter(([, tools]) => tools.includes(tool.name))
          .map(([preset]) => preset);
  const alternative = presets.length
    ? `, or ${presetEnv}=${presets.join(' or ')}`
    : '';
  return `${text} (conditional: requires ${requiredEnv.join(' and ')}${alternative})`;
}

function manifestTools() {
  return getPublicToolCatalog()
    .tools.filter(tool => toolPackage(tool.name) === 'octocode-mcp')
    .map(tool => ({ name: tool.name, description: describe(tool) }));
}

const packageRoot = resolve(import.meta.dirname, '..');
const { name: packageName, version } = JSON.parse(
  readFileSync(resolve(packageRoot, 'package.json'), 'utf8')
);
const derived = {
  'manifest.json': manifest => ({
    ...manifest,
    version,
    tools: manifestTools(),
  }),
  'server.json': server => ({
    ...server,
    version,
    packages: server.packages.map(entry =>
      entry.identifier === packageName ? { ...entry, version } : entry
    ),
  }),
};

let stale = false;
for (const [name, derive] of Object.entries(derived)) {
  const path = resolve(packageRoot, name);
  const source = readFileSync(path, 'utf8');
  const next = `${JSON.stringify(derive(JSON.parse(source)), null, 2)}\n`;
  if (next === source) {
    console.log(`✓ ${name} matches the public catalog and package version`);
  } else if (check) {
    console.error(
      `${name} differs from the public catalog or package version; run \`node scripts/sync-manifest.mjs\` in packages/octocode-mcp.`
    );
    stale = true;
  } else {
    writeFileSync(path, next);
    console.log(`✓ ${name} synced from the public catalog and package version`);
  }
}
if (stale) process.exit(1);
