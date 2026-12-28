// Rebuild the CLI schema's indexed evidence for parity checks. Only expand
// documented MCP variants. Fail on conflicting fields or invalid coordinates.
import assert from 'node:assert/strict';

// A recursive listing keeps repository paths and groups of sibling names.
// Group keys are prefixes, not extra directories in the listing.
function treeNames(row) {
  if (typeof row === 'string') return [row];
  const groups = Object.entries(row);
  assert.equal(groups.length, 1);
  const [[dir, names]] = groups;
  assert(
    dir.length > 1 && dir.endsWith('/') && Array.isArray(names) && names.length
  );
  for (const name of names) assertChild(name);
  return names;
}

function assertChild(entry) {
  assert(typeof entry === 'string');
  const name = entry.replace(/ \(\d+\)$/, '').replace(/\/$/, '');
  assert(name && !name.includes('/'));
}

function totals(entries) {
  assert(entries.length > 0);
  const summary = { fileCount: 0, dirCount: 0, bytes: 0 };
  for (const entry of entries) {
    assert(typeof entry === 'string' && !entry.includes(' (link'));
    const size = / \((\d+)\)$/.exec(entry);
    const name = size ? entry.slice(0, size.index) : entry;
    assert(name.replace(/\/$/, '').length > 0);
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
  const body = hits
    .slice(start)
    .replace(/(^|\n)(\d+)([:-])/g, (_, lf, label, mark) => {
      const line = Number(label);
      assert(Number.isSafeInteger(line) && line > previous);
      const gap = previous && line > previous + 1;
      previous = line;
      return lf + (gap ? '--\n' : '') + label + mark;
    });
  assert(previous);
  return hits.slice(0, start) + body;
}

// Rebuild from the reply alone. Never infer missing rows from a query or fixture.
function restoreRead(tool, d) {
  if (!d) return;
  assert(!Object.hasOwn(d, 'source') && !Object.hasOwn(d, 'sources'));
  if (Object.hasOwn(d, 'scopes')) {
    assert.equal(tool, 'ghGetFileContent');
    assert.equal(typeof d.scopes, 'string');
    assert.equal(typeof d.hits, 'string');
    assert(d.scopes.length && !d.hits.startsWith('['));
    d.hits = `[hits]\n${d.scopes}\n--\n${d.hits}`;
    delete d.scopes;
  }
  if (typeof d.hits === 'string') {
    assert(!Object.hasOwn(d, 'content'));
    d.content = restoreWindows(d.hits);
    delete d.hits;
  }
}

function expandRows(columns, rows) {
  assert(Array.isArray(columns) && columns.length);
  assert(columns.every(key => typeof key === 'string'));
  assert.equal(new Set(columns).size, columns.length);
  return rows.map(row => {
    assert(Array.isArray(row) && row.length && row.length <= columns.length);
    return Object.fromEntries(row.map((v, i) => [columns[i], v]));
  });
}

function restoreTable(record, key) {
  const table = record?.[key];
  if (!table || Array.isArray(table)) return;
  const { columns, rows, shared = {}, ...extra } = table;
  assert.deepEqual(extra, {});
  assert(shared && typeof shared === 'object' && !Array.isArray(shared));
  for (const name of Object.keys(shared)) assert(!columns.includes(name));
  record[key] = expandRows(columns, rows).map(row => ({ ...shared, ...row }));
}

// Decode only the documented fields of this page, without consulting the
// input or another response. Reject conflicting forms instead of hiding them.
function restoreMatches(file) {
  if (!file?.matchGroups) return;
  assert(!Object.hasOwn(file, 'matches'));
  const hits = file.matchGroups.flatMap(group => {
    assert.deepEqual(Object.keys(group).sort(), ['lines', 'text']);
    assert.equal(typeof group.text, 'string');
    assert(!/[\r\n]/.test(group.text));
    assert(group.lines.length > 0);
    return group.lines.map((line, i) => {
      assert(Number.isSafeInteger(line) && line > 0);
      if (i) assert(line >= group.lines[i - 1]);
      return { line, text: group.text };
    });
  });
  // Sort is stable, so duplicates and ties retain group order.
  file.matches = hits
    .sort((a, b) => a.line - b.line)
    .map(hit => `${hit.line}:${hit.text}`);
  delete file.matchGroups;
}

function restoreWorkflows(data) {
  if (!Array.isArray(data.workflowRuns)) return;
  const sharedEvent = Object.hasOwn(data, 'event');
  if (sharedEvent) assert.equal(typeof data.event, 'string');
  data.workflowRuns = data.workflowRuns.map(run => {
    if (typeof run !== 'string') {
      assert(!sharedEvent);
      return run;
    }
    const separator = run.indexOf(': ');
    const end = separator < 0 ? run.length : separator;
    const tokens = run.slice(0, end).split(' ');
    const last = tokens.at(-1);
    if (last.startsWith('workflowName=')) {
      const name = last.slice('workflowName='.length);
      const keys = Object.keys(data.workflows).filter(
        k => data.workflows[k] === name
      );
      assert.equal(keys.length, 1);
      tokens[tokens.length - 1] = 'workflow=' + keys[0];
    }
    if (sharedEvent) {
      assert(tokens.length >= 4 && !tokens.some(t => t.startsWith('event=')));
      tokens.splice(4, 0, 'event=' + data.event);
    }
    return tokens.join(' ') + run.slice(end);
  });
  if (sharedEvent) delete data.event;
}

function restorePreview(selection) {
  if (!selection?.shared) return;
  assert.deepEqual(Object.keys(selection.shared), ['question']);
  assert.equal(typeof selection.shared.question, 'string');
  const resources = Object.keys(selection.resources);
  assert(resources.length > 1);
  assert.deepEqual(resources.sort(), Object.keys(selection.captured).sort());
  for (const key of resources) {
    const capture = selection.captured[key];
    assert(!Object.hasOwn(capture, 'question'));
    capture.question = selection.shared.question;
  }
  delete selection.shared;
}

function restoreResult(tool, d) {
  if (!d) return;
  if (['localSearch', 'structureSearch', 'lspSearch'].includes(tool))
    for (const file of d.files ?? []) restoreMatches(file);
  if (tool === 'ghSearchHistory') restoreWorkflows(d);
  if (tool === 'clasify') restorePreview(d.preview?.selection);
  if (tool === 'localFetch' || tool === 'ghGetFileContent')
    restoreRead(tool, d);
  if (tool === 'ghGetHistoryItem') {
    restoreTable(d, 'jobs');
    restoreTable(d, 'files');
    const sections = ['files', 'comments', 'reviewComments', 'reviews', 'commits'];
    for (const key of ['pullRequests', 'commits', 'issues'])
      for (const item of d[key] ?? [])
        for (const section of sections) restoreTable(item, section);
  }
  if (tool === 'securityCheck') {
    for (const item of d.advisories ?? []) {
      restoreTable(item, 'credits');
      restoreTable(item, 'references');
    }
  }
  if (tool === 'artifactSearch')
    for (const item of d.artifacts ?? []) restoreTable(item, 'advisories');
  if (
    (tool === 'graphQuery' || (tool === 'ghSearchHistory' && d.alerts)) &&
    d.columns
  ) {
    const key = tool === 'graphQuery' ? 'rows' : 'alerts';
    d[key] = expandRows(d.columns, d[key]);
    delete d.columns;
  }
  if (tool === 'ghSearchCode' && d.paths) {
    assert(!Object.hasOwn(d, 'files'));
    d.files = d.paths.map(path => ({ path }));
    delete d.paths;
  }
  if (tool === 'ghSearchHistory') {
    for (const [titles, list] of [
      ['issueTitles', 'issues'],
      ['prTitles', 'pullRequests'],
    ]) {
      if (!d[titles]) continue;
      assert(!Object.hasOwn(d, list));
      d[list] = d[titles].map(title => {
        assert.match(title, /^[0-9]+: /);
        return title.replace(/^([0-9]+): /, '$1 - -: ');
      });
      delete d[titles];
    }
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
}

function restorePullRequest(reply) {
  const fields = reply?.shared?.pullRequest;
  if (!fields) return;
  assert(reply.results.length > 1 && Object.keys(fields).length);
  for (const row of reply.results) {
    assert(!Object.hasOwn(row, 'status'));
    const prs = row.data.pullRequests;
    assert(Array.isArray(prs) && prs.length === 1);
    for (const key of Object.keys(fields)) assert(!Object.hasOwn(prs[0], key));
    Object.assign(prs[0], fields);
  }
  delete reply.shared.pullRequest;
  if (!Object.keys(reply.shared).length) delete reply.shared;
}

export function evidence(tool, reply, input) {
  if (tool === 'ghGetHistoryItem') restorePullRequest(reply);
  restoreResult(tool, reply?.data);
  for (const row of reply?.results ?? []) restoreResult(tool, row.data);
  if (!reply || !Object.hasOwn(reply, 'data')) return reply;
  const { data: d, ...envelope } = reply;
  assert(!Object.hasOwn(envelope, 'results'));
  assert(d && typeof d === 'object' && !Array.isArray(d));
  if (tool === 'ghStructure' && (d.entries || d.files)) {
    const tree = input?.queries?.[0];
    // Only a complete, unpaged tree can omit totals and a matching full SHA.
    if (
      tree &&
      input.queries.length === 1 &&
      !input.cursor &&
      (!tree.operation || tree.operation === 'tree') &&
      !['rowOffset', 'walkOffset', 'materializeOffset'].some(key =>
        Object.hasOwn(tree, key)
      ) &&
      Object.keys(envelope).length === 0 &&
      Object.keys(d).every(key =>
        ['files', 'entries', 'path', 'ref', 'commitSha', 'summary'].includes(
          key
        )
      ) &&
      (d.entries || d.path === tree.path)
    ) {
      const omitted = !Object.hasOwn(d, 'summary');
      if (omitted) {
        if (d.entries) d.entries.forEach(assertChild);
        else if (d.files.length === 1 && typeof d.files[0] === 'string') {
          assert(!Object.hasOwn(d, 'path'));
          assertChild(d.files[0]);
        }
        d.summary = totals(d.entries ?? d.files.flatMap(treeNames));
      }
      if (
        (omitted || d.entries) &&
        !Object.hasOwn(d, 'commitSha') &&
        /^[a-f0-9]{40}$/i.test(tree.ref)
      )
        d.commitSha = tree.ref;
    }
    if (d.entries) {
      assert(!Object.hasOwn(d, 'files') && typeof d.path === 'string');
      d.files =
        d.entries.length === 1 && typeof d.entries[0] === 'string'
          ? [d.path + '/' + d.entries[0]]
          : [{ [d.path + '/']: d.entries }];
      delete d.entries;
    }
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
  return { results: [{ index: 0, data: d }], ...envelope };
}
