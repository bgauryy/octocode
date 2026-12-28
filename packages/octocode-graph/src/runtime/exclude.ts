// Exclude pattern matching and the `--prod` preset: one owner shared by file listing,
// chunk planning, native ingest, refresh and stitching. Patterns follow gitignore glob
// semantics (matching native `structureSearch` and `graphBuild`): a pattern without `/`
// matches any directory segment or file basename at any depth; one with `/` matches the
// root-relative path.

/**
 * Conventional test, benchmark and fixture directories and files skipped under `--prod`.
 * Mirrors `octocode-native/crates/engine/src/text/test_paths.rs` plus benchmark dirs (`benches`, `bench`).
 * Note: Rust uses suffixes (`*_tests.rs`, `*_test.rs`, `*_tests/`) rather than `test_*.rs`, so
 * production modules like `test_code.rs` stay included.
 */
export const PROD_EXCLUDES: readonly string[] = [
  'tests',
  'test',
  '__tests__',
  '__mocks__',
  'spec',
  'specs',
  'testdata',
  'fixtures',
  '__fixtures__',
  'e2e',
  'androidTest',
  'androidtest',
  'benches',
  'bench',
  '*_test',
  '*_tests',
  '*_spec',
  '*_unittest',
  'conftest.py',
  'tests.rs',
  'test.rs',
  'test.js',
  'test.mjs',
  'test.cjs',
  'test.jsx',
  'test.ts',
  'test.mts',
  'test.cts',
  'test.tsx',
  '*_tests.*',
  '*_test.*',
  '*_spec.*',
  '*_unittest.*',
  '*.test.*',
  '*.spec.*',
  '*.e2e.*',
  '*.test-d.*',
  'test_*.py',
  'test_*.pyi',
  'test_*.rb',
  'test_*.c',
  'test_*.cc',
  'test_*.cpp',
  'test_*.cxx',
  'test_*.sh',
  '*Test.java',
  '*Tests.java',
  '*Test.kt',
  '*Tests.kt',
  '*Test.cs',
  '*Tests.cs',
  '*Test.fs',
  '*Tests.fs',
  '*Test.vb',
  '*Tests.vb',
  '*Test.swift',
  '*Tests.swift',
  '*Test.php',
  '*Tests.php',
  '*Test.m',
  '*Tests.m',
  '*Test.mm',
  '*Tests.mm',
  '*Test.scala',
  '*Tests.scala',
  '*Spec.scala',
  '*Test.groovy',
  '*Tests.groovy',
  '*Spec.groovy',
];

/** User exclusions plus `PROD_EXCLUDES` when `prod` is enabled, deduplicated in order. */
export function effectiveExcludes({
  exclude = [],
  prod = false,
}: {
  exclude?: readonly string[];
  prod?: boolean;
}): string[] {
  if (!prod) return [...new Set(exclude.filter(Boolean))];
  return [...new Set([...exclude.filter(Boolean), ...PROD_EXCLUDES])];
}

interface CompiledPattern {
  hasSlash: boolean;
  regex: RegExp;
}

const MAX_PATTERN_CACHE = 512;
const CACHE = new Map<string, CompiledPattern>();

function globToRegex(glob: string): RegExp {
  let out = '^';
  for (let i = 0; i < glob.length; i++) {
    const ch = glob[i];
    if (ch === '*') {
      if (glob[i + 1] === '*') {
        if (glob[i + 2] === '/') {
          out += '(?:.*/)?';
          i += 2;
        } else {
          out += '.*';
          i += 1;
        }
      } else {
        out += '[^/]*';
      }
    } else if (ch === '?') {
      out += '[^/]';
    } else if (/[\\^$+?.()|[\]{}]/.test(ch)) {
      out += `\\${ch}`;
    } else {
      out += ch;
    }
  }
  out += '$';
  return new RegExp(out);
}

function compile(raw: string): CompiledPattern {
  const cached = CACHE.get(raw);
  if (cached) return cached;
  const trimmed = raw.replace(/^\/+/, '').replace(/\/+$/, '');
  const hasSlash = trimmed.includes('/');
  const compiled = { hasSlash, regex: globToRegex(trimmed) };
  if (CACHE.size >= MAX_PATTERN_CACHE) {
    const oldest = CACHE.keys().next().value;
    if (oldest !== undefined) CACHE.delete(oldest);
  }
  CACHE.set(raw, compiled);
  return compiled;
}

