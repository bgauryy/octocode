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
  if (['localFetch', 'ghGetFileContent'].includes(tool)) {
    // Reads keep the CLI's numbered rows on MCP: no unnumbered span forms.
    assert(!Object.hasOwn(d, 'source') && !Object.hasOwn(d, 'sources'));
    if (typeof d.hits === 'string') {
      assert(!Object.hasOwn(d, 'content'));
      d.content = restoreWindows(d.hits);
      delete d.hits;
    }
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
  return { results: [{ index: 0, data: d }], ...envelope };
}
