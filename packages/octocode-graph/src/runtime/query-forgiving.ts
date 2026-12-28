// Agents type queries the way they think them: `callers of runQuery`, `who calls x`, `cycles a.ts`, `top pr`,
// `rank files by pagerank, top 5`, `path from a to b`, a misspelled op, phrase or name, punctuation from the sentence
// around a word, or the whole query in quotes. Each such input is read as one exact query, and the answer says how
// (`readAs`), so the canonical form stays the only form an agent learns. Nothing is read two ways: an input that fits
// several readings, or a misspelled name with several near matches, gets the candidates as re-runnable queries
// instead.
import { METRICS as METRIC_NAMES } from './query-ops.ts';

/** Ops a word stands for. Only words that cannot mean anything else. */
const SYNONYMS: Record<string, string> = {
  dependencies: 'deps',
  dependency: 'deps',
  uses: 'deps',
  dependants: 'dependents',
  importers: 'dependents',
  usedby: 'dependents',
  cycles: 'cycle',
  scc: 'cycle',
  paths: 'path',
  route: 'path',
  affected: 'impact',
  affects: 'impact',
  blast: 'impact',
  describe: 'about',
  explain: 'about',
  info: 'about',
  show: 'about',
  rank: 'top',
  ranking: 'top',
  caller: 'callers',
  find: 'search',
  grep: 'search',
  lookup: 'search',
  callee: 'callees',
};

/**
 * Metric nicknames for `top`, read only where `top` takes its metric (readTop): several are plain words too (`in`,
 * `out`, `between`). A metric's full name (query-ops.ts METRICS) is read as itself.
 */
const METRICS: Record<string, string> = {
  pr: 'pagerank',
  page_rank: 'pagerank',
  'page-rank': 'pagerank',
  between: 'betweenness',
  bc: 'betweenness',
  in: 'inweight',
  fanin: 'inweight',
  'fan-in': 'inweight',
  out: 'outweight',
  fanout: 'outweight',
  'fan-out': 'outweight',
  kcore: 'core',
  'k-core': 'core',
};

/** Two-word questions that name an op: `who calls x`, `what imports x`, `who uses x`. */
const SUBJECTS = ['who', 'what'];
const VERBS: Record<string, string> = {
  calls: 'callers',
  imports: 'dependents',
  uses: 'dependents',
};

/** Words that only connect an op to its argument: `callers of x`, `impact for x`, `path from a to b`. */
const FILLER = new Set(['of', 'for', 'on', 'in', 'from', 'to']);
// Ops whose arguments are free text or keywords (a metric, a form): their words are never filler.
const FREE_TEXT = new Set(['search', 'trace', 'top', 'critical']);
// `path a b --avoid <dirs>` keeps its list as written.

/** The forms `critical` takes, and the words read as them. */
const CRITICAL: Record<string, string> = {
  functions: 'functions',
  points: 'points',
  path: 'path',
  function: 'functions',
  point: 'points',
  paths: 'path',
};

/** A count an op takes: a number or `all`. */
const isCount = (w: string) => /^\d+$/.test(w) || w.toLowerCase() === 'all';

/** Every word a reading below compares, besides the ops: the ones punctuation must not hide. */
const WORDS = [
  ...Object.keys(SYNONYMS),
  ...SUBJECTS,
  ...Object.keys(VERBS),
  ...FILLER,
  'by',
  ...Object.keys(METRIC_NAMES),
  ...Object.keys(METRICS),
  ...Object.keys(CRITICAL),
];

