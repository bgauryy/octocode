import { readdirSync, readFileSync } from 'node:fs';
import { join, dirname, relative } from 'node:path';
import { fileURLToPath } from 'node:url';
const root = dirname(dirname(fileURLToPath(import.meta.url)));
function walk(directory) {
  return readdirSync(directory, { withFileTypes: true }).flatMap(entry =>
    entry.isDirectory()
      ? walk(join(directory, entry.name))
      : [join(directory, entry.name)]
  );
}
// The skill is self-contained guidance: Markdown only, naming package commands rather than
// implementation paths. Shared report assets belong to skills under skills/, not to this skill.
const skill = join(root, 'skills/octocode-browser-tools');
for (const file of walk(skill)) {
  const entry = relative(skill, file).replaceAll('\\', '/');
  if (!entry.endsWith('.md'))
    throw Error(`Chrome skill must contain guidance Markdown only: ${entry}`);
  if (
    /packages\/octocode-browser-tools|\b(?:src|dist)\//.test(
      readFileSync(file, 'utf8')
    )
  )
    throw Error(
      `Chrome skill must use package CLI/MCP, not implementation paths: ${entry}`
    );
}
// Strict zero-`any` gate across all TypeScript source and declaration files (including `.d.ts` ignored by oxlint).
const ANY_ANNOTATION =
  /(?::\s*|\bas\s+|<\s*|\|\s*|&\s*)any\b|\bany\s*\[\]|\bRecord<[^>\n]+,\s*any\s*>/;
const srcDir = join(root, 'src');
for (const file of walk(srcDir)) {
  if (!/\.(?:d\.)?m?ts$/.test(file)) continue;
  const rel = relative(root, file).replaceAll('\\', '/');
  const lines = readFileSync(file, 'utf8').split('\n');
  for (let i = 0; i < lines.length; i++) {
    const code = lines[i].replace(/\/\/.*$/, '');
    if (ANY_ANNOTATION.test(code)) {
      throw Error(
        `Explicit \`any\` is forbidden in octocode-browser-tools (${rel}:${i + 1}): ${lines[i].trim()}`
      );
    }
  }
}
console.log(
  'Chrome guidance-only skill boundary & strict zero-any check passed'
);
