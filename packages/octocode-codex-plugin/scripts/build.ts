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
    label: 'Octocode plugin',
    writeHostFiles({ pkg, manifest, mcpServer }) {
      writeJson(join(packageRoot, 'plugin.json'), {
        ...manifest,
        version: pkg.version,
      });
      writeJson(join(packageRoot, 'mcp.json'), {
        $schema: 'https://agent-plugins.org/schemas/1.0.0/mcp.schema.json',
        mcpServers: { octocode: mcpServer },
      });
      mkdirSync(join(packageRoot, 'assets'), { recursive: true });
      // Square: the composer and the plugin list draw it in a square slot.
      cpSync(
        join(repoRoot, 'assets/icon.png'),
        join(packageRoot, 'assets/icon.png')
      );
    },
  });
}

if (isMainModule(import.meta.url)) build();
