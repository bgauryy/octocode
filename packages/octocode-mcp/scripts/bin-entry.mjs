// The launcher's one command, read from package.json in either npm form: a path
// (the command is the package's unscoped name) or one `{ command: path }` entry.
// build.mjs, the prepack check and the release tests read it here, so none
// destructures a string's first character as the path.
export function binEntry(manifest) {
  const { bin, name } = manifest;
  const entries =
    typeof bin === 'string'
      ? [[String(name ?? '').replace(/^@[^/]+\//, ''), bin]]
      : bin && typeof bin === 'object' && !Array.isArray(bin)
        ? Object.entries(bin)
        : [];
  const named = ([command, path]) =>
    command !== '' && typeof path === 'string' && path !== '';
  if (entries.length !== 1 || !named(entries[0])) {
    throw new Error(
      'package.json "bin" must be one path, or an object with one command mapped to its path'
    );
  }
  const [[command, path]] = entries;
  return { command, path };
}
