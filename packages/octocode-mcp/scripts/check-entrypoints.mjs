// npm otherwise accepts an incomplete build and silently omits a missing entry:
// the bin stub, the `./native` export and the desktop extension's Node entry.
import { readFileSync, statSync } from 'node:fs';
import manifest from '../package.json' with { type: 'json' };
import extension from '../manifest.json' with { type: 'json' };

const root = new URL('../', import.meta.url);
if (
  typeof manifest.bin !== 'object' ||
  manifest.bin === null ||
  Array.isArray(manifest.bin)
) {
  throw new Error(
    'package.json "bin" must be an object mapping command names to paths'
  );
}
const [bin] = Object.values(manifest.bin);
const entries = [
  bin,
  manifest.exports['./native'],
  extension.server.entry_point,
];
const missing = entries.filter(
  entry => !statSync(new URL(entry, root), { throwIfNoEntry: false })?.isFile()
);
if (missing.length) {
  throw new Error(
    `Build octocode-mcp before packing: missing ${missing.join(', ')}`
  );
}
const binContent = readFileSync(new URL(bin, root), 'utf8');
if (!binContent.startsWith('#!/usr/bin/env node')) {
  throw new Error(
    `Refusing to pack ${bin}: expected Node launcher stub starting with #!/usr/bin/env node`
  );
}
