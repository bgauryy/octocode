// Private per-agent coordinate sets. Only counts leave the trace reader.

const pinned = value =>
  typeof value === 'string' && /^[a-f0-9]{40}$/i.test(value);
function identity(query, path, sha) {
  if (
    !pinned(sha) ||
    ![query?.owner, query?.repo, path].every(
      value => typeof value === 'string' && value
    )
  )
    return undefined;
  return JSON.stringify([
    query.owner.toLowerCase(),
    query.repo.toLowerCase(),
    path,
    sha.toLowerCase(),
  ]);
}

// Only delivered rows count. Headers, gaps and requested ranges prove no lines.
function numbers(content) {
  if (typeof content !== 'string') return undefined;
  const rows = content.split('\n');
  if (/^\[(?:outline(?:: top level)?|hits)\]$/.test(rows[0])) {
    const end = rows.indexOf('--');
    if (end < 0) return undefined;
    rows.splice(0, end + 1);
  }
  const lines = [];
  for (const row of rows) {
    if (!row || row === '--') continue;
    const n = Number(/^(\d+)[:-]/.exec(row)?.[1]);
    if (!Number.isSafeInteger(n) || n <= (lines.at(-1) ?? 0)) return undefined;
    lines.push(n);
  }
  return lines;
}

function source(state, query, data) {
  const { counts, seen, runs } = state;
  if (data.minified === true) {
    counts.minified++;
    return;
  }
  if (query?.view === 'symbols' && !data.viewFallback) return;
  const key = identity(query, query?.path, data.commitSha ?? query?.ref);
  const lines = numbers(data.hits ?? data.content);
  if (
    !key ||
    !lines?.length ||
    data.pagination?.unit === 'bytes' ||
    (data.path != null && data.path !== query.path) ||
    (pinned(query.ref) &&
      query.ref.toLowerCase() !== (data.commitSha ?? query.ref).toLowerCase())
  ) {
    counts.unresolvedReads++;
    return;
  }
  let start = lines[0];
  for (const [index, line] of lines.entries()) {
    const coord = `${key}:${line}`;
    if (seen.has(coord)) counts.overlappingLines++;
    seen.add(coord);
    if (lines[index + 1] === line + 1) continue;
    const span = `${key}:${start}-${line}`;
    counts.spans++;
    if (runs.has(span)) counts.exactRereads++;
    runs.add(span);
    start = lines[index + 1];
  }
}

// Validate both hunk lengths before accepting coordinates. A patch fragment
// may begin mid-hunk, so never infer coordinates from a file-level offset.
function parsePatch(text) {
  const sides = [[], []];
  let start, remaining;
  for (const row of text.split('\n')) {
    if (!row || row === '\\ No newline at end of file') continue;
    const header = /^@@ -(\d+)(?:,(\d+))? \+(\d+)(?:,(\d+))? @@/.exec(row);
    if (header) {
      if (remaining?.some(Boolean)) return undefined;
      start = [Number(header[1]), Number(header[3])];
      remaining = [Number(header[2] ?? 1), Number(header[4] ?? 1)];
      continue;
    }
    // MCP prefixes patch rows with the head coordinate, or the old
    // coordinate for deletions. Cross-check the prefix against the hunk.
    const numbered = /^(\d+)[ \t]([-+ ])/.exec(row);
    const sign = numbered?.[2] ?? row[0];
    if (!start || ![' ', '+', '-'].includes(sign)) return undefined;
    if (numbered && Number(numbered[1]) !== start[sign === '-' ? 0 : 1])
      return undefined;
    for (const side of [0, 1]) {
      if (sign === (side === 0 ? '+' : '-')) continue;
      const line = start[side]++;
      if (!Number.isSafeInteger(line) || line < 1 || --remaining[side] < 0)
        return undefined;
      sides[side].push(line);
    }
  }
  if (remaining && !remaining.some(Boolean)) return sides;
  return undefined;
}

