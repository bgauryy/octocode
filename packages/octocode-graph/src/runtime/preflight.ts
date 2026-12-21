// What can run here, and how to enable the rest. Never installs or starts anything.
import { execFileSync } from 'node:child_process';
import { readdirSync } from 'node:fs';
import { extname, resolve } from 'node:path';
import {
  cliOk,
  errorMessage,
  isRecord,
  octocode,
  withEngineRoot,
} from './lib.ts';
import type { ToolReply } from './tools.ts';
import { graphCli } from './invocation.ts';

const has = (cmd: string, args: string[]) => {
  try {
    execFileSync(cmd, args, { stdio: 'ignore' });
    return true;
  } catch {
    return false;
  }
};
const HINTS: Record<string, string> = {
  cli: 'install `octocode-mcp` on PATH or set OCTOCODE_CLI to an installed executable',
  graph: '`octocode-mcp` lacks `graphBuild`/`graphQuery`: rebuild or update it',
  structureSearch:
    'check `octocode-mcp structureSearch` for this workspace (WORKSPACE_ROOT, allowed roots); a refused listing stops the run, and AST outlines in the viewer stay empty',
  lspSearch: 'static calls are available without LSP confirmation',
  opener: 'open the printed URL by hand (no `open`/`xdg-open`)',
};

const SKIPPED_DIRS = new Set(['node_modules', 'target', 'dist', 'build']);

/** The file extensions under `dir`, skipping hidden and dependency or build directories. */
function extensionsUnder(dir: string) {
  const found = new Set<string>();
  const walk = (path: string) => {
    for (const entry of readdirSync(path, { withFileTypes: true })) {
      if (entry.name.startsWith('.') || SKIPPED_DIRS.has(entry.name)) continue;
      if (entry.isDirectory()) walk(resolve(path, entry.name));
      else if (extname(entry.name)) found.add(extname(entry.name));
    }
  };
  walk(dir);
  return found;
}

/**
 * Whether the engine's own server routing (`lsp-server status`: user config, project config, bundled and managed
 * servers) finds a server for each language present under `dir`: one layer per language, `lsp:<languageId>`.
 * Never starts a server.
 */
export async function languageServers(dir: string): Promise<Layers> {
  const out: Layers = {};
  let routes: unknown;
  try {
    const status = await withEngineRoot(dir, () =>
      octocode(['lsp-server', 'status', '--json'], { partial: true })
    );
    routes = isRecord(status) ? status.routes : undefined;
  } catch (error) {
    out['lsp:*'] = `error: ${errorMessage(error).split('\n')[0].slice(0, 160)}`;
    return out;
  }
  if (!Array.isArray(routes)) return out;
  const present = extensionsUnder(dir);
  const byLanguage = new Map<string, { ok: string[]; missing: string[] }>();
  for (const route of routes) {
    if (
      !isRecord(route) ||
      typeof route.extension !== 'string' ||
      !present.has(route.extension)
    )
      continue;
    const server = isRecord(route.server) ? route.server : {};
    const language =
      typeof server.languageId === 'string'
        ? server.languageId
        : route.extension;
    const entry = byLanguage.get(language) ?? { ok: [], missing: [] };
    const command =
      typeof server.command === 'string' ? server.command : 'unknown';
    (route.available ? entry.ok : entry.missing).push(command);
    byLanguage.set(language, entry);
  }
  for (const [language, { ok, missing }] of byLanguage)
    out[`lsp:${language}`] = ok.length
      ? `ok (${[...new Set(ok)].join(', ')})`
      : `missing (${[...new Set(missing)].join(', ')} not found)`;
  return out;
}

async function tool(name: string, input: unknown) {
  try {
    // A tool reply envelope; its first row's error code is read optionally.
    const r = (await octocode([name, '--json', JSON.stringify(input)], {
      partial: true,
    })) as ToolReply;
    const row = r.results?.[0]?.data;
    return row?.errorCode ? `error: ${row.errorCode}` : 'ok';
  } catch (error) {
    return `error: ${errorMessage(error).split('\n')[0].slice(0, 160)}`;
  }
}

/** Each layer's state: `ok…`, `missing` or `error: …`. */
export interface Layers {
  cli?: string;
  graph?: string;
  structureSearch?: string;
  lspSearch?: string;
  opener?: string;
  /** `lsp:<languageId>`: the language server for a language present under the checked directory. */
  [server: `lsp:${string}`]: string;
}

export async function preflight(here = process.cwd()) {
  const r: Layers = { cli: (await cliOk(['--version'])) ? 'ok' : 'missing' };
  r.graph =
    (await cliOk(['schema', 'graphBuild'])) &&
    (await cliOk(['schema', 'graphQuery']))
      ? 'ok'
      : 'missing';
  r.structureSearch = await withEngineRoot(here, () =>
    tool('structureSearch', {
      queries: [
        {
          operation: 'files',
          path: here,
          entryType: 'file',
          view: 'paths',
          limit: 1,
        },
      ],
    })
  );
  r.lspSearch = (await cliOk(['schema', 'lspSearch']))
    ? 'ok (tool advertised; confirmation depends on the language server)'
    : 'missing';
  r.opener =
    process.platform === 'darwin' ||
    process.platform === 'win32' ||
    has('which', ['xdg-open'])
      ? 'ok'
      : 'missing';
  Object.assign(r, await languageServers(here));
  return r;
}

export async function main() {
  if (process.argv.includes('--help')) {
    process.stdout.write(`usage: ${graphCli('preflight [dir] [--json]')}\n`);
    process.exit(0);
  }
  const dir = process.argv.slice(2).find(a => !a.startsWith('--'));
  const r = await preflight(dir ? resolve(dir) : undefined);
  const todo = Object.entries(r)
    .filter(([, v]) => !v.startsWith('ok'))
    .map(([k, v]) => ({
      layer: k,
      state: v,
      enable:
        HINTS[k] ??
        `install the ${k.slice(4)} language server or route it in ~/.octocode/lsp-servers.json (\`octocode-mcp lsp-server status\`); calls stay graph-only for that language until then`,
    }));
  if (process.argv.includes('--json'))
    process.stdout.write(`${JSON.stringify({ layers: r, todo })}\n`);
  else {
    for (const [k, v] of Object.entries(r))
      process.stdout.write(
        `${v.startsWith('ok') ? 'ok     ' : 'MISSING'} ${k.padEnd(16)} ${v}\n`
      );
    if (todo.length)
      process.stdout.write(
        `\nTo enable:\n${todo.map(t => `- ${t.layer}: ${t.enable}`).join('\n')}\n`
      );
  }
  process.exit(r.cli === 'ok' && r.graph === 'ok' ? 0 : 1);
}
