// npm otherwise accepts an incomplete build and silently omits a missing entry:
// the bin stub, the `./native` export, the desktop extension's Node entry and
// the installer the postinstall runs.
import { readFileSync, statSync } from 'node:fs';
import manifest from '../package.json' with { type: 'json' };
import extension from '../manifest.json' with { type: 'json' };

const root = new URL('../', import.meta.url);
const entries = [
  manifest.bin,
  manifest.exports['./native'],
  extension.server.entry_point,
  'dist/install.js',
];
const missing = entries.filter(
  entry => !statSync(new URL(entry, root), { throwIfNoEntry: false })?.isFile()
);
if (missing.length) {
  throw new Error(
    `Build octocode-mcp before packing: missing ${missing.join(', ')}`
  );
}
const binContent = readFileSync(new URL(manifest.bin, root), 'utf8');
if (!binContent.startsWith('#!/usr/bin/env node')) {
  throw new Error(
    `Refusing to pack ${manifest.bin}: expected Node launcher stub starting with #!/usr/bin/env node`
  );
}
