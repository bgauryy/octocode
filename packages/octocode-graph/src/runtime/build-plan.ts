import { statSync } from 'node:fs';
import { isAbsolute, posix } from 'node:path';
import { resolveWithinRoot } from './contain.ts';
import { effectiveExcludes, isDirExcluded, pathDepth } from './exclude.ts';
import { graphSource, name, planChunks, type ChunkPlan } from './plan.ts';
import type { RunOptions } from './types.ts';

// Resolve the same selection on build and refresh, before any native listing.
export function selectedScopes(root: string, opts: RunOptions) {
  if (
    opts.maxFiles !== undefined &&
    (!Number.isSafeInteger(opts.maxFiles) || opts.maxFiles < 1)
  )
    throw new Error('--max-files requires a positive integer');
  if (
    opts.maxDepth !== undefined &&
    (!Number.isSafeInteger(opts.maxDepth) || opts.maxDepth < 1)
  )
    throw new Error('--max-depth requires a positive integer');
  if (opts.partitioned && opts.whole)
    throw new Error('--partitioned cannot be combined with --whole');
  if (opts.scopes === undefined) return undefined;
  if (
    opts.file ||
    opts.whole ||
    !Array.isArray(opts.scopes) ||
    !opts.scopes.length
  )
    throw new Error(
      'A scoped build needs a directory root and one or more subdirectories. Leave whole mode off.'
    );
  const excludes = effectiveExcludes(opts);
  const paths = new Set<string>();
  for (const candidate of opts.scopes) {
    if (typeof candidate !== 'string' || isAbsolute(candidate))
      throw new Error('Each scope must be a relative directory');
    const { abs, rel } = resolveWithinRoot(root, candidate, 'scope');
    if (!rel || !statSync(abs).isDirectory() || isDirExcluded(rel, excludes))
      throw new Error(
        `Each scope must name an included subdirectory: ${candidate}`
      );
    if (opts.maxDepth !== undefined && pathDepth(rel) >= opts.maxDepth)
      throw new Error(
        `Scope ${rel} is at depth ${pathDepth(rel)}, which leaves no files under --max-depth ${opts.maxDepth}`
      );
    paths.add(rel);
  }
  for (const path of paths)
    for (let dir = posix.dirname(path); dir !== '.'; dir = posix.dirname(dir))
      if (paths.has(dir))
        throw new Error(`Overlapping scopes: ${dir} and ${path}`);
  return [...paths].sort();
}

export class SourceLimit extends Error {
  constructor(max: number) {
    super(
      `More than --max-files ${max} graph sources. Select fewer source directories or raise the limit.`
    );
  }
}

type PlanOptions = Parameters<typeof planChunks>[1] &
  Pick<RunOptions, 'scopes' | 'maxFiles' | 'maxDepth' | 'partitioned'>;

/** Semantic snapshots and independently scheduled export partitions. */
export function planBuild(files: string[], options: PlanOptions = {}) {
  const { scopes, maxFiles, maxDepth, partitioned } = options;
  if (
    maxDepth !== undefined &&
    (!Number.isSafeInteger(maxDepth) || maxDepth < 1)
  )
    throw new Error('--max-depth requires a positive integer');
  if (partitioned && options.whole)
    throw new Error('--partitioned cannot be combined with --whole');
  if (maxDepth !== undefined)
    files = files.filter(f => pathDepth(f) <= maxDepth);
  let snapshots;
  let partitions;
  let selected: Map<string, string[]> | undefined;
  let partitionedByPlan = false;
  if (scopes) {
    // One native scope per selected subtree. Classify files in a single pass.
    selected = new Map(scopes.map(path => [path, [] as string[]]));
    const counts = new Map(scopes.map(path => [path, 0]));
    for (const f of files) {
      let path = posix.dirname(f);
      while (path !== '.' && path !== '/' && !counts.has(path))
        path = posix.dirname(path);
      if (!counts.has(path))
        throw new Error(`File outside selected scopes: ${f}`);
      selected.get(path)!.push(f.slice(path.length + 1));
      if (!options.extensions || graphSource(f, options.extensions))
        counts.set(path, counts.get(path)! + 1);
    }
    snapshots = name<ChunkPlan>(
      scopes.map(path => {
        const count = counts.get(path)!;
        if (!count)
          throw new Error(`No graph sources in selected scope: ${path}`);
        return { path, files: count };
      })
    );
    partitions = snapshots.map(c => ({ ...c }));
  } else {
    partitions = planChunks(files, options);
    const count = partitions.reduce((n, part) => n + part.files, 0);
    const usePartitions =
      !options.whole && partitions.length > 1 && partitioned === true;
    if (usePartitions) {
      snapshots = partitions.map(c => ({ ...c }));
      partitionedByPlan = true;
    } else {
      snapshots = count ? name<ChunkPlan>([{ path: '.', files: count }]) : [];
    }
  }
  const total = snapshots.reduce((n, part) => n + part.files, 0);
  if (maxFiles !== undefined && total > maxFiles)
    throw new SourceLimit(maxFiles);
  return { snapshots, partitions, selected, partitionedByPlan };
}
