import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import test from 'node:test';
import { RATIO_METRICS, analyze, callExtension, coveredSeconds, failureCause, fieldChars, fitPrices, pairedRatio, pipeline, readMode, replyFailed, runMetrics, shellCall, tables } from './analyze.mjs';
import { HARNESS, codePoints, loadManifest, passPath, runPath, seeded } from './lib.mjs';
import { resentLines } from './resent.mjs';
import { roundIn, scratch, storeRun } from './testing.mjs';

const sum = values => values.reduce((total, value) => total + value, 0);

test('a paired ratio is the geometric mean, sits inside its interval, and is fixed by the seed', () => {
  const pairs = [[2, 1], [3, 1], [1, 2], [5, 4], [9, 4], [1, 1], [0, 3]];
  const stat = pairedRatio(pairs, seeded('s'));
  const usable = pairs.filter(([a, b]) => a > 0 && b > 0);
  assert.equal(stat.n, usable.length);
  assert.equal(stat.skipped, pairs.length - usable.length);
  assert.ok(Math.abs(stat.geomean - Math.exp(sum(usable.map(([a, b]) => Math.log(a / b))) / usable.length)) < 1e-12);
  assert.ok(stat.low <= stat.geomean && stat.geomean <= stat.high);
  assert.ok(stat.min <= stat.low && stat.high <= stat.max);
  assert.equal(stat.aLower + stat.bLower, usable.filter(([a, b]) => a !== b).length);
  assert.deepEqual(pairedRatio(pairs, seeded('s')), stat);
  assert.notDeepEqual([pairedRatio(pairs, seeded('t')).low, pairedRatio(pairs, seeded('t')).high], [stat.low, stat.high]);
  const flipped = pairedRatio(pairs.map(([a, b]) => [b, a]), seeded('s'));
  assert.ok(Math.abs(flipped.geomean * stat.geomean - 1) < 1e-9);
  const same = pairedRatio([[4, 2], [2, 1], [6, 3]], seeded('s'));
  assert.deepEqual([same.low, same.geomean, same.high].map(value => Number(value.toFixed(9))), [2, 2, 2]);
});

test('fitPrices recovers the prices that produced the costs', () => {
  const price = { input: 2e-6, cacheWrite: 4e-6, cacheRead: 1e-7, output: 1e-5 };
  const random = seeded('prices');
  const rows = Array.from({ length: 25 }, () => {
    const row = { input: Math.floor(random() * 50), cacheWrite: Math.floor(random() * 80_000), cacheRead: Math.floor(random() * 900_000), output: Math.floor(random() * 12_000) };
    return { ...row, cost: sum(Object.keys(price).map(key => price[key] * row[key])) };
  });
  const fit = fitPrices(rows);
  for (const key of Object.keys(price)) assert.ok(Math.abs(fit.perToken[key] / price[key] - 1) < 1e-6, key);
  assert.ok(fit.worstRelativeError < 1e-6);
  assert.equal(fitPrices(rows.slice(0, 2)), undefined);
});

test('field characters add up to the reply, whatever its shape', () => {
  const replies = [
    JSON.stringify({ results: [{ index: 0, data: { content: '1\ta😀\n2\tb', files: [{ path: 'a.ts', matches: ['3\tx', { line: 4, value: 'y' }] }], 'lib/core/': ['M +1 -1 a.js'] } }], next: { input: { cursor: 'c' } } }),
    '{"results":[]}',
    'not json at all é',
    '"a bare string"',
  ];
  for (const reply of replies) assert.equal(sum(Object.values(fieldChars(reply))), codePoints(reply));
  const fields = fieldChars(replies[0]);
  assert.equal(fields['results/*/data/content'], codePoints(JSON.stringify('1\ta😀\n2\tb')));
  assert.ok('results/*/data/{key}/*' in fields, 'a key that is data is not a field name');
  assert.deepEqual(Object.keys(fieldChars(replies[2])), ['(text)']);
});

