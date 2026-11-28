import { cpSync, mkdirSync } from 'node:fs';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import {
  buildPlugin,
  isMainModule,
  writeJson,
} from '../../octocode-mcp/scripts/build-plugin.mjs';

export const packageRoot = resolve(
  dirname(fileURLToPath(import.meta.url)),
  '..'
);
export const repoRoot = resolve(packageRoot, '../..');

export function build() {
  buildPlugin({
    packageRoot,
    label: 'Octocode Claude Code plugin',
    writeHostFiles({ pkg, manifest, mcpServer }) {
      mkdirSync(join(packageRoot, '.claude-plugin'), { recursive: true });
      writeJson(join(packageRoot, '.claude-plugin/plugin.json'), {
        ...manifest,
        version: pkg.version,
      });
      // The plugin directory and `claude plugin validate` read a square icon here.
      cpSync(
        join(repoRoot, 'assets/icon.png'),
        join(packageRoot, '.claude-plugin/icon.png')
      );
      writeJson(join(packageRoot, '.mcp.json'), {
        mcpServers: { octocode: mcpServer },
      });
    },
  });
}

if (isMainModule(import.meta.url)) build();
