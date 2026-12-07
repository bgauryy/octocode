import assert from 'node:assert/strict';
import { spawn, spawnSync } from 'node:child_process';
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join, resolve } from 'node:path';
import test from 'node:test';
import { fileURLToPath } from 'node:url';
import { normalizeSpec, pathsOverlap } from '../workboard.mjs';

const __dirname = dirname(fileURLToPath(import.meta.url));
const SCRIPT = resolve(__dirname, '..', 'workboard.mjs');

function runCli(args) {
  const res = spawnSync(process.execPath, [SCRIPT, ...args], { encoding: 'utf8' });
  let body = null;
  try {
    body = res.stdout.trim() ? JSON.parse(res.stdout.trim().split('\n').at(-1)) : null;
  } catch {
    body = null;
  }
  return { status: res.status, stdout: res.stdout, body };
}

test('normalizeSpec and pathsOverlap expand brace groups and directory prefixes', () => {
  const expanded = normalizeSpec(
    '`crates/tiny-app/src/{terminal.rs, term_view.rs}`, LSP parts of `app.rs`, new `lsp_popup.rs`, crates/tiny-lsp/ (hover)',
  );
  assert.deepEqual(expanded, [
    'crates/tiny-app/src/terminal.rs',
    'crates/tiny-app/src/term_view.rs',
    'app.rs',
    'lsp_popup.rs',
    'crates/tiny-lsp',
  ]);
  assert.equal(pathsOverlap('crates/tiny-lsp', 'crates/tiny-lsp/src/lib.rs'), true);
  assert.equal(pathsOverlap('crates/tiny-app/src/terminal.rs', 'terminal.rs'), true);
  assert.equal(pathsOverlap('crates/tiny-git', 'crates/tiny-lsp'), false);
});

