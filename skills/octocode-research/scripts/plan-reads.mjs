#!/usr/bin/env node
// Offline planner for exact GitHub ranges. The server owns tool validation.
import { readFileSync } from 'node:fs';
import { isMainModule } from './lib/entrypoint.mjs';
import { fail } from './lib/fail.mjs';

const help = 'Pipe JSON {files:[{owner,repo,commitSha,path,want:[[first,last]],verified?:[[first,last]]}],maxQueries?,maxRanges?} to plan-reads.mjs. Output is an array of ghGetFileContent inputs.';
const positive = value => Number.isSafeInteger(value) && value > 0;

function fields(row, allowed) {
  if (!row || typeof row !== 'object' || Array.isArray(row) || Object.keys(row).some(k => !allowed.includes(k))) {
    throw Error(help);
  }
}

function addSpans(target, spans) {
  if (!Array.isArray(spans)) throw Error('Expected a list of inclusive line pairs.');
  for (const pair of spans) {
    if (!Array.isArray(pair) || pair.length !== 2 || !pair.every(positive) || pair[0] > pair[1]) {
      throw Error('Each span needs two positive line numbers in ascending order.');
    }
    target.push([...pair]);
  }
}

function merge(spans) {
  const result = [];
  for (const pair of spans.sort((a, b) => a[0] - b[0])) {
    const last = result.at(-1);
    if (last && pair[0] - 1 <= last[1]) last[1] = Math.max(last[1], pair[1]);
    else result.push(pair);
  }
  return result;
}

// Sweep the verified spans once. One verified span can cross several wanted gaps.
function unread({ want, verified }) {
  const known = merge(verified);
  const ranges = [];
  let i = 0;
  for (const [first, last] of merge(want)) {
    let startLine = first;
    while (i < known.length && known[i][0] <= last) {
      const [from, to] = known[i];
      if (from > startLine) ranges.push({ startLine, endLine: from - 1 });
      startLine = Math.max(startLine, to + 1);
      if (to >= last) break;
      i++;
    }
    if (startLine <= last) ranges.push({ startLine, endLine: last });
  }
  return ranges;
}

export function planReads(input) {
  fields(input, ['files', 'maxQueries', 'maxRanges']);
  const { files, maxQueries, maxRanges } = input;
  if (!Array.isArray(files) || !files.length || [maxQueries, maxRanges].some(v => v !== undefined && !positive(v))) {
    throw Error(help);
  }
  const sources = new Map();
  for (const file of files) {
    fields(file, ['owner', 'repo', 'commitSha', 'path', 'want', 'verified']);
    const { owner, repo, path, commitSha, want, verified = [] } = file;
    if (![owner, repo, path, commitSha].every(v => typeof v === 'string' && v.trim()) ||
        !/^[a-f0-9]{40}$/i.test(commitSha) || !want?.length) {
      throw Error('Each file needs an owner, repo, full GitHub commit SHA, path and wanted spans.');
    }
    const ref = commitSha.toLowerCase();
    const key = JSON.stringify([owner, repo, ref, path]);
    if (!sources.has(key)) sources.set(key, { owner, repo, ref, path, want: [], verified: [] });
    const source = sources.get(key);
    addSpans(source.want, want);
    addSpans(source.verified, verified);
  }
  const calls = [];
  for (const source of sources.values()) {
    const { owner, repo, ref, path } = source;
    const ranges = unread(source);
    const size = maxRanges ?? ranges.length;
    for (let i = 0; i < ranges.length; i += size) {
      if (!calls.length || calls.at(-1).queries.length === maxQueries) calls.push({ queries: [] });
      calls.at(-1).queries.push({ owner, repo, ref, path, view: 'content', ranges: ranges.slice(i, i + size) });
    }
  }
  return calls.map(call => {
    const { queries } = call;
    const { owner, repo, ref } = queries[0];
    if (queries.length === 1 || !queries.every(q => q.owner === owner && q.repo === repo && q.ref === ref)) {
      return call;
    }
    return { owner, repo, ref, queries: queries.map(({ path, view, ranges }) => ({ path, view, ranges })) };
  });
}

if (isMainModule(import.meta.url)) {
  if (process.argv[2] === '--help') console.log(help);
  else {
    if (process.argv.length !== 2) fail('invalidInput', help, 2);
    try {
      console.log(JSON.stringify(planReads(JSON.parse(readFileSync(0, 'utf8')))));
    } catch (error) {
      fail('invalidInput', error instanceof SyntaxError ? 'Expected JSON on stdin.' : error.message, 2);
    }
  }
}
