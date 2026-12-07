#!/usr/bin/env node
import { spawnSync } from 'node:child_process';
import {
  closeSync,
  existsSync,
  mkdirSync,
  openSync,
  readdirSync,
  readFileSync,
  renameSync,
  rmSync,
  statSync,
  unlinkSync,
  writeFileSync,
} from 'node:fs';
import { availableParallelism } from 'node:os';
import { basename, dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const __dirname = dirname(fileURLToPath(import.meta.url));
const TEMPLATE_PATH = resolve(__dirname, '..', 'assets', 'WORKBOARD.template.md');
const DEFAULT_MAX_LOG = 20;
const DEFAULT_MAX_LEARNINGS = 10;
const DEFAULT_MAX_LINES = 140;
const DEFAULT_SLOT_MAX = { build: 2, bench: 1, regen: 1 };
const VALID_KINDS = new Set(['question', 'blocker', 'handoff', 'review', 'approval']);
const THREAD_ENVS = ['CARGO_BUILD_JOBS', 'NEXTEST_TEST_THREADS', 'RUST_TEST_THREADS', 'RAYON_NUM_THREADS'];

const USAGE = `workboard.mjs — Atomic single-file multi-agent workboard, inbox, slot, and learnings CLI

Usage:
  node scripts/workboard.mjs <subcommand> [options] [-- <command> [args...]]

Subcommands:
  init       Create a lean workboard from assets/WORKBOARD.template.md if missing
  status     Inspect peers, slots, active claims, unread inbox items, learnings, and caps
  claim      Lock disjoint paths in ## Claims (fails on active peer overlap unless --force)
  release    Delete active ## Claims row(s) for --peer and prepend one ## Log free entry
  slot       Acquire a FIFO PID-tracked resource slot (build, bench, regen) and run -- <cmd>
  msg        Post an actionable message or peer review to ## Inbox (question|blocker|handoff|review|approval)
  resolve    Close an ## Inbox item by --id with a verification receipt (approval requires --human)
  learn      Record or supersede a verified repository trap/rule in ## Lessons (capped at 10)
  log        Prepend one single-line newest-first entry to ## Log (capped at --max-log)
  compact    Reap dead slot PIDs, strip stale claims, clear [x] queue items, trim lessons & log
  validate   Verify embedded rules, required sections, active-only claims, and size caps

Options:
  --file <path>            Workboard Markdown path (default: ./WORKBOARD.md)
  --workspace <name>       Workspace title for init (default: parent folder name)
  --peer <id>              Agent identifier <host>/<lane>
  --paths <csv>            Comma-separated file or directory paths (supports brace globs a/{b,c})
  --why <text>             Short claim intent (for claim)
  --scope <text>           Scope column for claim auto-registration or learn
  --contact <text>         Contact/lane column when auto-registering in ## Peers
  --force                  Allow claim even when another peer holds an overlapping path
  --note <text>            1-line verification receipt for release or resolve
  --kind <name>            Slot kind (build|bench|regen) or message kind (question|blocker|handoff|review|approval)
  --max <n>                Slot concurrency limit (defaults: build=2, bench=1, regen=1)
  --quiet                  For slot: also wait until all build slots are idle (0 active holders)
  --timeout-ms <n>         Max wait for slot acquisition in ms (default: 300000)
  --from <peer>            Sender peer ID for msg
  --to <peer>              Target peer ID (or * for broadcast) for msg or log
  --msg <text>             1-line body for msg or log
  --id <mN>                Inbox message ID for resolve (for example m1)
  --human                  Confirm human owner authorization when resolving an approval inbox item
  --lesson <text>          Verified cause -> rule statement for learn
  --proof <text>           Test name, command, or measurement proving learn
  --supersede <text>       Substring of an older ## Lessons row to replace
  --max-lessons <n>        Maximum ## Lessons rows to retain (default: 10)
  --max-log <n>            Maximum ## Log entries to retain (default: 20)
  --max-lines <n>          Maximum total file lines for validate (default: 140)
  --help                   Show this help text and exit 0

Outputs JSON to stdout (slot forwards child command stdio and exits with the child code).
Exit codes:
  0  Success
  1  Path conflict, missing file, validation failure, or child command failure
  2  Invalid CLI usage or unknown option
`;

function fail(code, error, extra = {}) {
  process.stdout.write(`${JSON.stringify({ ok: false, error, ...extra })}\n`);
  process.exit(code);
}

function ok(payload) {
  process.stdout.write(`${JSON.stringify({ ok: true, ...payload })}\n`);
  process.exit(0);
}

const KNOWN_FLAGS = new Set([
  '--file',
  '--workspace',
  '--peer',
  '--paths',
  '--why',
  '--scope',
  '--contact',
  '--force',
  '--note',
  '--kind',
  '--max',
  '--quiet',
  '--timeout-ms',
  '--from',
  '--to',
  '--msg',
  '--id',
  '--human',
  '--lesson',
  '--proof',
  '--supersede',
  '--max-lessons',
  '--max-log',
  '--max-lines',
  '--help',
]);
const BOOL_FLAGS = new Set(['--force', '--quiet', '--human', '--help']);
const SUBCOMMANDS = new Set([
  'init',
  'status',
  'claim',
  'release',
  'slot',
  'msg',
  'resolve',
  'learn',
  'log',
  'compact',
  'validate',
]);

function parseArgs(argv) {
  const dashDash = argv.indexOf('--');
  const ownArgs = dashDash >= 0 ? argv.slice(0, dashDash) : [...argv];
  const cmdArgs = dashDash >= 0 ? argv.slice(dashDash + 1) : [];

  if (ownArgs.length === 0 || (ownArgs.length === 1 && ownArgs[0] === '--help')) {
    process.stdout.write(USAGE);
    process.exit(0);
  }
  const sub = ownArgs[0].startsWith('--') ? null : ownArgs.shift();
  const opts = {};
  for (let i = 0; i < ownArgs.length; i += 1) {
    const token = ownArgs[i];
    if (!KNOWN_FLAGS.has(token)) fail(2, `Unknown option: ${token}`);
    if (BOOL_FLAGS.has(token)) {
      opts[token.slice(2)] = true;
    } else {
      const next = ownArgs[i + 1];
      if (next === undefined || next.startsWith('--')) fail(2, `Missing value for ${token}`);
      opts[token.slice(2)] = next;
      i += 1;
    }
  }
  if (opts.help) {
    process.stdout.write(USAGE);
    process.exit(0);
  }
  if (!sub || !SUBCOMMANDS.has(sub)) fail(2, `Unknown or missing subcommand: ${sub ?? '(none)'}`);
  return { sub, opts, cmdArgs };
}

function hhmm(now = new Date()) {
  return `${String(now.getHours()).padStart(2, '0')}:${String(now.getMinutes()).padStart(2, '0')}`;
}

function singleLine(text) {
  return String(text ?? '')
    .replace(/\r?\n+/g, ' ')
    .replace(/\|/g, '/')
    .replace(/\s+/g, ' ')
    .trim();
}

function splitOutsideBraces(raw) {
  const parts = [];
  let depth = 0;
  let cur = '';
  for (const ch of raw) {
    if (ch === '{') depth += 1;
    else if (ch === '}' && depth > 0) depth -= 1;
    if ((ch === ',' || ch === ';') && depth === 0) {
      if (cur.trim()) parts.push(cur.trim());
      cur = '';
    } else {
      cur += ch;
    }
  }
  if (cur.trim()) parts.push(cur.trim());
  return parts;
}

function expandBraces(token) {
  const match = token.match(/^(.*?)\{([^{}]+)\}(.*)$/);
  if (!match) return [token];
  const [, pre, inner, post] = match;
  return inner
    .split(',')
    .map((item) => item.trim())
    .filter(Boolean)
    .flatMap((item) => expandBraces(`${pre}${item}${post}`));
}

export function normalizeSpec(raw) {
  const cleaned = String(raw ?? '')
    .replace(/`/g, '')
    .replace(/\([^)]*\)/g, ' ');
  const out = [];
  for (const part of splitOutsideBraces(cleaned)) {
    for (const expanded of expandBraces(part)) {
      const stripped = expanded
        .trim()
        .replace(/^(?:new\s+|.*\bof\s+)/i, '')
        .replace(/^\.\//, '')
        .replace(/\/+$/, '');
      if (stripped && stripped !== '—' && stripped !== '-' && !/\s/.test(stripped)) out.push(stripped);
    }
  }
  return [...new Set(out)];
}

export function pathsOverlap(a, b) {
  if (a === b) return true;
  const aWild = a.endsWith('/*') ? a.slice(0, -2) : a;
  const bWild = b.endsWith('/*') ? b.slice(0, -2) : b;
  if (aWild === bWild) return true;
  if (bWild.startsWith(`${aWild}/`) || aWild.startsWith(`${bWild}/`)) return true;
  if (!aWild.includes('/') && basename(bWild) === aWild) return true;
  if (!bWild.includes('/') && basename(aWild) === bWild) return true;
  return false;
}

function isStaleClaim(since, intent) {
  const s = since.trim();
  if (s === '—' || s === '-') return true;
  const plain = intent.replace(/[*_`()]/g, ' ').trim();
  return /\b(?:finished|free|released|done\s+editing)\b/i.test(plain);
}

