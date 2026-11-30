import { planChunks } from './plan.ts';

/** Semantic snapshots and independently scheduled export partitions. */
export function planBuild(
  files: string[],
  options: Parameters<typeof planChunks>[1] = {}
) {
  return {
    snapshots: planChunks(files, { ...options, whole: true }),
    partitions: planChunks(files, options),
  };
}
