// Snapshot search: matches refs and loose static text against a query and renders each match under its
// ancestor path with a fixed amount of sibling context. Pure: no browser access.
import { clip } from '../ax-snapshot.mjs';
import type { TextUnit } from '../ax-snapshot.mjs';
import type { RefRegion, RefUnit } from './dom-types.mjs';

/** Items shown before and after each match, in snapshot order. */
export const FIND_CONTEXT = 1;
const MAX_FIND_PATTERN_CHARS = 256;

export type FindMatcher = {
  label: string;
  test: (field: string) => boolean;
};
export type FindRow = { ref: string | null; lines: string[] };

/** Detects quantified groups that themselves contain a repetition quantifier (e.g. `(a+)+`, `(.*){2,}`), which risk catastrophic backtracking. */
function hasNestedRepetition(source: string): boolean {
  const groupHasRepeat: boolean[] = [];
  let inCharClass = false;
  const repeatsAt = (i: number): number => {
    const ch = source[i];
    if (ch === '+' || ch === '*') return 1;
    if (ch !== '{') return 0;
    const m = /^\{(\d+)(?:,(\d*))?\}/.exec(source.slice(i));
    if (!m) return 0;
    const max =
      m[2] === undefined ? Number(m[1]) : m[2] === '' ? Infinity : Number(m[2]);
    return max > 1 ? m[0].length : 0;
  };
  for (let i = 0; i < source.length; i++) {
    const ch = source[i];
    if (ch === '\\') {
      i++;
      continue;
    }
    if (inCharClass) {
      if (ch === ']') inCharClass = false;
      continue;
    }
    if (ch === '[') {
      inCharClass = true;
      continue;
    }
    if (ch === '(') {
      groupHasRepeat.push(false);
      continue;
    }
    if (ch === ')') {
      const hadRepeat = groupHasRepeat.pop() ?? false;
      const qLen = repeatsAt(i + 1);
      if (hadRepeat && qLen > 0) return true;
      if ((hadRepeat || qLen > 0) && groupHasRepeat.length)
        groupHasRepeat[groupHasRepeat.length - 1] = true;
      continue;
    }
    if (repeatsAt(i) > 0 && groupHasRepeat.length) {
      groupHasRepeat[groupHasRepeat.length - 1] = true;
    }
  }
  return false;
}

/** `/pattern/flags` is a regular expression; anything else a case-insensitive substring. */
export function parseFind(query: string): FindMatcher {
  const literal = /^\/(.+)\/([a-z]*)$/s.exec(query);
  if (!literal) {
    const needle = query.toLowerCase();
    return {
      label: `text ${JSON.stringify(query)}`,
      test: field => field.toLowerCase().includes(needle),
    };
  }
  if (literal[1].length > MAX_FIND_PATTERN_CHARS)
    throw new Error(
      `SNAPSHOT_FIND pattern exceeds ${MAX_FIND_PATTERN_CHARS} characters; shorten the regex or use plain text`
    );
  if (hasNestedRepetition(literal[1]))
    throw new Error(
      `SNAPSHOT_FIND ${JSON.stringify(query)} has nested repetition quantifiers that risk catastrophic backtracking; simplify the regex or use plain text`
    );
  let pattern: RegExp;
  try {
    pattern = new RegExp(literal[1], literal[2].replace(/[gy]/g, ''));
  } catch (error) {
    throw new Error(
      `SNAPSHOT_FIND ${JSON.stringify(query)} is not a valid regular expression (${
        error instanceof Error ? error.message : String(error)
      }); write /pattern/flags, or plain text for a substring`,
      { cause: error }
    );
  }
  return { label: `regex ${query}`, test: field => pattern.test(field) };
}

type Item =
  | { kind: 'ref'; index: number }
  | { kind: 'text'; text: TextUnit; near: number | null };

const regionLabel = (r: RefRegion) =>
  `${r.role}${r.name ? ` "${clip(r.name, 40)}"` : ''}`;

/** Every match of the matcher, in document order, as printable blocks. */
export function findRows(
  matcher: FindMatcher,
  useful: RefUnit[],
  texts: TextUnit[],
  regions: RefRegion[]
): FindRow[] {
  const items: Item[] = [];
  let t = 0;
  for (let i = 0; i <= useful.length; i++) {
    for (; t < texts.length && texts[t].at === i; t++) {
      const sameRegion = (k: number) =>
        regions.every(
          (r, ri) =>
            (k >= r.start && k < r.end) === texts[t].regions.includes(ri)
        );
      items.push({
        kind: 'text',
        text: texts[t],
        near:
          i < useful.length && sameRegion(i)
            ? i
            : i > 0
              ? i - 1
              : i < useful.length
                ? i
                : null,
      });
    }
    if (i < useful.length) items.push({ kind: 'ref', index: i });
  }

  const headings: { level: number; label: string }[] = [];
  const paths = items.map(item => {
    const own =
      item.kind === 'ref'
        ? regions
            .filter(r => item.index >= r.start && item.index < r.end)
            .map(regionLabel)
        : item.text.regions.map(ri => regionLabel(regions[ri]));
    const path = [...own, ...headings.map(h => h.label)].join(' › ');
    if (item.kind === 'ref' && useful[item.index].role === 'heading') {
      const n = useful[item.index];
      const level = n.level ?? 6;
      while (headings.length && headings[headings.length - 1].level >= level)
        headings.pop();
      headings.push({
        level,
        label: `h${n.level ?? ''} "${clip(n.fullName, 40)}"`,
      });
    }
    return path;
  });

  const describe = (item: Item) => {
    if (item.kind === 'text')
      return `text "${clip(item.text.text, 120)}"${
        item.near === null ? '' : ` (near e${item.near + 1})`
      }`;
    const n = useful[item.index];
    const role =
      n.role === 'heading' ? (n.level ? `h${n.level}` : 'heading') : n.role;
    return `[e${item.index + 1}] ${role}${n.name ? ` "${n.name}"` : ''}`;
  };
  const matches = (item: Item) => {
    if (item.kind === 'text') return matcher.test(item.text.text);
    const n = useful[item.index];
    return [n.role, n.fullName].some(f => f && matcher.test(f));
  };

  const rows: FindRow[] = [];
  items.forEach((item, at) => {
    if (!matches(item)) return;
    const lines = [paths[at] ? `in ${paths[at]}` : 'in page root'];
    for (
      let k = Math.max(0, at - FIND_CONTEXT);
      k <= Math.min(items.length - 1, at + FIND_CONTEXT);
      k++
    )
      lines.push(`${k === at ? '» ' : '  '}${describe(items[k])}`);
    rows.push({
      ref: item.kind === 'ref' ? `e${item.index + 1}` : null,
      lines,
    });
  });
  return rows;
}