function parseTableRow(line) {
  const trimmed = line.trim();
  if (!trimmed.startsWith('|') || !trimmed.endsWith('|')) return null;
  const cells = trimmed
    .slice(1, -1)
    .split('|')
    .map((c) => c.trim());
  if (cells.every((c) => /^:?-{2,}:?$/.test(c))) return null;
  return cells;
}

function sectionKey(heading) {
  const lower = heading.toLowerCase();
  if (lower.startsWith('peers') || lower.startsWith('sessions')) return 'peers';
  if (lower.startsWith('slots')) return 'slots';
  if (lower.startsWith('claims')) return 'claims';
  if (lower.startsWith('inbox') || lower.startsWith('messages')) return 'inbox';
  if (lower.startsWith('contracts') || lower.startsWith('decisions')) return 'contracts';
  if (lower.startsWith('learnings') || lower.startsWith('lessons')) return 'learnings';
  if (lower.startsWith('queue') || lower.startsWith('open items')) return 'queue';
  if (lower.startsWith('log')) return 'log';
  return 'other';
}

function parseDataRows(lines) {
  const rows = [];
  let headerSeen = false;
  for (const line of lines) {
    const cells = parseTableRow(line);
    if (!cells) continue;
    if (!headerSeen) {
      headerSeen = true;
      continue;
    }
    rows.push(cells);
  }
  return rows;
}