test('a failed reply is recognized per arm kind, and refusals are told from errors', () => {
  const tool = text => ({ text, isError: false });
  assert.equal(replyFailed('mcp', tool('{"results":[{"index":0,"data":{"content":"1\\tx"}}]}')), false);
  const refused = tool('{"results":[{"index":0,"data":{"errorCode":"pathPolicyDenied","errorClass":"refused","error":"no"}}]}');
  const wrong = tool('{"results":[{"index":0,"data":{"errorCode":"notFound","errorClass":"correctInput","error":"no"}}]}');
  assert.equal(replyFailed('mcp', refused), true);
  assert.equal(replyFailed('mcp', tool('{"errorCode":"invalidInput","error":"bad"}')), true);
  assert.match(failureCause('mcp', refused), /^refused: pathPolicyDenied$/);
  assert.match(failureCause('mcp', wrong), /^error: notFound$/);
  assert.equal(replyFailed('shell', tool('{"errorCode":"x"}')), false, 'a shell arm fails by exit, status or refusal');
  // output.mcpResult yaml and text: the same rows, not JSON.
  const yamlRefused = tool('results:\n- index: 0\n  data:\n    errorCode: pathPolicyDenied\n    errorClass: refused\n');
  const yamlWrong = tool("error: 'queries.0: Missing'\nerrorCode: invalidInput\nerrorClass: correctInput\n");
  const yamlFine = tool('results:\n- index: 0\n  data:\n    content: |\n      1\terrorCode: x\n');
  assert.equal(replyFailed('mcp', yamlRefused), true);
  assert.equal(replyFailed('mcp', yamlWrong), true);
  assert.equal(replyFailed('mcp', yamlFine), false, 'a file line naming errorCode is content');
  assert.match(failureCause('mcp', yamlRefused), /^refused: pathPolicyDenied$/);
  assert.match(failureCause('mcp', yamlWrong), /^error: invalidInput$/);
  assert.equal(replyFailed('mcp', tool('src/a.ts\n# status: error\n# errorCode: notFound\n')), true);
  assert.match(failureCause('mcp', tool('src/a.ts\n# status: error\n# errorCode: notFound\n')), /^error: notFound$/);
  const cases = [
    [{ text: 'gh (read-only benchmark): refused: only read-only commands are allowed: pr create', isError: true }, /^refused: wrapper/],
    [{ text: "A variable in this command can't be checked before it runs", isError: true }, /^refused: host/],
    [{ text: 'gh: Not Found (HTTP 404)', isError: false }, /^error: HTTP 404$/],
    [{ text: 'Exit code 1\nnothing', isError: true }, /^error: exit 1$/],
  ];
  for (const [reply, cause] of cases) {
    assert.equal(replyFailed('shell', reply), true);
    assert.match(failureCause('shell', reply), cause);
  }
});

test('a shell call is named by its gh command and its filters; a file read by how it selects lines', () => {
  assert.deepEqual(pipeline(`gh api x --jq '.a | .b' | grep -n "a|b" | sed -n 1,5p`).map(stage => stage[0]), ['gh', 'grep', 'sed']);
  const read = shellCall(`gh api 'repos/o/r/contents/src/a.ts?ref=abc' -H 'Accept: application/vnd.github.raw' | grep -n foo | sed -n 1,9p`);
  assert.deepEqual(read, { tool: 'gh api repos/*/contents', filters: 'grep | sed', fileMode: 'filter (grep)' });
  assert.equal(shellCall('gh api repos/o/r/contents/a.ts --jq .content | base64 -d | sed -n 10,20p').fileMode, 'range (sed, head, tail)');
  assert.equal(shellCall('gh api repos/o/r/contents/a.ts').fileMode, 'whole');
  assert.deepEqual(shellCall('gh api -X GET search/code -f q=x'), { tool: 'gh api search/code', filters: '(none)', fileMode: undefined });
  assert.equal(shellCall('gh pr view 1 -R o/r --json files').tool, 'gh pr view');
  assert.equal(shellCall('for f in a b; do gh api x; done').tool, '(not a gh command)');
  // A shell arm that runs another command: its calls are named by that command and its first word.
  assert.deepEqual(shellCall(`octocode-mcp ghGetFileContent '{"queries":[{"path":"a.ts"}]}' | grep -n foo`, 'octocode-mcp'), { tool: 'octocode-mcp ghGetFileContent', filters: 'grep', fileMode: undefined });
  assert.equal(shellCall('octocode-mcp --help', 'octocode-mcp').tool, 'octocode-mcp --help');
  assert.equal(shellCall('gh api x', 'octocode-mcp').tool, '(not a octocode-mcp command)');
  assert.equal(readMode({ path: 'a' }), 'whole');
  assert.equal(readMode({ path: 'a', ranges: [{ startLine: 1, endLine: 5 }] }), 'ranges');
  assert.equal(readMode({ path: 'a', ranges: [{ startLine: 1, endLine: 5 }], block: true }), 'ranges + block');
  assert.equal(readMode({ path: 'a', matchString: 'x', block: true }), 'matchString + block');
  assert.equal(readMode({ path: 'a', view: 'symbols' }), 'view: symbols');
});