/** Whether root-relative file `relPath` matches any gitignore-style exclude pattern. */
export function matchesExclude(
  relPath: string,
  patterns: readonly string[]
): boolean {
  if (!patterns.length) return false;
  const clean = relPath.replace(/^\/+/, '');
  const segments = clean.split('/');
  for (const raw of patterns) {
    if (!raw) continue;
    const { hasSlash, regex } = compile(raw);
    if (hasSlash) {
      if (regex.test(clean)) return true;
      // A directory-scoped path pattern (e.g. `crates/foo/tests`) also excludes files beneath it.
      for (let i = 1; i < segments.length; i++)
        if (regex.test(segments.slice(0, i).join('/'))) return true;
    } else if (segments.some(seg => regex.test(seg))) {
      return true;
    }
  }
  return false;
}

/** Whether relative directory `relDir` (or any of its ancestors) is excluded by `patterns`. */
export function isDirExcluded(
  relDir: string,
  patterns: readonly string[]
): boolean {
  if (!patterns.length) return false;
  const clean = relDir.replace(/^\/+/, '').replace(/\/+$/, '');
  if (!clean || clean === '.') return false;
  return matchesExclude(clean, patterns);
}

function rebasePatternSegments(
  patSegs: readonly string[],
  dirSegs: readonly string[],
  out: Set<string>
) {
  const visited = new Set<number>();
  const step = (pIdx: number, dIdx: number) => {
    const key = pIdx * (dirSegs.length + 1) + dIdx;
    if (visited.has(key)) return;
    visited.add(key);
    if (dIdx === dirSegs.length) {
      if (pIdx < patSegs.length) out.add(patSegs.slice(pIdx).join('/'));
      return;
    }
    if (pIdx === patSegs.length) return;
    if (patSegs[pIdx] === '**') {
      step(pIdx + 1, dIdx);
      step(pIdx, dIdx + 1);
      return;
    }
    if (compile(patSegs[pIdx]).regex.test(dirSegs[dIdx])) {
      step(pIdx + 1, dIdx + 1);
    }
  };
  step(0, 0);
}

/**
 * Rebase root-relative `patterns` into subdirectory `sectionPath` (for scoped `structureSearch`
 * and per-chunk `graphBuild`), preserving unslashed/recursive globs and dropping sibling-only paths.
 */
export function sectionExcludes(
  sectionPath: string,
  patterns: readonly string[]
): string[] {
  const cleanDir = sectionPath.replace(/^\/+/, '').replace(/\/+$/, '');
  if (!cleanDir || cleanDir === '.' || !patterns.length)
    return [...new Set(patterns.filter(Boolean))];
  const dirSegs = cleanDir.split('/');
  const out = new Set<string>();
  for (const raw of patterns) {
    if (!raw) continue;
    const trimmed = raw.replace(/^\/+/, '').replace(/\/+$/, '');
    if (!trimmed) continue;
    if (!trimmed.includes('/')) {
      out.add(trimmed);
      continue;
    }
    if (isDirExcluded(cleanDir, [trimmed])) return ['**'];
    const patSegs = trimmed
      .split('/')
      .filter((seg, idx, arr) => seg !== '**' || arr[idx - 1] !== '**');
    rebasePatternSegments(patSegs, dirSegs, out);
  }
  return [...out];
}

/**
 * Directory depth of a root-relative path matching native `structureSearch` `maxDepth`:
 * `root.ts` -> 1, `src/a.ts` -> 2, `src/a/b.ts` -> 3; `.` or `''` -> 0.
 */
export function pathDepth(relPath: string): number {
  const clean = relPath.replace(/^\/+/, '').replace(/\/+$/, '');
  if (!clean || clean === '.') return 0;
  return clean.split('/').length;
}

// Gitignore glob that excludes all paths strictly deeper than `maxDepth` relative to a section
// (depth 1 -> 1 wildcard segment, depth 2 -> 2 segments, etc., followed by a recursive tail).
export function depthExcludeGlob(maxDepth: number): string {
  if (!Number.isSafeInteger(maxDepth) || maxDepth < 1)
    throw new Error('--max-depth requires a positive integer');
  return `${Array.from({ length: maxDepth }, () => '*').join('/')}/**`;
}

/**
 * Remaining directory depth inside `chunkPath` given a root-level `maxDepth`.
 * Returns `undefined` when unbounded, or `0` if `chunkPath` is already at or beyond `maxDepth`.
 */
export function chunkMaxDepth(
  chunkPath: string,
  maxDepth?: number
): number | undefined {
  if (maxDepth === undefined) return undefined;
  const dirDepth = chunkPath === '.' ? 0 : pathDepth(chunkPath);
  return Math.max(0, maxDepth - dirDepth);
}