export function parseBoard(markdown) {
  const lines = markdown.replace(/\r\n/g, '\n').split('\n');
  const sections = [];
  let current = { key: 'header', heading: null, start: 0, lines: [] };
  lines.forEach((line, idx) => {
    const m = line.match(/^##\s+(.+?)\s*$/);
    if (m) {
      sections.push(current);
      current = { key: sectionKey(m[1]), heading: line, start: idx, lines: [] };
    } else {
      current.lines.push(line);
    }
  });
  sections.push(current);

  const peers = [];
  const slots = [];
  const claims = [];
  const inbox = [];
  const contracts = [];
  const learnings = [];
  const queue = [];
  const log = [];

  for (const sec of sections) {
    if (sec.key === 'peers') {
      for (const c of parseDataRows(sec.lines)) {
        peers.push({ peer: c[0] ?? '', scope: c[1] ?? '', contact: c[2] ?? '' });
      }
    } else if (sec.key === 'slots') {
      for (const c of parseDataRows(sec.lines)) {
        const m = (c[0] ?? '').replace(/`/g, '').match(/^([a-z0-9_-]+)\s*(?:\((\d+)\/(\d+)\))?/i);
        const kind = m ? m[1].toLowerCase() : singleLine(c[0]);
        const used = m?.[2] ? Number(m[2]) : 0;
        const max = m?.[3] ? Number(m[3]) : DEFAULT_SLOT_MAX[kind] ?? 1;
        slots.push({ kind, used, max, holders: c[1] ?? '—', rule: c[2] ?? '' });
      }
    } else if (sec.key === 'claims') {
      for (const c of parseDataRows(sec.lines)) {
        const rawPaths = c[0] ?? '';
        const holder = c[1] ?? '';
        const since = c[2] ?? '';
        const intent = c[3] ?? '';
        claims.push({
          rawPaths,
          paths: normalizeSpec(rawPaths),
          holder,
          since,
          intent,
          stale: isStaleClaim(since, intent),
        });
      }
    } else if (sec.key === 'inbox') {
      for (const c of parseDataRows(sec.lines)) {
        const route = (c[1] ?? '').split('->').map((s) => s.trim());
        inbox.push({
          id: c[0] ?? '',
          from: route[0] ?? '',
          to: route[1] ?? '*',
          kind: (c[2] ?? 'question').replace(/`/g, '').trim(),
          message: c[3] ?? '',
        });
      }
    } else if (sec.key === 'contracts') {
      for (const c of parseDataRows(sec.lines)) {
        contracts.push({ owner: c[0] ?? '', item: c[1] ?? '', notes: c[2] ?? '' });
      }
    } else if (sec.key === 'learnings') {
      for (const c of parseDataRows(sec.lines)) {
        learnings.push({ scope: c[0] ?? '', lesson: c[1] ?? '', proof: c[2] ?? '' });
      }
    } else if (sec.key === 'queue') {
      for (const line of sec.lines) {
        const m = line.match(/^\s*-\s*(?:\[([ xX])\]\s*)?(.+)$/);
        if (m) queue.push({ done: (m[1] ?? '').toLowerCase() === 'x', text: m[2].trim(), raw: line });
      }
    } else if (sec.key === 'log') {
      for (const line of sec.lines) {
        if (line.trim()) log.push(line.trim().startsWith('-') ? line.trim() : `- ${line.trim()}`);
      }
    }
  }

  const headerSection = sections.find((s) => s.key === 'header');
  const hasRules = (headerSection?.lines.join('\n') ?? '').includes('Agent rules');
  return {
    lines,
    totalLines: markdown.replace(/\n$/, '').split('\n').length,
    sections,
    hasRules,
    peers,
    slots,
    claims,
    inbox,
    contracts,
    learnings,
    queue,
    log,
  };
}

function ensureSection(board, key, heading, headers, beforeKeys = ['queue', 'log']) {
  let sec = board.sections.find((s) => s.key === key);
  if (sec) return sec;
  sec = { key, heading: `## ${heading}`, start: 0, lines: [] };
  replaceTableRows(sec, headers, []);
  const idx = board.sections.findIndex((s) => beforeKeys.includes(s.key));
  if (idx >= 0) board.sections.splice(idx, 0, sec);
  else board.sections.push(sec);
  return sec;
}

function serializeBoard(sections) {
  const out = [];
  for (const sec of sections) {
    if (sec.heading !== null) out.push(sec.heading);
    out.push(...sec.lines);
  }
  return `${out.join('\n').replace(/\n+$/, '')}\n`;
}

function replaceTableRows(section, headers, rows) {
  section.lines = [
    '',
    `| ${headers.join(' | ')} |`,
    `|${headers.map(() => '---').join('|')}|`,
    ...rows.map((cols) => `| ${cols.join(' | ')} |`),
    '',
  ];
}

function replaceLogLines(section, entries, maxLog) {
  section.lines = ['', ...entries.slice(0, maxLog), ''];
}

function isPidAlive(pid) {
  if (!Number.isInteger(pid) || pid <= 0) return false;
  try {
    process.kill(pid, 0);
    return true;
  } catch (err) {
    return err?.code === 'EPERM';
  }
}

function sleepMs(ms) {
  Atomics.wait(new Int32Array(new SharedArrayBuffer(4)), 0, 0, ms);
}

function withFileLock(filePath, fn) {
  const lockPath = `${filePath}.lock`;
  mkdirSync(dirname(filePath), { recursive: true });
  const deadline = Date.now() + 3000;
  let acquired = false;
  while (!acquired) {
    try {
      const fd = openSync(lockPath, 'wx', 0o600);
      writeFileSync(fd, JSON.stringify({ pid: process.pid, time: Date.now() }));
      closeSync(fd);
      acquired = true;
    } catch (err) {
      if (err?.code !== 'EEXIST') throw err;
      try {
        const raw = JSON.parse(readFileSync(lockPath, 'utf8'));
        if (Date.now() - Number(raw.time || 0) > 10_000 || !isPidAlive(Number(raw.pid))) {
          unlinkSync(lockPath);
          continue;
        }
      } catch {
        try {
          if (Date.now() - statSync(lockPath).mtimeMs > 10_000) unlinkSync(lockPath);
        } catch {
          /* lock vanished */
        }
      }
      if (Date.now() >= deadline) fail(1, `Timed out waiting for workboard lock: ${lockPath}`);
      sleepMs(25);
    }
  }
  try {
    return fn();
  } finally {
    try {
      unlinkSync(lockPath);
    } catch {
      /* already removed */
    }
  }
}

