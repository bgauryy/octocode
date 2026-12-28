#!/usr/bin/env node
// `octocode-graph build`: the headless build (api.ts buildGraph), the same pipeline the viewer streams.
import { join } from 'node:path';
import { buildGraph, explainCacheEvent } from '../api.ts';
import type { CacheEvent } from '../graph-cache.ts';
import { errorMessage } from '../lib.ts';
import { runOptions } from '../lib/run-options.ts';
import type { ProgressEvent } from '../pipeline.ts';
import type { RunEvent } from '../types.ts';
import { graphCommand } from '../invocation.ts';
import { workspaceNote } from '../workspace-scope.ts';

const cli = graphCommand();
const USAGE = `usage: ${cli} build <file-or-directory> [--out <dir>] [--scope <subdir> ...] [--extend <result-dir>] [--max-files N] [--max-depth N] [--whole | --partitioned] [--prod] [--lsp smart|all|off] [--jobs N] [--ingest-jobs N] [--exclude a,b] [--progress] [--no-cache] [--explain-cache]
  Repeat --scope for disjoint project subdirectories. --extend adds scopes to an earlier selection in a new result.
  --max-files refuses a larger inventory of graph sources before native ingest. Query a partial build by result directory.
  --max-depth N includes only files up to directory depth N (1 = root files, 2 = one subdir deep; marks maxDepthLimited).
  --prod excludes conventional test, benchmark and fixture directories and files before ingest (marks coverage testsExcluded).
  By default builds one native snapshot over the selected scope, sharing binding context across packages. --partitioned
  ingests each package partition in parallel and stitches across packages (disclosing bindingScopePartitioned); --whole
  also merges export partitions into one group. A scopeTooBroad refusal splits the scope and marks binding coverage
  partial. Reads every evidence page, cross-checks calls with
  LSP, and writes <out>/data.json, events.jsonl, brief.txt. --progress prints phase lines. An unscoped result is registered
  for its root, so ${cli} query <root> finds it wherever --out put it. A root inside a workspace whose packages it
  imports names those packages and the build of the workspace root that stitches them (stderr, brief.txt).
  Unchanged chunks and LSP answers come from the shared graph cache in the Octocode home (${cli} cache stats); --no-cache
  bypasses it, --explain-cache prints each chunk and probe group as hit or miss with the first key part that changed.
  Then: ${cli} query <out> "search <name>"; after edits, ${cli} query <out> "<query>" --refresh or ${cli} refresh <out>.`;

const isProgress = (event: RunEvent): event is ProgressEvent =>
  ['phase', 'chunk'].includes(event.type);

async function main(argv: string[]): Promise<number> {
  if (argv.includes('--help')) {
    console.log(USAGE);
    return 0;
  }
  let options;
  try {
    options = runOptions(argv);
  } catch (error) {
    console.error(errorMessage(error), `\n${USAGE}`);
    return 2;
  }
  const { root, out, opts, progress, cache } = options;
  const t0 = Date.now();
  try {
    // A build always has a project root (--replay is a viewer flag).
    const summary = await buildGraph(
      opts.file ? join(root!, opts.file) : root!,
      {
        ...opts,
        extend: options.extend,
        out,
        cache: cache.enabled,
        onEvent: event => {
          if (cache.explain && event.type === 'cache')
            console.error(explainCacheEvent(event as unknown as CacheEvent));
          if (progress && isProgress(event))
            console.error(
              `${((Date.now() - t0) / 1000).toFixed(1)}s ${event.type} ${event.id} ${event.state}${event.build ? ` ${event.build}` : ''}${event.error ? `: ${event.error}` : ''}`
            );
        },
      }
    );
    console.log(JSON.stringify(summary));
    for (const s of summary.lspStopped ?? [])
      console.error(
        `octocode-graph build: LSP ${s.language} not probed past its first batch (${s.reason}, ${s.skipped} probes skipped): ${s.action}`
      );
    for (const w of summary.workspaceExternals ?? [])
      console.error(`octocode-graph build: ${workspaceNote(w)}`);
    return 0;
  } catch (error) {
    console.error(errorMessage(error));
    return 1;
  }
}

process.exitCode = await main(process.argv.slice(2));
