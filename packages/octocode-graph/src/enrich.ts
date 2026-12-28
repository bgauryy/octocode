import { createHash } from 'node:crypto';
import { readFile } from 'node:fs/promises';
import { dirname, relative, resolve, sep } from 'node:path';
import { writeNewFile } from './output.ts';
import { list, record, string } from './json-fields.ts';
import { adapters } from './providers.ts';
import type { Observation } from './providers.ts';

const hash = (bytes: Buffer) =>
  createHash('sha256').update(bytes).digest('hex');

// The export a manifest attests: an original graph export (its files listed, no enrichment yet).
function readExport(bytes: Buffer) {
  const data = record(JSON.parse(bytes.toString('utf8')));
  list(data.files, 'graph files');
  if (data.enrichment)
    throw new Error('Start from the original export to replace its enrichment');
  return data;
}

/** One provider of a manifest to write: its format and file, and the options its adapter reads. */
export interface ManifestProvider {
  format: string;
  file: string;
  testId?: string;
  workload?: string;
  stacks?: boolean;
  comparisonKey?: string;
  sourceRoot?: string;
  workingDirectory?: string;
  moduleFile?: string;
}

/**
 * Write the manifest `enrichExport` reads, with the digests of the bytes on disk now: the export's `baseSha256`, each
 * provider's `sha256` (and an LLVM module's `moduleSha256`), every provider at `revision`. File paths are relative to
 * the manifest, as the importer resolves them. Refuses to replace an existing file.
 */
export async function writeManifest(
  baseFile: string,
  manifestFile: string,
  options: { revision: string; providers: ManifestProvider[] }
) {
  const bytes = await readFile(baseFile);
  readExport(bytes);
  return writePinnedManifest(hash(bytes), manifestFile, options);
}

// Capture already read and pinned the export before running any code. The importer
// checks this digest again against the bytes it actually enriches.
export async function writePinnedManifest(
  baseSha256: string,
  manifestFile: string,
  { revision, providers }: { revision: string; providers: ManifestProvider[] }
) {
  const at = dirname(resolve(manifestFile));
  const path = (file: string) =>
    relative(at, resolve(file)).split(sep).join('/');
  const records = [];
  string(revision, 'revision');
  // One file at a time. A worker per test can leave many simultaneous coverage artifacts.
  for (const { format, file, moduleFile, ...options } of providers) {
    if (!Object.hasOwn(adapters, format))
      throw new Error(
        `Unsupported provider ${format}: one of ${Object.keys(adapters).join(', ')}`
      );
    records.push({
      format,
      file: path(file),
      sha256: hash(await readFile(file)),
      revision,
      ...options,
      ...(moduleFile && {
        moduleFile: path(moduleFile),
        moduleSha256: hash(await readFile(moduleFile)),
      }),
    });
  }
  const manifest = { revision, baseSha256, providers: records };
  await writeNewFile(manifestFile, `${JSON.stringify(manifest, null, 2)}\n`);
  return manifest;
}

/** Materialize an explicitly attested set of provider artifacts alongside the source graph. */
export async function enrichExport(
  baseFile: string,
  manifestFile: string,
  outputFile: string
) {
  await materializeExport(baseFile, manifestFile, outputFile);
}

// Return only provider metadata so the capture CLI can report mapping gaps without reading the export again.
export async function materializeExport(
  baseFile: string,
  manifestFile: string,
  outputFile: string
): Promise<Record<string, unknown>[]> {
  const bytes = await readFile(baseFile);
  const manifest = record(JSON.parse(await readFile(manifestFile, 'utf8')));
  const revision = string(manifest.revision, 'revision');
  if (hash(bytes) !== manifest.baseSha256)
    throw new Error('Snapshot digest mismatch');
  const data = readExport(bytes);
  const edges: Observation[] = [],
    kinds = new Set<string>();
  const providers = [];
  for (const item of list(manifest.providers, 'providers')) {
    const p = record(item),
      format = string(p.format, 'format'),
      file = string(p.file, 'file');
    if (p.revision !== revision)
      throw new Error(`Provider revision mismatch: ${file}`);
    if (!Object.hasOwn(adapters, format))
      throw new Error(`Unsupported provider ${format}`);
    const input = await readFile(resolve(dirname(manifestFile), file));
    if (hash(input) !== p.sha256)
      throw new Error(`Provider digest mismatch: ${file}`);
    const adapter = adapters[format];
    const sourceRoot = string(p.sourceRoot ?? data.section, 'sourceRoot');
    const optional = (field: string) =>
      p[field] === undefined ? undefined : string(p[field], field);
    const workload = optional('workload');
    const comparisonKey = optional('comparisonKey');
    if (p.stacks !== undefined && typeof p.stacks !== 'boolean')
      throw new Error('stacks must be boolean');
    if (
      (p.stacks || comparisonKey) &&
      format !== 'cpuprofile' &&
      format !== 'heapprofile'
    )
      throw new Error('Stack evidence needs a CPU or heap profile');
    const testId = optional('testId');
    const workingDirectory = optional('workingDirectory');
    let moduleSha256: string | undefined;
    if (format === 'llvm-graphviz') {
      const moduleFile = string(p.moduleFile, 'moduleFile');
      moduleSha256 = hash(
        await readFile(resolve(dirname(manifestFile), moduleFile))
      );
      if (moduleSha256 !== p.moduleSha256)
        throw new Error(`LLVM module digest mismatch: ${moduleFile}`);
    }
    const document: unknown = JSON.parse(input.toString('utf8'));
    const parsed = adapter.read(document, {
      artifact: file,
      sourceRoot,
      workload,
      stacks: p.stacks === true,
      comparisonKey,
      testId,
      moduleSha256,
      workingDirectory,
      graph: data,
      localRoot: typeof data.section === 'string' ? data.section : sourceRoot,
      revision,
    });
    const { relations, record: extra } = Array.isArray(parsed)
      ? { relations: parsed, record: {} }
      : parsed;
    for (const edge of relations) edges.push(edge);
    const supported = adapter.kindsFor?.(document) ?? adapter.kinds ?? [];
    for (const kind of supported) kinds.add(kind);
    providers.push({
      format,
      kinds: supported,
      file,
      revision,
      sha256: p.sha256,
      sourceRoot,
      workload,
      comparisonKey,
      testId,
      ...(workingDirectory && { workingDirectory }),
      ...(moduleSha256 && { moduleSha256, moduleFile: p.moduleFile }),
      relations: relations.length,
      ...extra,
    });
  }
  data.enrichment = {
    revision,
    baseSha256: manifest.baseSha256,
    kinds: [...kinds],
    providers,
    relations: edges,
  };
  await writeNewFile(outputFile, JSON.stringify(data));
  return providers;
}