/** A round of two arms, two passes and three questions with known usage. */
function storedRound(dir) {
  const manifest = roundIn(dir, { passes: 2, compare: [['tool', 'gh']] });
  const content = JSON.stringify({ results: [{ index: 0, data: { content: '1\tfn a() {}\n2\tfn b() {}', totalLines: 2 } }] });
  const refused = JSON.stringify({ results: [{ index: 0, data: { errorCode: 'pathPolicyDenied', errorClass: 'refused', error: 'no' } }] });
  const price = { input: 2e-6, cacheWrite: 4e-6, cacheRead: 1e-7, output: 1e-5 };
  let n = 0;
  for (const pass of [1, 2]) {
    for (const id of manifest.sets.s.ids) {
      for (const arm of ['tool', 'gh']) {
        n += 1;
        const steps = arm === 'tool'
          ? [
              { input: 3, cacheWrite: 500 + n, cacheRead: 20_000, calls: [{ name: 'mcp__octocode__localFetch', input: { queries: [{ path: 'a.rs', ranges: [{ startLine: 1, endLine: 2 }] }, { path: 'b.rs' }] }, reply: content }, { name: 'mcp__octocode__localFetch', input: { queries: [{ path: '.git/config' }] }, reply: refused, isError: true }] },
              { input: 2, cacheWrite: 900 + 7 * n, cacheRead: 20_500, calls: [{ name: 'mcp__octocode__localFetch', input: { cursor: 'c1' }, reply: content }] },
              { input: 2, cacheWrite: 300, cacheRead: 21_400, output: 400 + n },
            ]
          : [
              { input: 3, cacheWrite: 400 + n, cacheRead: 4_000, calls: [{ name: 'Bash', input: { command: 'gh api repos/o/r/contents/a.rs | grep fn' }, reply: 'fn a() {}\nfn b() {}' }, { name: 'Bash', input: { command: 'gh pr create' }, reply: 'gh (read-only benchmark): refused: only read-only commands are allowed: pr create', isError: true }] },
              { input: 2, cacheWrite: 200 + 3 * n, cacheRead: 4_400, output: 300 + n },
            ];
        const usage = key => sum(steps.map(step => step[key] ?? 0));
        const cost = price.input * usage('input') + price.cacheWrite * usage('cacheWrite') + price.cacheRead * usage('cacheRead') + price.output * usage('output');
        storeRun(runPath(manifest, pass, 's', id, arm), { steps, cost });
      }
      const judge = path.join(passPath(manifest, pass), 'judge', `s-${id}`);
      fs.mkdirSync(judge, { recursive: true });
      fs.writeFileSync(path.join(judge, 'verdict.json'), JSON.stringify({ scores: { tool: 10, gh: id === 'Q3' ? 6 : 9 }, facts: { tool: ['right', 'right'], gh: ['right', id === 'Q3' ? 'wrong' : 'missing'] }, order: ['tool', 'gh'] }));
    }
  }
  return manifest;
}