// Punctuation a word carries from the sentence around it: an opening bracket or quote before it; a sentence mark, a
// bracket or a quote after it (`pagerank,`, `5.`, `(top)`, `runQuery()`).
const OPENING = /[\p{Ps}\p{Pi}\p{Pf}"'`]/u;
const CLOSING = /[\p{Ps}\p{Pe}\p{Pi}\p{Pf}"'`,.;:!?\u2026]/u;

/** The word without the punctuation around it; the word itself when nothing else is left (`?`, `.`). */
export function bare(word: string) {
  let start = 0,
    end = word.length;
  while (start < end && OPENING.test(word[start])) start++;
  while (end > start && CLOSING.test(word[end - 1])) end--;
  return start < end ? word.slice(start, end) : word;
}

// Damerau–Levenshtein distance (adjacent transpositions count once), capped: above `max` the exact value is moot.
export function editDistance(a: string, b: string, max = Infinity) {
  if (Math.abs(a.length - b.length) > max) return max + 1;
  // d[i][j]: distance between the first i characters of a and the first j of b.
  const d = Array.from({ length: a.length + 1 }, (_row, i) =>
    Array.from({ length: b.length + 1 }, (_cell, j) =>
      i === 0 ? j : j === 0 ? i : 0
    )
  );
  for (let i = 1; i <= a.length; i++) {
    for (let j = 1; j <= b.length; j++) {
      const cost = a[i - 1] === b[j - 1] ? 0 : 1;
      d[i][j] = Math.min(
        d[i - 1][j] + 1,
        d[i][j - 1] + 1,
        d[i - 1][j - 1] + cost
      );
      if (i > 1 && j > 1 && a[i - 1] === b[j - 2] && a[i - 2] === b[j - 1])
        d[i][j] = Math.min(d[i][j], d[i - 2][j - 2] + 1);
    }
  }
  return d[a.length][b.length];
}

/** How far a misspelling may be from the word it stands for: one edit for short words, two from eight letters. */
export const tolerance = (word: string) =>
  word.length < 4 ? 0 : word.length < 8 ? 1 : 2;

/** The names within tolerance of `word`, nearest first; one nearest name is the reading, several are candidates. */
export function nearest(word: string, names: Iterable<string>) {
  const max = tolerance(word);
  if (!max) return { best: [] as string[], distance: Infinity };
  const lower = word.toLowerCase();
  let best: string[] = [],
    distance = Infinity;
  for (const name of new Set(names)) {
    const d = editDistance(lower, name.toLowerCase(), max);
    if (d > max) continue;
    if (d < distance) [best, distance] = [[name], d];
    else if (d === distance) best.push(name);
  }
  return { best, distance };
}

export interface Reading {
  tokens: string[];
  /** Each change, in words: `"cycles" read as cycle`. */
  notes: string[];
  /** Several readings fit: re-runnable queries, nothing answered. */
  candidates?: string[];
  /** Why several readings fit, when it is not a word near several ops. */
  reason?: string;
}

// The word itself when it is one of `names`, else the names within tolerance of it.
const wordAs = (word: string, names: string[]) =>
  names.includes(word.toLowerCase())
    ? [word.toLowerCase()]
    : nearest(word, names).best;

// The ops a two-word question names (`who calls`, `whoo calls`, `what usse`), and whether both words were exact.
function phraseOps(tokens: string[]) {
  if (tokens.length < 3) return { ops: [] as string[], exact: false };
  const verbs = wordAs(tokens[1], Object.keys(VERBS));
  return {
    ops: wordAs(tokens[0], SUBJECTS).length
      ? [...new Set(verbs.map(v => VERBS[v]))]
      : [],
    exact:
      SUBJECTS.includes(tokens[0].toLowerCase()) &&
      Object.hasOwn(VERBS, tokens[1].toLowerCase()),
  };
}

// `top <metric> [n|all]` from a ranking phrase: a metric's full name and the count wherever they stand (`rank files
// by pagerank top 5`). A metric word is read only where it can mean nothing else. A nickname is short and often a
// plain word (`in`, `out`, `between`), so it counts only where `top` takes its metric: the first word (`top in 3`) or
// the word after `by` (`top 5 by pr`); elsewhere it is the word it also is (`top 5 files in src`). Any metric word a
// connecting word introduces is a place (`top 5 files in core`). Options stay as written, with the value `--group`
// takes (parseArgs in query-api.ts); other words drop. A query already in that form is not rewritten; one with no
// metric is left for `top` to refuse with the metric list.
function readTop(tokens: string[]): Reading {
  const options: string[] = [];
  const words: string[] = [];
  for (let i = 1; i < tokens.length; i++) {
    if (!tokens[i].startsWith('-')) words.push(tokens[i]);
    else {
      options.push(tokens[i]);
      if (tokens[i] === '--group' && i + 1 < tokens.length)
        options.push(tokens[++i]);
    }
  }
  const full = (w: string) => Object.hasOwn(METRIC_NAMES, w.toLowerCase());
  if (
    words.length &&
    full(words[0]) &&
    words.slice(1).every(isCount) &&
    words.length <= 2
  )
    return { tokens, notes: [] };
  // The metric each word names, by its place: none after a connecting word (`in core` is a place), a full name
  // anywhere else, a nickname only first or after `by`.
  const metricOf = (w: string, i: number) => {
    const before = i ? words[i - 1].toLowerCase() : null;
    if (before !== null && FILLER.has(before)) return null;
    if (full(w)) return w.toLowerCase();
    return (before === null || before === 'by') &&
      Object.hasOwn(METRICS, w.toLowerCase())
      ? METRICS[w.toLowerCase()]
      : null;
  };
  const found = words.flatMap((w, i) => {
    const metric = metricOf(w, i);
    return metric === null ? [] : [{ i, w, metric }];
  });
  const named = found.map(f => f.w);
  const metrics = [...new Set(found.map(f => f.metric))];
  if (!metrics.length) return { tokens, notes: [] };
  const counts = [...new Set(words.filter(isCount))];
  const readings = metrics.flatMap(metric =>
    (counts.length ? counts : [null]).map(n => [
      tokens[0],
      metric,
      ...(n === null ? [] : [n]),
      ...options,
    ])
  );
  if (readings.length > 1)
    return {
      tokens,
      notes: [],
      candidates: readings.map(r => r.join(' ')),
      reason: `top ranks by one metric and one count; this query names ${[...new Set([...named, ...counts])].join(', ')}`,
    };
  const [metricWord] = named;
  const dropped = words.filter(
    (w, i) => !found.some(f => f.i === i) && !counts.includes(w)
  );
  const notes = [
    full(metricWord)
      ? words[0] === metricWord
        ? null
        : `"${metricWord}" read as the metric`
      : `"${metricWord}" read as ${metrics[0]}`,
    counts.length && words[1] !== counts[0]
      ? `"${counts[0]}" read as the count`
      : null,
    dropped.length ? `dropped ${dropped.map(t => `"${t}"`).join(', ')}` : null,
  ].filter(n => n !== null);
  return { tokens: readings[0], notes };
}

/** One exact query for what an agent typed; `ops` are the canonical op names. */
export function readQuery(input: string[], ops: readonly string[]): Reading {
  let tokens = [...input];
  const notes: string[] = [];
  // The whole query in one quoted token (an MCP client quoting its argument).
  if (tokens.length === 1 && /\s/.test(tokens[0])) {
    tokens = tokens[0].trim().split(/\s+/);
    notes.push('the quoted query read as words');
  }
  // Punctuation never hides a word a reading knows: an op, a phrase or connecting word, a metric, a form, a
  // misspelling of one, or a count (`pagerank,`, `5.`, `(top)`) is read bare by every reading below. Any other word
  // keeps it: a name as written is looked up first (`empty?`), and runQuery reads it bare only when that is unknown.
  const known = [...ops, ...WORDS];
  const punctuated = tokens.filter(t => {
    const word = bare(t);
    return (
      word !== t &&
      (isCount(word) ||
        known.includes(word.toLowerCase()) ||
        nearest(word, known).best.length > 0)
    );
  });
  if (punctuated.length) {
    tokens = tokens.map(t => (punctuated.includes(t) ? bare(t) : t));
    notes.push(
      `dropped punctuation from ${punctuated.map(t => `"${t}"`).join(', ')}`
    );
  }
  if (!tokens.length) return { tokens, notes };
  let op = tokens[0].toLowerCase();
  if (!ops.includes(op)) {
    // A question (`who calls x`, misspelled or not) and a misspelled op are each a reading; an exact question wins.
    const phrase = phraseOps(tokens);
    const readings = Object.hasOwn(SYNONYMS, op)
      ? [{ as: SYNONYMS[op], words: 1 }]
      : [
          ...phrase.ops.map(as => ({ as, words: 2 })),
          ...(phrase.exact ? [] : nearest(op, ops).best).map(as => ({
            as,
            words: 1,
          })),
        ];
    if (readings.length === 1) {
      const [{ as, words }] = readings;
      notes.push(`"${tokens.slice(0, words).join(' ')}" read as ${as}`);
      tokens = [as, ...tokens.slice(words)];
      op = as;
    } else if (readings.length > 1)
      return {
        tokens,
        notes,
        candidates: readings.map(({ as, words }) =>
          [as, ...tokens.slice(words)].join(' ')
        ),
      };
  }
  if (!FREE_TEXT.has(op)) {
    const args = tokens.slice(1);
    const kept = args.filter(
      (t, i) =>
        !FILLER.has(t.toLowerCase()) ||
        // A filler word that is the only argument, or ends the query, is an argument.
        args.filter(a => !FILLER.has(a.toLowerCase())).length === 0 ||
        i === args.length - 1
    );
    if (kept.length !== args.length) {
      notes.push(
        `dropped ${args
          .filter(t => !kept.includes(t))
          .map(t => `"${t}"`)
          .join(', ')}`
      );
      tokens = [tokens[0], ...kept];
    }
  }
  if (op === 'top') {
    const ranking = readTop(tokens);
    if (ranking.candidates) return { ...ranking, notes };
    tokens = ranking.tokens;
    notes.push(...ranking.notes);
  }
  if (op === 'critical' && tokens[1]) {
    const word = tokens[1].toLowerCase();
    const form = nearest(word, Object.values(CRITICAL));
    const as = Object.hasOwn(CRITICAL, word)
      ? CRITICAL[word] === word
        ? null
        : CRITICAL[word]
      : form.best.length === 1
        ? form.best[0]
        : null;
    if (as) {
      notes.push(`"${tokens[1]}" read as ${as}`);
      tokens = [tokens[0], as, ...tokens.slice(2)];
    }
  }
  return { tokens, notes };
}
