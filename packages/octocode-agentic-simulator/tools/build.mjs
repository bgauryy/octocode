import { build } from 'esbuild';
import { readFile, mkdir, writeFile } from 'node:fs/promises';
const root = new URL('../', import.meta.url);
const result = await build({
  entryPoints: [new URL('web/app.mjs', root).pathname],
  bundle: true,
  format: 'iife',
  platform: 'browser',
  target: 'es2022',
  write: false,
  minify: false,
});
const html = await readFile(new URL('web/index.html', root), 'utf8');
const css = await readFile(new URL('web/style.css', root), 'utf8');
const js = result.outputFiles[0].text.replaceAll('</script', '<\\/script');
function embed(template, marker, content) {
  if (template.split(marker).length !== 2)
    throw new Error(`Expected exactly one ${marker}`);
  return template.replace(marker, () => content);
}
const bundled = embed(
  embed(html, '<!-- SIMULATOR_STYLE -->', `<style>${css}</style>`),
  '<!-- SIMULATOR_SCRIPT -->',
  `<script>${js}</script>`
);
await mkdir(new URL('dist/', root), { recursive: true });
await writeFile(new URL('dist/index.html', root), bundled);
process.stdout.write(
  'Built dist/index.html — standalone, no network dependencies\n'
);
