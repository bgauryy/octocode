// npm otherwise accepts an incomplete build and silently omits a missing entry:
// the bin stub, the `./native` export and the desktop extension's Node entry.
import { readFileSync, realpathSync, statSync } from 'node:fs';
import { resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { binEntry } from './bin-entry.mjs';

export function checkEntrypoints(
  rootDir = fileURLToPath(new URL('../', import.meta.url))
) {
  const manifest = JSON.parse(
    readFileSync(resolve(rootDir, 'package.json'), 'utf8')
  );
  const extension = JSON.parse(
    readFileSync(resolve(rootDir, 'manifest.json'), 'utf8')
  );
  const { path: bin } = binEntry(manifest);
  const entries = [
    ...new Set(
      [
        bin,
        manifest.exports['./native'],
        extension.server.entry_point,
        ...(manifest.files ?? []).filter(
          file => file.startsWith('dist/') && file.endsWith('.js')
        ),
      ].map(entry => entry.replace(/^\.\//, ''))
    ),
  ];
  const missing = entries.filter(
    entry =>
      !statSync(resolve(rootDir, entry), { throwIfNoEntry: false })?.isFile()
  );
  if (missing.length) {
    throw new Error(
      `Build octocode-mcp before packing: missing ${missing.join(', ')}`
    );
  }
  const binContent = readFileSync(resolve(rootDir, bin), 'utf8');
  if (!binContent.startsWith('#!/usr/bin/env node')) {
    throw new Error(
      `Refusing to pack ${bin}: expected Node launcher stub starting with #!/usr/bin/env node`
    );
  }
}

function isMainModule() {
  if (!process.argv[1]) return false;
  try {
    return (
      realpathSync(resolve(process.argv[1])) ===
      realpathSync(fileURLToPath(import.meta.url))
    );
  } catch {
    return false;
  }
}

if (isMainModule()) {
  checkEntrypoints();
}
