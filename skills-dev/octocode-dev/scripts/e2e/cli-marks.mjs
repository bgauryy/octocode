// CLI text = MCP marks on a cut ghSearchCode row: a file row that lists a window of its hits marks each listed line
// a hit (`N:`) or context (`N-`) and names the hits it left unlisted in `matchedLines`. The CLI's text view redraws
// those rows; each must keep the reply's own mark, every unlisted hit stays named, and a note (an enclosing
// declaration) sits on a hit line. Two public repositories at pinned commits, on the tape.
import { spawnSync } from 'node:child_process';
import { data } from './harness.mjs';
import { sourceRow } from './fixtures.mjs';

const TARGETS = [
  {
    owner: 'psf',
    repo: 'requests',
    ref: '76dfda3dbbe33933fa68700320ad889a3b97aa6a',
    keywords: ['timeout'],
    contextLines: { before: 3, after: 3 },
  },
  {
    owner: 'pallets',
    repo: 'click',
    ref: '656c391b60c93f2cb052967f7e9c66a8d678900d',
    keywords: ['prompt'],
    contextLines: { before: 2, after: 2 },
  },
];

/** The CLI's text reply (no --json) on the run's binary and environment. */
function cliText(run, tool, input) {
  const ran = spawnSync(run.bin, [tool, JSON.stringify(input)], {
    cwd: run.cwd,
    env: run.env,
    encoding: 'utf8',
    maxBuffer: 2 ** 30,
    timeout: 600_000,
  });
  return { status: ran.status, out: ran.stdout ?? '' };
}

/**
 * The text block a file prints under: its heading (the path, or the path relative to the printed `root:`, then any
 * `  [notes]`) and its numbered rows up to the next blank line.
 */
export function blockOf(out, path) {
  const lines = out.split('\n');
  const root = lines
    .find(line => line.startsWith('root: '))
    ?.slice('root: '.length);
  const names = new Set([path]);
  if (root && path.startsWith(`${root}/`))
    names.add(path.slice(root.length + 1));
  const at = lines.findIndex(line => names.has(line.split('  [')[0]));
  if (at < 0) return undefined;
  const end = lines.findIndex((line, index) => index > at && line === '');
  return {
    heading: lines[at],
    rows: lines
      .slice(at + 1, end < 0 ? undefined : end)
      .filter(line => sourceRow(line)),
  };
}

/** Where the text of one cut file differs from the reply: each a short reason. */
export function markProblems(file, block) {
  if (!block) return [`${file.path}: no text block`];
  const problems = [];
  const listed = file.matches.map(row => sourceRow(String(row)));
  const unlisted = file.matchedLines ?? [];
  if (
    unlisted.length &&
    !block.heading.includes(`matchedLines ${unlisted.join(',')}`)
  )
    problems.push(
      `${file.path}: heading drops unlisted hits ${unlisted.join(',')}`
    );
  if (block.rows.length !== listed.length)
    problems.push(
      `${file.path}: ${block.rows.length} rows printed, ${listed.length} listed`
    );
  block.rows.forEach((printed, index) => {
    const want = listed[index];
    const got = sourceRow(printed);
    if (!want || got.line !== want.line || got.mark !== want.mark)
      problems.push(
        `${file.path}: line ${want?.line} is "${want?.mark}" in MCP, printed ${JSON.stringify(printed.slice(0, 60))}`
      );
    else if (
      want.mark === '-' &&
      printed.startsWith(`${want.line}-${want.text}`) &&
      printed.length > `${want.line}-${want.text}`.length
    )
      problems.push(`${file.path}: a note on context line ${want.line}`);
  });
  return problems;
}

export const cliMarksCases = [
  [
    'ghSearchCode',
    'CLI text keeps the marks of a cut row',
    async run => {
      for (const target of TARGETS) {
        const input = { queries: [target] };
        const reply = await run.call('ghSearchCode', input, {
          label: `${target.owner}/${target.repo}`,
        });
        const row = data(reply);
        // A cut file: its listed rows mark context and its matchedLines name hits it left unlisted.
        const cut = (row.files ?? []).filter(
          file =>
            Array.isArray(file.matches) &&
            file.matchedLines?.length &&
            file.matches.some(match => sourceRow(String(match))?.mark === '-')
        );
        run.check(
          `${target.owner}/${target.repo}: the reply holds a cut row with context`,
          cut.length > 0,
          { files: row.files?.length }
        );
        const text = cliText(run, 'ghSearchCode', input);
        const problems = cut.flatMap(file =>
          markProblems(file, blockOf(text.out, file.path))
        );
        run.check(
          `${target.owner}/${target.repo}: CLI text marks = MCP marks on every cut file`,
          text.status === 0 && problems.length === 0,
          {
            status: text.status,
            files: cut.length,
            problems: problems.slice(0, 6),
          }
        );
      }
    },
  ],
];