test('tool latency is each call from its tool_use to its tool_result; parallel calls count once in tool time', () => {
  assert.equal(coveredSeconds([[0, 1000], [500, 1500], [3000, 3500]]), 2);
  assert.equal(callExtension({ queries: [{ path: '/c/rust/src/lib.RS' }] }), '.rs');
  assert.equal(callExtension({ queries: [{ uri: '/c/go/head.go' }] }), '.go');
  assert.equal(callExtension({ queries: [{ path: '/c/rust/src' }] }), undefined);
  const { dir, cleanup } = scratch('latency');
  try {
    const t = ms => new Date(Date.UTC(2026, 11, 2) + ms).toISOString();
    const use = (id, name, input, at) => JSON.stringify({ type: 'assistant', timestamp: t(at), message: { id: 'm1', usage: {}, content: [{ type: 'tool_use', id, name, input }] } });
    const result = (id, at) => JSON.stringify({ type: 'user', timestamp: t(at), message: { content: [{ type: 'tool_result', tool_use_id: id, content: [{ type: 'text', text: 'ok' }] }] } });
    fs.writeFileSync(path.join(dir, 'transcript.jsonl'), [
      JSON.stringify({ type: 'system', subtype: 'init', tools: [] }),
      use('a', 'mcp__octocode__lspSearch', { queries: [{ path: '/c/rust/src/lib.rs' }] }, 0),
      use('b', 'mcp__octocode__localSearch', { queries: [{ path: '/c/rust' }] }, 100),
      result('b', 600),
      result('a', 1500),
    ].join('\n'));
    fs.writeFileSync(path.join(dir, 'result.json'), JSON.stringify({ rc: 0, wall_s: 3, result: { usage: {} } }));
    fs.writeFileSync(path.join(dir, 'answer.md'), 'answer');
    const run = runMetrics(dir, 'mcp');
    assert.deepEqual(run.ledger.latency, { lspSearch: [1500], 'lspSearch .rs': [1500], localSearch: [500] });
    assert.equal(run.toolTime, 1.5);
  } finally {
    cleanup();
  }
});