test('init -> claim -> conflict -> release -> validate lifecycle', () => {
  const dir = mkdtempSync(join(tmpdir(), 'workboard-test-'));
  try {
    const board = join(dir, 'WORKBOARD.md');

    const initRes = runCli(['init', '--file', board, '--workspace', 'tinyvscode']);
    assert.equal(initRes.status, 0);
    assert.equal(initRes.body.created, true);

    const claimA = runCli([
      'claim',
      '--file',
      board,
      '--peer',
      'cursor/terminal',
      '--paths',
      'crates/tiny-app/src/{terminal.rs,term_view.rs}',
      '--why',
      'Split terminal view',
    ]);
    assert.equal(claimA.status, 0);
    assert.equal(claimA.body.claimed.length, 2);

    const conflict = runCli([
      'claim',
      '--file',
      board,
      '--peer',
      'claude/ui',
      '--paths',
      'crates/tiny-app/src/terminal.rs',
      '--why',
      'Touch terminal',
    ]);
    assert.equal(conflict.status, 1);
    assert.equal(conflict.body.conflicts[0].holder, 'cursor/terminal');

    const releaseA = runCli([
      'release',
      '--file',
      board,
      '--peer',
      'cursor/terminal',
      '--note',
      '148/148 tests green',
    ]);
    assert.equal(releaseA.status, 0);
    assert.equal(releaseA.body.remainingActiveClaims, 0);

    const valid = runCli(['validate', '--file', board]);
    assert.equal(valid.status, 0);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test('inbox messages, peer review reflection, approval guard, and verified learnings', () => {
  const dir = mkdtempSync(join(tmpdir(), 'workboard-inbox-'));
  try {
    const board = join(dir, 'WORKBOARD.md');
    runCli(['init', '--file', board, '--workspace', 'demo']);

    const rev = runCli([
      'msg',
      '--file',
      board,
      '--from',
      'claude/lsp',
      '--to',
      'cursor/terminal',
      '--kind',
      'review',
      '--msg',
      'term_image.rs:1012: history_size caps at max_scrollback -> track Line(0) row ptr',
    ]);
    assert.equal(rev.status, 0);
    assert.equal(rev.body.id, 'm1');

    const appr = runCli([
      'msg',
      '--file',
      board,
      '--from',
      'cursor/terminal',
      '--to',
      'owner',
      '--kind',
      'approval',
      '--msg',
      'Raise release ceiling by 64 KiB?',
    ]);
    assert.equal(appr.status, 0);
    assert.equal(appr.body.id, 'm2');

    const statusTerm = runCli(['status', '--file', board, '--peer', 'cursor/terminal']);
    assert.equal(statusTerm.status, 0);
    assert.equal(statusTerm.body.unreadInbox.length, 1);
    assert.equal(statusTerm.body.unreadInbox[0].id, 'm1');

    const resReview = runCli([
      'resolve',
      '--file',
      board,
      '--id',
      'm1',
      '--peer',
      'cursor/terminal',
      '--note',
      'Added Line(0) ptr check + rotation test',
    ]);
    assert.equal(resReview.status, 0);
    assert.equal(resReview.body.remainingInbox, 1);

    const peerResolveApproval = runCli([
      'resolve',
      '--file',
      board,
      '--id',
      'm2',
      '--peer',
      'cursor/terminal',
      '--note',
      'self-approved',
    ]);
    assert.equal(peerResolveApproval.status, 1);

    const humanResolveApproval = runCli([
      'resolve',
      '--file',
      board,
      '--id',
      'm2',
      '--peer',
      'owner',
      '--human',
      '--note',
      'Keep ceiling at 10.5 MiB',
    ]);
    assert.equal(humanResolveApproval.status, 0);
    assert.equal(humanResolveApproval.body.remainingInbox, 0);

    const l1 = runCli([
      'learn',
      '--file',
      board,
      '--peer',
      'cursor/terminal',
      '--scope',
      'Cargo.toml',
      '--lesson',
      'Mixed opt-level blocks fat LTO -> keep uniform opt-level="s"',
      '--proof',
      '11.69 MB -> 9.16 MB release build',
    ]);
    assert.equal(l1.status, 0);
    assert.equal(l1.body.totalLearnings, 1);

    const l2 = runCli([
      'learn',
      '--file',
      board,
      '--peer',
      'cursor/terminal',
      '--scope',
      'Cargo.toml',
      '--supersede',
      'fat LTO',
      '--lesson',
      'Uniform opt-level="s" + fat LTO keeps release binary under 9.5 MiB',
      '--proof',
      'scripts/budget.sh 9,327,200 B',
    ]);
    assert.equal(l2.status, 0);
    assert.equal(l2.body.replaced, 1);
    assert.equal(l2.body.totalLearnings, 1);

    const valid = runCli(['validate', '--file', board]);
    assert.equal(valid.status, 0);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test('slot enforces concurrency cap, shares thread env vars, and cleans up ## Slots', async () => {
  const dir = mkdtempSync(join(tmpdir(), 'workboard-slot-'));
  try {
    const board = join(dir, 'WORKBOARD.md');
    runCli(['init', '--file', board, '--workspace', 'slot-demo']);

    const envRes = spawnSync(
      process.execPath,
      [
        SCRIPT,
        'slot',
        '--file',
        board,
        '--peer',
        'cursor/build',
        '--kind',
        'build',
        '--max',
        '2',
        '--',
        process.execPath,
        '-e',
        'process.stdout.write(JSON.stringify({ jobs: process.env.CARGO_BUILD_JOBS, held: process.env.WORKBOARD_SLOT_HELD_BUILD }))',
      ],
      { encoding: 'utf8' },
    );
    assert.equal(envRes.status, 0);
    const parsed = JSON.parse(envRes.stdout);
    assert.equal(parsed.held, '1');
    assert.ok(Number(parsed.jobs) >= 1);

    const holder = spawn(
      process.execPath,
      [
        SCRIPT,
        'slot',
        '--file',
        board,
        '--peer',
        'claude/heavy',
        '--kind',
        'regen',
        '--max',
        '1',
        '--',
        process.execPath,
        '-e',
        'setTimeout(() => {}, 600)',
      ],
      { stdio: 'ignore' },
    );

    await new Promise((r) => setTimeout(r, 120));

    const blocked = runCli([
      'slot',
      '--file',
      board,
      '--peer',
      'cursor/waiter',
      '--kind',
      'regen',
      '--max',
      '1',
      '--timeout-ms',
      '100',
      '--',
      process.execPath,
      '-e',
      'process.exit(0)',
    ]);
    assert.equal(blocked.status, 1);
    assert.match(blocked.body.error, /Timed out waiting for regen slot/);

    await new Promise((resolveExit) => holder.on('exit', resolveExit));

    const afterMd = readFileSync(board, 'utf8');
    assert.match(afterMd, /`regen` \(0\/1\)/);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test('compact strips stale free claims, closed queue rows, and excess log lines', () => {
  const dir = mkdtempSync(join(tmpdir(), 'workboard-compact-'));
  try {
    const board = join(dir, 'WORKBOARD.md');
    runCli(['init', '--file', board, '--workspace', 'demo']);

    let raw = readFileSync(board, 'utf8');
    raw = raw.replace(
      '| Paths | Holder | Since | Intent |\n|---|---|---|---|',
      [
        '| Paths | Holder | Since | Intent |',
        '|---|---|---|---|',
        '| `src/old.rs` | peer/a | — | Finished, free |',
        '| `src/live.rs` | peer/b | 12:10 | Active refactor |',
      ].join('\n'),
    );
    raw = raw.replace(
      '- [ ] lead: Run final repository gates in `bench --quiet` once `## Claims` and `## Inbox` blockers are empty.',
      '- [x] peer/a: Old done item\n- [ ] lead: Run final repository gates in `bench --quiet` once `## Claims` and `## Inbox` blockers are empty.',
    );
    writeFileSync(board, raw, 'utf8');

    for (let i = 0; i < 8; i += 1) {
      runCli(['log', '--file', board, '--peer', 'peer/b', '--msg', `step ${i}`, '--max-log', '50']);
    }

    const compacted = runCli(['compact', '--file', board, '--max-log', '5']);
    assert.equal(compacted.status, 0);
    assert.equal(compacted.body.removedStaleClaims, 1);
    assert.equal(compacted.body.removedClosedQueue, 1);

    const afterValidate = runCli(['validate', '--file', board, '--max-log', '5']);
    assert.equal(afterValidate.status, 0);
    assert.equal(afterValidate.body.activeClaims, 1);
    assert.equal(afterValidate.body.logLines, 5);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});