function writeAtomic(filePath, content) {
  const tmpPath = `${filePath}.${process.pid}.tmp`;
  writeFileSync(tmpPath, content, 'utf8');
  renameSync(tmpPath, filePath);
}

function slotsDirOf(filePath) {
  return `${filePath}.slots`;
}

function inspectLiveSlots(filePath) {
  const dir = slotsDirOf(filePath);
  const byKind = new Map();
  if (!existsSync(dir)) return byKind;
  for (const name of readdirSync(dir)) {
    const full = join(dir, name);
    if (name.startsWith('wait-')) {
      try {
        const w = JSON.parse(readFileSync(full, 'utf8'));
        if (!isPidAlive(Number(w.pid))) unlinkSync(full);
      } catch {
        try { unlinkSync(full); } catch { /* gone */ }
      }
      continue;
    }
    const m = name.match(/^([a-z0-9_-]+)-(\d+)\.json$/i);
    if (!m) continue;
    try {
      const rec = JSON.parse(readFileSync(full, 'utf8'));
      if (!isPidAlive(Number(rec.pid))) {
        unlinkSync(full);
        continue;
      }
      const kind = m[1].toLowerCase();
      const arr = byKind.get(kind) ?? [];
      arr.push({ slot: Number(m[2]), peer: rec.peer, pid: rec.pid, max: rec.max, since: rec.since });
      byKind.set(kind, arr);
    } catch {
      try { unlinkSync(full); } catch { /* gone */ }
    }
  }
  return byKind;
}

function syncSlotsTable(board, filePath, overrideKind = null, overrideMax = null) {
  const live = inspectLiveSlots(filePath);
  const sec = board.sections.find((s) => s.key === 'slots');
  if (!sec) return live;
  const defaults = new Map([
    ['build', { max: 2, rule: 'Heavy compile, lint, or test suite (splits CPU threads across slots)' }],
    ['bench', { max: 1, rule: 'Quiet-machine benchmark, profiler, or live UI run (`--quiet` waits for `build = 0`)' }],
    ['regen', { max: 1, rule: 'Exclusive schema, contract, or lockfile regeneration' }],
  ]);
  const kinds = new Set([...defaults.keys(), ...board.slots.map((s) => s.kind), ...live.keys()]);
  if (overrideKind) kinds.add(overrideKind);

  const rows = [];
  for (const kind of kinds) {
    const existing = board.slots.find((s) => s.kind === kind);
    const active = live.get(kind) ?? [];
    const max =
      kind === overrideKind && overrideMax
        ? overrideMax
        : active[0]?.max ?? existing?.max ?? defaults.get(kind)?.max ?? 1;
    const rule = existing?.rule || defaults.get(kind)?.rule || 'Shared resource semaphore';
    const holders = active.length > 0 ? active.map((a) => `${a.peer} (pid ${a.pid})`).join(', ') : '—';
    rows.push([`\`${kind}\` (${active.length}/${max})`, holders, rule]);
  }
  replaceTableRows(sec, ['Kind (used/max)', 'Holders', 'Rule'], rows);
  return live;
}

function nextMessageId(board) {
  let maxId = 0;
  for (const item of board.inbox) {
    const m = item.id.match(/^m(\d+)$/i);
    if (m) maxId = Math.max(maxId, Number(m[1]));
  }
  for (const line of board.log) {
    for (const m of line.matchAll(/\bm(\d+)\b/g)) maxId = Math.max(maxId, Number(m[1]));
  }
  return `m${maxId + 1}`;
}

function inboxMatchesPeer(item, peer) {
  if (!peer) return true;
  const target = item.to.toLowerCase();
  const me = peer.toLowerCase();
  if (target === '*' || target === 'all' || target === me) return true;
  const parts = me.split('/');
  return parts.some((p) => p && target === p);
}

function findConflicts(claims, targetPaths, ignorePeer = null) {
  const conflicts = [];
  for (const claim of claims) {
    if (claim.stale) continue;
    if (ignorePeer && claim.holder === ignorePeer) continue;
    const hit = targetPaths.filter((tp) => claim.paths.some((cp) => pathsOverlap(tp, cp)));
    if (hit.length > 0) {
      conflicts.push({
        holder: claim.holder,
        claimedPaths: claim.rawPaths,
        since: claim.since,
        intent: claim.intent,
        overlapping: hit,
      });
    }
  }
  return conflicts;
}

