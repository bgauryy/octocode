// Rebuild the CLI schema's indexed evidence for parity checks. Only expand
// documented MCP variants. Fail on conflicting fields or invalid coordinates.
import assert from 'node:assert/strict';

function totals(entries) {
  const summary = { fileCount: 0, dirCount: 0, bytes: 0 };
  for (const entry of entries) {
    const size = / \((\d+)\)$/.exec(entry);
    const name = size ? entry.slice(0, size.index) : entry;
    if (name.endsWith('/')) summary.dirCount++;
    else {
      assert(size);
      summary.fileCount++;
      summary.bytes += Number(size[1]);
      assert(Number.isSafeInteger(summary.bytes));
    }
  }
  return summary;
}

function restoreWindows(hits) {
  const lead = /^\[(?:outline(?:: top level)?|hits)\]\n/.test(hits);
  const start = lead ? hits.indexOf('\n--\n') + 4 : 0;
  assert(!lead || start > 3);
  let previous = 0;
  const body = hits.slice(start).replace(/(^|\n)(\d+):/g, (_, lf, label) => {
    const line = Number(label);
    assert(Number.isSafeInteger(line) && line > previous);
    const gap = previous && line > previous + 1;
    previous = line;
    return lf + (gap ? '--\n' : '') + label + ':';
  });
  assert(previous);
  return hits.slice(0, start) + body;
}

export function evidence(tool, reply, input) {
  if (!reply || !Object.hasOwn(reply, 'data')) return reply;
  const { data: d, ...envelope } = reply;
  assert(!Object.hasOwn(envelope, 'results'));
  assert(d && typeof d === 'object' && !Array.isArray(d));
  if (tool === 'ghSearchCode' && d.paths) {
    assert(!Object.hasOwn(d, 'files'));
    d.files = d.paths.map(path => ({ path }));
    delete d.paths;
  }
  if (tool === 'ghSearchHistory' && d.prTitles) {
    assert(!Object.hasOwn(d, 'pullRequests'));
    d.pullRequests = d.prTitles.map(title => {
      assert.match(title, /^[0-9]+: /);
      return title.replace(/^([0-9]+): /, '$1 - -: ');
    });
    delete d.prTitles;
  }
  if (tool === 'ghSearchHistory') {
    for (const key of ['pullRequests', 'issues']) {
      if (!Array.isArray(d[key])) continue;
      d[key] = d[key].map(row =>
        typeof row === 'string'
          ? row.replace(
              /^(\d+) (?=(?:open|closed|merged)(?: |: |$)|(?:merged|updated)@|(?:base|comments|totalComments|reactions)=)/,
              '$1 - - '
            )
          : row
      );
    }
  }
  if (tool === 'ghStructure' && d.entries) {
    const tree = input?.queries?.[0];
    d.path ??= tree?.path;
    if (!d.commitSha && /^[a-f0-9]{40}$/i.test(tree?.ref))
      d.commitSha = tree.ref;
    d.summary ??= totals(d.entries);
    assert(!Object.hasOwn(d, 'files') && typeof d.path === 'string');
    d.files = [{ [d.path + '/']: d.entries }];
    delete d.entries;
  }
  if (tool === 'structureSearch' && d.entries) {
    const tree = input.queries[0];
    assert.equal(tree.operation, 'files');
    assert.equal(tree.entryType, 'file');
    assert.deepEqual(Object.keys(d), ['entries']);
    d.files = [{ [tree.path + '/']: d.entries }];
    d.summary = { fileCount: d.entries.length, dirCount: 0 };
    delete d.entries;
  }
  if (
    ['localFetch', 'ghGetFileContent'].includes(tool) &&
    typeof d.hits === 'string'
  ) {
    assert(!Object.hasOwn(d, 'source') && !Object.hasOwn(d, 'content'));
    d.content = restoreWindows(d.hits);
    delete d.hits;
  }
  if (
    (tool === 'graphQuery' || (tool === 'ghSearchHistory' && d.alerts)) &&
    d.columns
  ) {
    const key = tool === 'graphQuery' ? 'rows' : 'alerts';
    assert.equal(new Set(d.columns).size, d.columns.length);
    d[key] = d[key].map(row => {
      assert(row.length <= d.columns.length);
      return Object.fromEntries(row.map((v, i) => [d.columns[i], v]));
    });
    delete d.columns;
  }
  if (['localFetch', 'ghGetFileContent'].includes(tool) && d.source?.text) {
    assert(!Object.hasOwn(d, 'content'));
    const {
      text,
      startLine,
      endLine,
      selectedLines,
      preface = '',
      ...extra
    } = d.source;
    assert.deepEqual(extra, {});
    if (preface) {
      assert.match(preface, /^\[(outline(: top level)?|hits)\]\n/);
      assert(preface.endsWith('\n--\n'));
    }
    assert(Number.isSafeInteger(startLine) && startLine > 0);
    const selected = selectedLines && new Set(selectedLines);
    if (selected) {
      assert.equal(selected.size, selectedLines.length);
      for (const n of selected)
        assert(Number.isSafeInteger(n) && n >= startLine && n <= endLine);
    }
    const rows = text.split('\n');
    if (rows.at(-1) === '') rows.pop();
    assert.equal(rows.length, endLine - startLine + 1);
    d.content =
      preface +
      rows
        .map((s, i) => {
          // Full numbered windows omit internal empty LF lines. The
          // source block restores them so its coordinates stay literal.
          if (!selected && !s && i > 0 && i < rows.length - 1) return null;
          return (
            String(startLine + i) +
            (!selected || selected.has(startLine + i) ? ':' : '-') +
            s
          );
        })
        .filter(line => line !== null)
        .join('\n') +
      (text.endsWith('\n') ? '\n' : '');
    delete d.source;
  }
  return { results: [{ index: 0, data: d }], ...envelope };
}