// Read only the columns needed for patch attribution. A short row omits
// trailing facts. Never infer a path or a revision from a different row.
function patchFiles(files) {
  if (Array.isArray(files)) return files;
  if (!Array.isArray(files?.columns) || !Array.isArray(files.rows)) return [];
  const { columns, rows, shared } = files;
  return rows.filter(Array.isArray).map(row => ({
    path: row[columns.indexOf('path')] ?? shared?.path,
    previousPath: row[columns.indexOf('previousPath')] ?? shared?.previousPath,
    patch: row[columns.indexOf('patch')] ?? shared?.patch,
  }));
}

function history(state, query, data) {
  // A PR target tip need not be the merge base. A merge commit can have
  // multiple parents. Leave uncertain sides out and disclose the gap.
  const parent =
    data.parentCommitShas?.length === 1
      ? data.parentCommitShas[0]
      : data.mergeBaseCommitSha;
  for (const file of patchFiles(data.files)) {
    if (typeof file?.patch !== 'string') continue;
    const sides = parsePatch(file.patch);
    const keys = [
      identity(query, file.previousPath ?? file.path, parent),
      identity(query, file.path, data.commitSha ?? data.headCommitSha),
    ];
    let unresolved = !sides;
    for (const [side, lines] of (sides ?? []).entries()) {
      if (!keys[side]) {
        if (lines.length) unresolved = true;
        continue;
      }
      for (const line of lines)
        state.patches.add(`${keys[side]}:${String(line)}`);
    }
    if (unresolved) state.counts.unresolvedPatches++;
  }
}

export function sessionOverlap() {
  const counts = {
    defaultView: 0,
    contentView: 0,
    compactView: 0,
    autoView: 0,
    symbolsView: 0,
    minified: 0,
    unresolvedReads: 0,
    spans: 0,
    exactRereads: 0,
    uniqueLines: 0,
    overlappingLines: 0,
    patchLines: 0,
    patchOverlap: 0,
    unresolvedPatches: 0,
  };
  const state = {
    counts,
    seen: new Set(),
    runs: new Set(),
    patches: new Set(),
  };
  let previous = { ...counts };
  function record(item, reply) {
    const read = item.tool === 'ghGetFileContent';
    if (!read && item.tool !== 'ghGetHistoryItem') return;
    const queries = Array.isArray(item.arguments?.queries)
      ? item.arguments.queries
      : [];
    if (read)
      for (const q of queries) {
        const field = `${q?.view ?? 'default'}View`;
        if (Object.hasOwn(counts, field)) counts[field]++;
      }
    if (item.status !== 'completed' || item.error || item.result?.isError)
      return;
    try {
      reply ??= JSON.parse(item.result.content.map(part => part.text).join(''));
    } catch {
      if (read) counts.unresolvedReads++;
      return;
    }
    const results = Array.isArray(reply?.results)
      ? reply.results
      : [{ ...reply, index: 0 }];
    for (const result of results) {
      if (!result || result.error || result.status === 'error') continue;
      const data = { ...reply?.shared?.data, ...result.data };
      const query = queries[result.index ?? (queries.length === 1 ? 0 : -1)];
      if (read) {
        const { owner, repo, ref } = item.arguments ?? {};
        source(state, { owner, repo, ref, ...query }, data);
      } else {
        history(state, query, data);
        if (Array.isArray(data.pullRequests))
          for (const pr of data.pullRequests)
            if (pr)
              history(state, query, { ...reply.shared?.pullRequest, ...pr });
        if (Array.isArray(data.commits))
          for (const commit of data.commits)
            if (commit) history(state, query, commit);
      }
    }
  }
  function finish() {
    counts.uniqueLines = state.seen.size;
    counts.patchLines = state.patches.size;
    counts.patchOverlap = state.seen.intersection(state.patches).size;
    const delta = Object.fromEntries(
      Object.entries(counts).map(([name, n]) => [name, n - previous[name]])
    );
    previous = { ...counts };
    return delta;
  }
  return { record, finish };
}

export function measure(trace) {
  const overlap = sessionOverlap();
  for (const { type, item } of trace) {
    if (
      type === 'item.completed' &&
      item?.type === 'mcp_tool_call' &&
      item.server === 'source'
    )
      overlap.record(item);
  }
  return overlap.finish();
}