function runSlotCommand(filePath, opts, cmdArgs) {
  const peer = singleLine(opts.peer);
  const kind = singleLine(opts.kind ?? 'build').toLowerCase();
  if (!peer) fail(2, 'slot requires --peer and -- <command>');
  if (cmdArgs.length === 0) fail(2, 'slot requires a command after -- (for example: -- cargo test)');
  const max = opts.max !== undefined ? Number.parseInt(opts.max, 10) : DEFAULT_SLOT_MAX[kind] ?? 1;
  const timeoutMs = opts['timeout-ms'] !== undefined ? Number.parseInt(opts['timeout-ms'], 10) : 300_000;
  if (!Number.isInteger(max) || max < 1) fail(2, '--max must be a positive integer');
  if (!Number.isInteger(timeoutMs) || timeoutMs < 50) fail(2, '--timeout-ms must be >= 50');

  const heldEnvKey = `WORKBOARD_SLOT_HELD_${kind.toUpperCase().replace(/[^A-Z0-9]/g, '_')}`;
  if (process.env[heldEnvKey] === '1') {
    const res = spawnSync(cmdArgs[0], cmdArgs.slice(1), { stdio: 'inherit', env: process.env });
    process.exit(res.status ?? 1);
  }

  const slotDir = slotsDirOf(filePath);
  mkdirSync(slotDir, { recursive: true });
  const ticketName = `wait-${kind}-${String(Date.now()).padStart(14, '0')}-${process.pid}.json`;
  const ticketPath = join(slotDir, ticketName);
  writeFileSync(ticketPath, JSON.stringify({ pid: process.pid, peer, kind, time: Date.now() }), { mode: 0o600 });

  let leasePath = null;
  const cleanup = () => {
    try { if (existsSync(ticketPath)) unlinkSync(ticketPath); } catch { /* gone */ }
    if (leasePath) {
      try { if (existsSync(leasePath)) unlinkSync(leasePath); } catch { /* gone */ }
      leasePath = null;
      if (existsSync(filePath)) {
        try {
          withFileLock(filePath, () => {
            const board = parseBoard(readFileSync(filePath, 'utf8'));
            syncSlotsTable(board, filePath, kind, max);
            writeAtomic(filePath, serializeBoard(board.sections));
          });
        } catch { /* best-effort board sync on signal */ }
      }
    }
    try {
      if (existsSync(slotDir) && readdirSync(slotDir).length === 0) rmSync(slotDir, { recursive: true });
    } catch { /* non-empty */ }
  };

  for (const sig of ['SIGINT', 'SIGTERM', 'SIGHUP']) {
    process.on(sig, () => {
      cleanup();
      process.exit(130);
    });
  }

  const deadline = Date.now() + timeoutMs;
  try {
    while (!leasePath) {
      const live = inspectLiveSlots(filePath);
      const buildBusy = Boolean(opts.quiet) && kind !== 'build' && (live.get('build')?.length ?? 0) > 0;

      const waiters = readdirSync(slotDir)
        .filter((n) => n.startsWith(`wait-${kind}-`))
        .sort();
      const firstInLine = waiters[0] === ticketName;

      if (!buildBusy && firstInLine) {
        for (let idx = 1; idx <= max; idx += 1) {
          const candidate = join(slotDir, `${kind}-${idx}.json`);
          try {
            const fd = openSync(candidate, 'wx', 0o600);
            writeFileSync(
              fd,
              JSON.stringify({ pid: process.pid, peer, kind, max, since: hhmm(), time: Date.now() }),
            );
            closeSync(fd);
            leasePath = candidate;
            try { unlinkSync(ticketPath); } catch { /* removed */ }
            break;
          } catch (err) {
            if (err?.code !== 'EEXIST') throw err;
          }
        }
      }

      if (leasePath) break;
      if (Date.now() >= deadline) {
        fail(1, `Timed out waiting for ${kind} slot (max ${max})`, {
          file: filePath,
          kind,
          max,
          active: live.get(kind) ?? [],
        });
      }
      sleepMs(50);
    }

    if (existsSync(filePath)) {
      withFileLock(filePath, () => {
        const board = parseBoard(readFileSync(filePath, 'utf8'));
        ensureSection(board, 'slots', 'Slots', ['Kind (used/max)', 'Holders', 'Rule'], ['claims', 'queue', 'log']);
        syncSlotsTable(board, filePath, kind, max);
        writeAtomic(filePath, serializeBoard(board.sections));
      });
    }

    const share = String(Math.max(1, Math.floor(availableParallelism() / max)));
    const childEnv = { ...process.env, [heldEnvKey]: '1' };
    for (const key of THREAD_ENVS) {
      if (!childEnv[key]) childEnv[key] = share;
    }

    const res = spawnSync(cmdArgs[0], cmdArgs.slice(1), { stdio: 'inherit', env: childEnv });
    cleanup();
    if (res.error) fail(1, `Failed to spawn ${cmdArgs[0]}: ${res.error.message}`);
    process.exit(res.status ?? 1);
  } finally {
    cleanup();
  }
}