test('analyze: totals are sums of runs, the ledger accounts for every character and token, ratios cover every pair', () => {
  const { dir, cleanup } = scratch('analyze');
  try {
    const manifest = storedRound(dir);
    const numbers = analyze(manifest);
    const group = numbers.groups.s;
    const runs = arm => Object.values(numbers.per).flatMap(entry => Object.values(entry.passes).map(pass => pass.arms[arm]));
    for (const arm of ['tool', 'gh']) {
      const s = group.arms[arm];
      assert.equal(s.n, manifest.passes * manifest.sets.s.ids.length);
      for (const [total, key] of [['calls', 'calls'], ['failed', 'failed'], ['charsTotal', 'chars'], ['newTotal', 'new'], ['cachedTotal', 'cached'], ['outputTotal', 'output'], ['modelCalls', 'modelCalls']]) assert.equal(s[total], sum(runs(arm).map(run => run[key])), `${arm} ${total}`);
      const ledger = s.ledger;
      assert.equal(sum(Object.values(ledger.tools).map(row => row.chars)), s.charsTotal, 'tools hold every reply character');
      assert.equal(sum(Object.values(ledger.fields).map(row => row.chars)), s.charsTotal, 'fields hold every reply character');
      assert.equal(sum(Object.values(ledger.tools).map(row => row.calls)), s.calls);
      assert.equal(ledger.failures.refusals + ledger.failures.errors, s.failed);
      assert.ok(Math.abs(ledger.newInputTokens.total - s.newTotal) <= 0.02 * s.newTotal, 'attributed new input is the provider total within 2%');
      assert.equal(ledger.newInputTokens.providerReported, s.newTotal);
      assert.equal(ledger.firstCallCachedTokens.median, runs(arm)[0].firstCallCacheRead);
      assert.ok(s.extraModelCall.withoutNewInput > 0 && s.extraModelCall.total >= s.extraModelCall.withoutNewInput);
      assert.ok(Math.abs(s.costSplit.newInput + s.costSplit.cachedReread + s.costSplit.output - s.cost) <= 0.02);
    }
    const tool = group.arms.tool.ledger;
    assert.equal(tool.cursor.calls, group.arms.tool.n);
    assert.equal(tool.fileReads.ranges.requests, group.arms.tool.n);
    assert.equal(tool.fileReads.whole.requests, 2 * group.arms.tool.n);
    assert.equal(tool.failures.refusals, group.arms.tool.n);
    assert.equal(group.arms.gh.ledger.failures.refusals, group.arms.gh.n);
    assert.equal(group.arms.gh.ledger.fileReads['filter (grep)'].requests, group.arms.gh.n);
    assert.equal(group.arms.gh.facts.wrong, manifest.passes);
    assert.equal(group.arms.tool.facts.allRight, group.arms.tool.n);
    assert.equal(group.arms.tool.vs_gh.won, manifest.passes, 'a gap of more than one point is a win');
    const ratio = group.ratios['tool/gh'];
    for (const [metric] of RATIO_METRICS) {
      assert.equal(ratio[metric].n, manifest.sets.s.ids.length, metric);
      assert.ok(ratio[metric].low <= ratio[metric].geomean && ratio[metric].geomean <= ratio[metric].high, metric);
    }
    assert.equal(ratio.cost.bLower, manifest.sets.s.ids.length);
    assert.deepEqual(Object.keys(group.perPass), ['1', '2']);
    assert.deepEqual(analyze(manifest), numbers, 'the same stored round gives the same numbers');
    assert.ok(Math.abs(numbers.prices.perMillion.cacheRead - 0.1) < 1e-3);
    const text = tables(numbers);
    assert.match(text, /### Ledger: tool/);
    assert.match(text, /Cost ratio per pass: pass 1 /);
  } finally {
    cleanup();
  }
});

/** Two questions, one pass: each arm's sessions on `hosts[arm]` (a version per question). */
function hostRound(dir, hosts) {
  const manifest = roundIn(dir, { ids: ['Q1', 'Q2'], compare: [['tool', 'gh']] });
  const content = JSON.stringify({ results: [{ index: 0, data: { content: '1:fn a() {}' } }] });
  const limited = JSON.stringify({ results: [{ index: 0, data: { errorCode: 'rateLimited', errorClass: 'transient', error: 'GitHub API rate limit exhausted; request not sent until the limit resets.', retryable: true } }] });
  manifest.sets.s.ids.forEach((id, at) => {
    // tool: Q1 has one rate-limited call among its replies; gh: Q2 timed out (rc 124).
    const toolReply = id === 'Q1' ? [{ name: 'mcp__octocode__ghSearchCode', input: { queries: [{ keywords: ['x'] }] }, reply: limited, isError: true }] : [];
    storeRun(runPath(manifest, 1, 's', id, 'tool'), { hostVersion: hosts.tool[at], cost: 0.01, steps: [{ input: 1, cacheWrite: 10, calls: [...toolReply, { name: 'mcp__octocode__localFetch', input: { queries: [{ path: 'a.rs' }] }, reply: content }] }, { input: 1, output: 5 }] });
    const ghReply = [{ name: 'Bash', input: { command: 'gh api search/code -f q=x' }, reply: id === 'Q2' ? 'gh: API rate limit exceeded for user ID 1. (HTTP 403)' : 'a.rs' }];
    storeRun(runPath(manifest, 1, 's', id, 'gh'), { hostVersion: hosts.gh[at], cost: 0.01, rc: id === 'Q2' ? 124 : 0, steps: [{ input: 1, cacheWrite: 10, calls: ghReply }, { input: 1, output: 5 }] });
  });
  return manifest;
}

test('a session ends without an answer when its answer is under 400 bytes, it stopped at end_turn and nothing was thought after the last reply', () => {
  const { dir, cleanup } = scratch('no-answer');
  try {
    const reply = { name: 'mcp__octocode__localFetch', input: { queries: [{ path: 'a.rs' }] }, reply: '{"results":[]}' };
    const announce = "I've read the code. I'm writing up the answer now.";
    const cases = [
      ['announces and stops', { answer: announce, stopReason: 'end_turn', steps: [{ thinking: true, calls: [reply] }, {}] }, true],
      ['thinks before its short final message', { answer: announce, stopReason: 'end_turn', steps: [{ calls: [reply] }, { thinking: true }] }, false],
      ['a full answer', { answer: 'x'.repeat(400), stopReason: 'end_turn', steps: [{ calls: [reply] }, {}] }, false],
      ['cut by the output limit', { answer: announce, stopReason: 'max_tokens', steps: [{ calls: [reply] }, {}] }, false],
      ['no stop reason stored', { answer: announce, steps: [{ calls: [reply] }, {}] }, false],
    ];
    for (const [name, run, expected] of cases) {
      const at = path.join(dir, name.replaceAll(' ', '-'));
      storeRun(at, run);
      assert.equal(runMetrics(at, 'mcp').noAnswer, expected, name);
    }
    const manifest = roundIn(path.join(dir, 'round'), { ids: ['Q1', 'Q2'] });
    for (const id of ['Q1', 'Q2']) for (const arm of ['tool', 'gh']) storeRun(runPath(manifest, 1, 's', id, arm), { ...cases[id === 'Q1' && arm === 'tool' ? 0 : 2][1], cost: 0.01 });
    const numbers = analyze(manifest);
    assert.equal(numbers.groups.s.arms.tool.noAnswer, 1);
    assert.equal(numbers.groups.s.arms.gh.noAnswer, 0);
    assert.match(tables(numbers), /\| Rate-limited sessions \| Timed out \(rc 124\) \| No answer \|/);
  } finally {
    cleanup();
  }
});

test('analyze: each arm states its sessions\' host version; a round on several versions says its ratios are not comparable', () => {
  const { dir, cleanup } = scratch('hosts');
  try {
    const mixed = analyze(hostRound(dir, { tool: ['2.1.336', '2.1.336'], gh: ['2.1.334', undefined] }));
    const arms = mixed.groups.s.arms;
    assert.deepEqual(arms.tool.hosts, { '2.1.336': 2 });
    assert.deepEqual(arms.gh.hosts, { '2.1.334': 1, unknown: 1 }, 'a session without the field is counted, not guessed');
    assert.deepEqual(mixed.hosts, { tool: { '2.1.336': 2 }, gh: { '2.1.334': 1, unknown: 1 } });
    assert.equal(mixed.mixedHosts, true);
    // A session with a rate-limited tool reply, and a session the runner stopped at its timeout (rc 124).
    assert.equal(arms.tool.rateLimited, 1);
    assert.equal(arms.gh.rateLimited, 1, 'a shell arm is rate-limited by GitHub\'s own message');
    assert.equal(arms.tool.timedOut, 0);
    assert.equal(arms.gh.timedOut, 1);
    const text = tables(mixed);
    const [title, blank, warning] = text.split('\n');
    assert.match(title, /^# .*: analysis$/);
    assert.equal(blank, '');
    assert.match(warning, /host versions differ/i);
    assert.match(warning, /tool 2\.1\.336 \(2\)/);
    assert.match(warning, /gh 2\.1\.334 \(1\), unknown \(1\)/);
    assert.match(warning, /not comparable/);
    assert.match(text, /\| Host \| Rate-limited sessions \| Timed out \(rc 124\) \| No answer \|/);
    assert.match(text, /\| tool \|[^\n]*\| 2\.1\.336 \(2\) \| 1 \| 0 \| 0 \|/);
    assert.match(text, /\| `gh` \|[^\n]*\| 2\.1\.334 \(1\), unknown \(1\) \| 1 \| 1 \| 0 \|/);

    const same = analyze(hostRound(path.join(dir, 'same'), { tool: ['2.1.336', '2.1.336'], gh: ['2.1.336', '2.1.336'] }));
    assert.equal(same.mixedHosts, false);
    assert.doesNotMatch(tables(same), /host versions differ/i);
    assert.match(tables(same), /\| tool \|[^\n]*\| 2\.1\.336 \(2\) \| 1 \| 0 \| 0 \|/);
  } finally {
    cleanup();
  }
});

test('analyze: per arm, the reply characters that resend source lines the session already received, in four classes', () => {
  const { dir, cleanup } = scratch('resent');
  try {
    const manifest = roundIn(dir, { ids: ['Q1'] });
    const sha = 'a'.repeat(40);
    const reply = rows => JSON.stringify({ results: rows.map((data, index) => ({ index, data })) });
    const fetch = (input, text) => ({ name: 'mcp__octocode__localFetch', input, reply: text });
    // A row of a read, as the share counts it: its JSON text and its separator.
    const chars = row => codePoints(JSON.stringify(row));
    const steps = [
      // (a) Two queries of one call overlap on line 5.
      { input: 1, calls: [fetch({ queries: [{ path: 'src/a.ts', ranges: [{ startLine: 4, endLine: 5 }] }, { path: 'src/a.ts', ranges: [{ startLine: 5, endLine: 6 }] }] }, reply([{ commitSha: sha, content: '4:four\n5:five' }, { commitSha: sha, content: '5:five\n6-six' }]))] },
      // (b) The same tool sends line 6 again; its outline lead and span row are no source lines.
      { input: 1, calls: [fetch({ queries: [{ path: 'src/a.ts', ranges: [{ startLine: 6, endLine: 7 }] }] }, reply([{ commitSha: sha, content: '[outline]\n1-9:function f\n--\n6:six\n7:seven' }]))] },
      // (c) A search row on line 4, read earlier by another tool; a call row spans lines and is no source line.
      { input: 1, calls: [{ name: 'mcp__octocode__localSearch', input: { queries: [{ path: 'src', matchString: ['four'] }] }, reply: reply([{ commitSha: sha, files: [{ path: 'src/a.ts', matches: ['4:four (in 0)', '1-9:function f (role reference)'] }] }]) }] },
      // (d) A cursor page of one walk sends line 2 of its first page again.
      { input: 1, calls: [fetch({ queries: [{ path: 'src/long.ts' }] }, JSON.stringify({ results: [{ index: 0, data: { commitSha: sha, content: '1:one\n2:two' } }], next: { tool: 'localFetch', input: { cursor: 'c1' } } }))] },
      { input: 1, calls: [fetch({ cursor: 'c1' }, reply([{ commitSha: sha, path: 'src/long.ts', content: '2:two\n3:three' }]))] },
      { input: 1, output: 5 },
    ];
    storeRun(runPath(manifest, 1, 's', 'Q1', 'tool'), { cost: 0.01, steps });
    storeRun(runPath(manifest, 1, 's', 'Q1', 'gh'), { cost: 0.01, steps: [{ input: 1, calls: [{ name: 'Bash', input: { command: 'gh api repos/o/r/contents/a.ts' }, reply: '4:four\n4:four' }] }, { input: 1, output: 5 }] });
    const numbers = analyze(manifest);
    const tool = numbers.groups.s.arms.tool.resent;
    const expected = { withinCall: chars('5:five'), sameTool: chars('6:six'), acrossTools: chars('4:four (in 0)'), walkPages: chars('2:two') };
    assert.equal(tool.measured, true);
    assert.deepEqual(tool.chars, { ...expected, any: Object.values(expected).reduce((a, b) => a + b, 0) });
    assert.equal(tool.replyChars, numbers.groups.s.arms.tool.charsTotal);
    for (const [key, value] of Object.entries(tool.chars)) assert.equal(tool.share[key], value / tool.replyChars, key);
    assert.deepEqual(numbers.groups.s.arms.gh.resent, { measured: false }, 'a shell arm has no numbered rows: not measured, not zero');
    // A tool arm whose replies number no line (v19's plain content) is not measured either.
    const unnumbered = resentLines([{ blocks: [{ type: 'tool_use', id: 'u', name: 'mcp__octocode__localFetch', input: { queries: [{ path: 'a.ts' }] } }], results: [{ id: 'u', text: reply([{ content: 'const a = 1;\nconst b = 2;' }]) }] }]);
    assert.equal(unnumbered.rows, 0);
    const text = tables(numbers);
    // Pages of one walk resent a line: a paging defect, said first.
    assert.match(text.split('\n')[2], /pages of one walk/i);
    assert.match(text.split('\n')[2], /tool/);
    assert.match(text, /\| Arm \| Reply characters \| Within one call \| Same tool, later call \| Across tools \| Pages of one walk \| Any \|/);
    assert.match(text, /\| `gh` \| [^\n]*not measured/);
    // Without a resent page line, the tables open as before.
    const paged = structuredClone(numbers);
    for (const group of Object.values(paged.groups)) group.arms.tool.resent.chars.walkPages = 0;
    assert.doesNotMatch(tables(paged), /pages of one walk resent/i);
    assert.match(text, /Non-cached \(new \+ out\)/);
    const armTool = numbers.groups.s.arms.tool;
    assert.equal(armTool.nonCachedTotal, armTool.newTotal + armTool.outputTotal);
    assert.equal(armTool.smartTokens.nonCached, armTool.nonCachedTotal);
    assert.equal(armTool.smartTokens.totalInclCache, armTool.nonCachedTotal + armTool.cachedTotal);
  } finally {
    cleanup();
  }
});