function run() {
  const { sub, opts, cmdArgs } = parseArgs(process.argv.slice(2));
  const filePath = resolve(opts.file ?? 'WORKBOARD.md');
  const maxLog = opts['max-log'] !== undefined ? Number.parseInt(opts['max-log'], 10) : DEFAULT_MAX_LOG;
  const maxLearnings =
    opts['max-lessons'] !== undefined ? Number.parseInt(opts['max-lessons'], 10) : DEFAULT_MAX_LEARNINGS;
  const maxLines = opts['max-lines'] !== undefined ? Number.parseInt(opts['max-lines'], 10) : DEFAULT_MAX_LINES;
  if (!Number.isInteger(maxLog) || maxLog < 1) fail(2, '--max-log must be a positive integer');
  if (!Number.isInteger(maxLearnings) || maxLearnings < 1) fail(2, '--max-lessons must be a positive integer');
  if (!Number.isInteger(maxLines) || maxLines < 20) fail(2, '--max-lines must be an integer >= 20');

  if (sub === 'slot') return runSlotCommand(filePath, opts, cmdArgs);

  if (sub === 'init') {
    const ws = singleLine(opts.workspace ?? basename(dirname(filePath)) ?? 'workspace');
    return withFileLock(filePath, () => {
      if (existsSync(filePath)) {
        const board = parseBoard(readFileSync(filePath, 'utf8'));
        return ok({
          file: filePath,
          created: false,
          peers: board.peers.length,
          activeClaims: board.claims.filter((c) => !c.stale).length,
          openInbox: board.inbox.length,
          totalLines: board.totalLines,
        });
      }
      const tpl = readFileSync(TEMPLATE_PATH, 'utf8')
        .replace('<workspace>', ws)
        .replace('00:00 system: Initialized lean workboard.', `${hhmm()} system: Initialized lean workboard for ${ws}.`);
      writeAtomic(filePath, tpl);
      const board = parseBoard(tpl);
      return ok({ file: filePath, created: true, workspace: ws, totalLines: board.totalLines });
    });
  }

  if (!existsSync(filePath)) fail(1, `Workboard file does not exist: ${filePath}`, { file: filePath });

  if (sub === 'status') {
    const board = parseBoard(readFileSync(filePath, 'utf8'));
    const liveSlots = inspectLiveSlots(filePath);
    const targetPaths = opts.paths ? normalizeSpec(opts.paths) : [];
    const conflicts = targetPaths.length > 0 ? findConflicts(board.claims, targetPaths, opts.peer ?? null) : [];
    const activeClaims = board.claims.filter((c) => !c.stale);
    const staleClaims = board.claims.filter((c) => c.stale);
    const unreadInbox = opts.peer ? board.inbox.filter((m) => inboxMatchesPeer(m, opts.peer)) : board.inbox;
    const slotSummary = Object.fromEntries(
      ['build', 'bench', 'regen', ...liveSlots.keys()].map((k) => [k, liveSlots.get(k) ?? []]),
    );
    const payload = {
      file: filePath,
      peers: board.peers.length,
      slots: slotSummary,
      activeClaims,
      staleClaims: staleClaims.length,
      conflicts,
      openInbox: board.inbox.length,
      unreadInbox,
      learnings: board.learnings.length,
      openQueue: board.queue.filter((q) => !q.done).length,
      logLines: board.log.length,
      totalLines: board.totalLines,
      needsCompact:
        staleClaims.length > 0 ||
        board.learnings.length > maxLearnings ||
        board.log.length > maxLog ||
        board.totalLines > maxLines,
    };
    if (conflicts.length > 0) fail(1, 'Target paths overlap active peer claims', payload);
    return ok(payload);
  }

  if (sub === 'claim') {
    const peer = singleLine(opts.peer);
    const rawPaths = singleLine(opts.paths);
    const why = singleLine(opts.why);
    if (!peer || !rawPaths || !why) fail(2, 'claim requires --peer, --paths, and --why');
    const targetPaths = normalizeSpec(rawPaths);
    if (targetPaths.length === 0) fail(2, '--paths resolved to zero valid paths');

    return withFileLock(filePath, () => {
      const board = parseBoard(readFileSync(filePath, 'utf8'));
      const conflicts = findConflicts(board.claims, targetPaths, peer);
      if (conflicts.length > 0 && !opts.force) {
        fail(1, 'Target paths overlap active peer claims', { file: filePath, peer, conflicts });
      }
      const peersSec = board.sections.find((s) => s.key === 'peers');
      const claimsSec = board.sections.find((s) => s.key === 'claims');
      const logSec = board.sections.find((s) => s.key === 'log');
      if (!claimsSec || !logSec) fail(1, 'Workboard is missing ## Claims or ## Log section', { file: filePath });

      if (peersSec && !board.peers.some((p) => p.peer === peer)) {
        const nextPeers = [
          ...board.peers,
          { peer, scope: singleLine(opts.scope ?? rawPaths), contact: singleLine(opts.contact ?? peer) },
        ];
        replaceTableRows(
          peersSec,
          ['Peer', 'Scope', 'Contact / Lane'],
          nextPeers.map((p) => [p.peer, p.scope, p.contact]),
        );
      }

      const now = hhmm();
      const formattedPaths = targetPaths.map((p) => `\`${p}\``).join(', ');
      const kept = board.claims.filter(
        (c) => !(c.holder === peer && c.paths.every((cp) => targetPaths.some((tp) => pathsOverlap(cp, tp)))),
      );
      const nextClaims = [...kept, { rawPaths: formattedPaths, holder: peer, since: now, intent: why }];
      replaceTableRows(
        claimsSec,
        ['Paths', 'Holder', 'Since', 'Intent'],
        nextClaims.map((c) => [c.rawPaths, c.holder, c.since, c.intent]),
      );

      replaceLogLines(logSec, [`- ${now} ${peer}: claim (${targetPaths.join(', ')}) — ${why}`, ...board.log], maxLog);
      writeAtomic(filePath, serializeBoard(board.sections));
      return ok({
        file: filePath,
        peer,
        claimed: targetPaths,
        forced: Boolean(opts.force),
        unreadInbox: board.inbox.filter((m) => inboxMatchesPeer(m, peer)),
      });
    });
  }

  if (sub === 'release') {
    const peer = singleLine(opts.peer);
    if (!peer) fail(2, 'release requires --peer');
    const filterPaths = opts.paths ? normalizeSpec(opts.paths) : null;
    const note = singleLine(opts.note ?? 'checks green');

    return withFileLock(filePath, () => {
      const board = parseBoard(readFileSync(filePath, 'utf8'));
      const claimsSec = board.sections.find((s) => s.key === 'claims');
      const logSec = board.sections.find((s) => s.key === 'log');
      if (!claimsSec || !logSec) fail(1, 'Workboard is missing ## Claims or ## Log section', { file: filePath });

      const released = [];
      const kept = [];
      for (const claim of board.claims) {
        const matchPeer = claim.holder === peer;
        const matchPath =
          !filterPaths || claim.paths.some((cp) => filterPaths.some((fp) => pathsOverlap(cp, fp)));
        if (matchPeer && matchPath) released.push(...claim.paths);
        else kept.push(claim);
      }

      replaceTableRows(
        claimsSec,
        ['Paths', 'Holder', 'Since', 'Intent'],
        kept.map((c) => [c.rawPaths, c.holder, c.since, c.intent]),
      );
      const label = released.length > 0 ? released.join(', ') : filterPaths?.join(', ') || 'all';
      replaceLogLines(logSec, [`- ${hhmm()} ${peer}: free (${label}) — ${note}`, ...board.log], maxLog);
      writeAtomic(filePath, serializeBoard(board.sections));
      return ok({
        file: filePath,
        peer,
        released: [...new Set(released)],
        remainingActiveClaims: kept.filter((c) => !c.stale).length,
      });
    });
  }

  if (sub === 'msg') {
    const from = singleLine(opts.from ?? opts.peer);
    const to = singleLine(opts.to ?? '*');
    const kind = singleLine(opts.kind ?? 'question').toLowerCase();
    const message = singleLine(opts.msg);
    if (!from || !message) fail(2, 'msg requires --from (or --peer) and --msg');
    if (!VALID_KINDS.has(kind)) {
      fail(2, `--kind must be one of: ${[...VALID_KINDS].join(', ')}`);
    }

    return withFileLock(filePath, () => {
      const board = parseBoard(readFileSync(filePath, 'utf8'));
      const inboxSec = ensureSection(board, 'inbox', 'Inbox', ['ID', 'From -> To', 'Kind', 'Message']);
      const logSec = board.sections.find((s) => s.key === 'log');
      if (!logSec) fail(1, 'Workboard is missing ## Log section', { file: filePath });

      const id = nextMessageId(board);
      const nextInbox = [...board.inbox, { id, from, to, kind, message }];
      replaceTableRows(
        inboxSec,
        ['ID', 'From -> To', 'Kind', 'Message'],
        nextInbox.map((m) => [m.id, `${m.from} -> ${m.to}`, `\`${m.kind}\``, m.message]),
      );
      replaceLogLines(logSec, [`- ${hhmm()} ${from} -> ${to} [${id}/${kind}]: ${message}`, ...board.log], maxLog);
      writeAtomic(filePath, serializeBoard(board.sections));
      return ok({ file: filePath, id, from, to, kind, message });
    });
  }

  if (sub === 'resolve') {
    const id = singleLine(opts.id);
    const peer = singleLine(opts.peer);
    const note = singleLine(opts.note ?? 'handled');
    if (!id || !peer) fail(2, 'resolve requires --id and --peer');

    return withFileLock(filePath, () => {
      const board = parseBoard(readFileSync(filePath, 'utf8'));
      const inboxSec = board.sections.find((s) => s.key === 'inbox');
      const logSec = board.sections.find((s) => s.key === 'log');
      if (!inboxSec || !logSec) fail(1, 'Workboard is missing ## Inbox or ## Log section', { file: filePath });

      const target = board.inbox.find((m) => m.id.toLowerCase() === id.toLowerCase());
      if (!target) fail(1, `Inbox item not found: ${id}`, { file: filePath, id });
      if (target.kind === 'approval' && !opts.human) {
        fail(1, 'Inbox item has kind=approval and requires --human owner confirmation to resolve', {
          file: filePath,
          id: target.id,
        });
      }

      const kept = board.inbox.filter((m) => m.id.toLowerCase() !== id.toLowerCase());
      replaceTableRows(
        inboxSec,
        ['ID', 'From -> To', 'Kind', 'Message'],
        kept.map((m) => [m.id, `${m.from} -> ${m.to}`, `\`${m.kind}\``, m.message]),
      );
      replaceLogLines(
        logSec,
        [`- ${hhmm()} ${peer}: resolved ${target.id} (${target.kind} from ${target.from}) — ${note}`, ...board.log],
        maxLog,
      );
      writeAtomic(filePath, serializeBoard(board.sections));
      return ok({ file: filePath, resolved: target.id, kind: target.kind, remainingInbox: kept.length });
    });
  }

  if (sub === 'learn') {
    const peer = singleLine(opts.peer);
    const scope = singleLine(opts.scope);
    const lesson = singleLine(opts.lesson);
    const proof = singleLine(opts.proof);
    const supersede = opts.supersede ? singleLine(opts.supersede).toLowerCase() : null;
    if (!peer || !scope || !lesson || !proof) {
      fail(2, 'learn requires --peer, --scope, --lesson, and --proof');
    }

    return withFileLock(filePath, () => {
      const board = parseBoard(readFileSync(filePath, 'utf8'));
      const learnSec = ensureSection(board, 'learnings', 'Lessons', [
        'Scope',
        'Verified Lesson (cause -> rule)',
        'Proof / By',
      ]);
      const logSec = board.sections.find((s) => s.key === 'log');
      if (!logSec) fail(1, 'Workboard is missing ## Log section', { file: filePath });

      let replaced = 0;
      const filtered = board.learnings.filter((row) => {
        const exactDup =
          row.scope.replace(/`/g, '').toLowerCase() === scope.replace(/`/g, '').toLowerCase() &&
          row.lesson.toLowerCase() === lesson.toLowerCase();
        const matchesSupersede =
          supersede &&
          (`${row.scope} ${row.lesson}`.toLowerCase().includes(supersede));
        if (exactDup || matchesSupersede) {
          replaced += 1;
          return false;
        }
        return true;
      });

      const formattedScope = scope.startsWith('`') ? scope : `\`${scope}\``;
      const nextRows = [{ scope: formattedScope, lesson, proof: `${proof} (${peer})` }, ...filtered].slice(
        0,
        maxLearnings,
      );
      replaceTableRows(
        learnSec,
        ['Scope', 'Verified Lesson (cause -> rule)', 'Proof / By'],
        nextRows.map((r) => [r.scope, r.lesson, r.proof]),
      );
      replaceLogLines(logSec, [`- ${hhmm()} ${peer}: learn (${scope}) — ${lesson}`, ...board.log], maxLog);
      writeAtomic(filePath, serializeBoard(board.sections));
      return ok({ file: filePath, peer, scope, replaced, totalLearnings: nextRows.length });
    });
  }

  if (sub === 'log') {
    const peer = singleLine(opts.peer);
    const msg = singleLine(opts.msg);
    if (!peer || !msg) fail(2, 'log requires --peer and --msg');
    const to = opts.to ? ` -> ${singleLine(opts.to)}` : '';

    return withFileLock(filePath, () => {
      const board = parseBoard(readFileSync(filePath, 'utf8'));
      const logSec = board.sections.find((s) => s.key === 'log');
      if (!logSec) fail(1, 'Workboard is missing ## Log section', { file: filePath });
      const entry = `- ${hhmm()} ${peer}${to}: ${msg}`;
      replaceLogLines(logSec, [entry, ...board.log], maxLog);
      writeAtomic(filePath, serializeBoard(board.sections));
      return ok({ file: filePath, entry, logLines: Math.min(board.log.length + 1, maxLog) });
    });
  }

  if (sub === 'compact') {
    return withFileLock(filePath, () => {
      const board = parseBoard(readFileSync(filePath, 'utf8'));
      syncSlotsTable(board, filePath);
      const claimsSec = board.sections.find((s) => s.key === 'claims');
      const learnSec = board.sections.find((s) => s.key === 'learnings');
      const queueSec = board.sections.find((s) => s.key === 'queue');
      const logSec = board.sections.find((s) => s.key === 'log');

      let removedStaleClaims = 0;
      if (claimsSec) {
        const active = board.claims.filter((c) => !c.stale);
        removedStaleClaims = board.claims.length - active.length;
        replaceTableRows(
          claimsSec,
          ['Paths', 'Holder', 'Since', 'Intent'],
          active.map((c) => [c.rawPaths, c.holder, c.since, c.intent]),
        );
      }

      let trimmedLearnings = 0;
      if (learnSec && board.learnings.length > maxLearnings) {
        trimmedLearnings = board.learnings.length - maxLearnings;
        const kept = board.learnings.slice(0, maxLearnings);
        replaceTableRows(
          learnSec,
          ['Scope', 'Verified Lesson (cause -> rule)', 'Proof / By'],
          kept.map((r) => [r.scope, r.lesson, r.proof]),
        );
      }

      let removedClosedQueue = 0;
      if (queueSec && board.queue.some((q) => q.done)) {
        const openOnly = board.queue.filter((q) => !q.done);
        removedClosedQueue = board.queue.length - openOnly.length;
        queueSec.lines = ['', ...openOnly.map((q) => q.raw), ''];
      }

      let trimmedLog = 0;
      if (logSec && board.log.length > maxLog) {
        trimmedLog = board.log.length - maxLog;
        replaceLogLines(logSec, board.log, maxLog);
      }

      const updated = serializeBoard(board.sections);
      writeAtomic(filePath, updated);
      const after = parseBoard(updated);
      return ok({
        file: filePath,
        removedStaleClaims,
        trimmedLearnings,
        removedClosedQueue,
        trimmedLog,
        beforeLines: board.totalLines,
        afterLines: after.totalLines,
      });
    });
  }

  if (sub === 'validate') {
    const board = parseBoard(readFileSync(filePath, 'utf8'));
    const findings = [];
    const name = basename(filePath);
    if (!/^[A-Za-z0-9._-]+$/.test(name)) {
      findings.push({ code: 'filename-format', message: `Filename "${name}" contains spaces or unsafe characters.` });
    }
    if (!board.hasRules) {
      findings.push({ code: 'missing-embedded-rules', message: 'Top header lacks the embedded "> **Agent rules" block.' });
    }
    for (const req of ['peers', 'slots', 'claims', 'inbox', 'contracts', 'learnings', 'queue', 'log']) {
      if (!board.sections.some((s) => s.key === req)) {
        findings.push({ code: 'missing-section', message: `Missing required section: ${req}.` });
      }
    }
    const stale = board.claims.filter((c) => c.stale);
    if (stale.length > 0) {
      findings.push({
        code: 'stale-claim-rows',
        message: `${stale.length} finished/free row(s) left in ## Claims; delete released rows or run compact.`,
      });
    }
    if (board.learnings.length > maxLearnings) {
      findings.push({
        code: 'learnings-too-long',
        message: `## Learnings has ${board.learnings.length} rows (cap: ${maxLearnings}); supersede or compact.`,
      });
    }
    if (board.log.length > maxLog) {
      findings.push({
        code: 'log-too-long',
        message: `## Log has ${board.log.length} entries (cap: ${maxLog}); run compact.`,
      });
    }
    if (board.totalLines > maxLines) {
      findings.push({
        code: 'board-too-long',
        message: `Board has ${board.totalLines} lines (cap: ${maxLines}); run compact or move prose to scratch files.`,
      });
    }
    if (findings.length > 0) {
      fail(1, 'Workboard validation failed', { file: filePath, totalLines: board.totalLines, findings });
    }
    return ok({
      file: filePath,
      totalLines: board.totalLines,
      activeClaims: board.claims.length,
      openInbox: board.inbox.length,
      learnings: board.learnings.length,
      logLines: board.log.length,
      findings: [],
    });
  }
}

const invokedDirectly = process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url);
if (invokedDirectly) run();
