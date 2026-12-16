import { resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { beforeEach, expect, it, vi } from 'vitest';
import { checkToolContract } from '../scripts/generate-tool-contract.ts';
import { readGenerated } from '../scripts/generated-files.ts';
import type * as RustModule from '../scripts/tool-contract/rust.ts';
import {
  renderRust,
  rustBaseHeader,
  rustHeader,
} from '../scripts/tool-contract/rust.ts';

vi.mock('../scripts/generated-files.ts', () => ({
  readGenerated: vi.fn(),
  writeGenerated: vi.fn(),
}));
vi.mock('../scripts/tool-contract/rust.ts', async importOriginal => ({
  ...(await importOriginal<typeof RustModule>()),
  renderRust: vi.fn(),
}));

const root = fileURLToPath(new URL('../contract/', import.meta.url));
const typesPath = resolve(root, 'tool_types.rs');
const basePath = resolve(root, 'tool_types_base.rs');
const schemaPath = resolve(root, 'tool-types.schema.json');
const header = rustHeader('contract-fingerprint', 'bundle-digest');
const generated = {
  files: new Map([[schemaPath, '{"type":"object"}\n']]),
  bundleJson: '{"type":"object"}\n',
  rustHeader: header,
  dispatch: { tools: [], channels: {}, errorChannels: {} },
};
let stored: Map<string, string>;

beforeEach(() => {
  vi.clearAllMocks();
  stored = new Map([
    ...generated.files,
    [typesPath, `${header}pub struct Query;\n`],
    [basePath, `${rustBaseHeader(header)}pub struct Shared;\n`],
  ]);
  vi.mocked(readGenerated).mockImplementation(path => stored.get(path));
  vi.mocked(renderRust).mockReturnValue({
    types: stored.get(typesPath)!,
    base: stored.get(basePath)!,
  });
});

it('checks current build inputs without launching the Rust generator', () => {
  checkToolContract(generated, 'fast');
  expect(renderRust).not.toHaveBeenCalled();
});

it.each([schemaPath, typesPath, basePath])(
  'refuses a missing artifact: %s',
  path => {
    stored.delete(path);
    expect(() => checkToolContract(generated, 'fast')).toThrow(path);
    expect(renderRust).not.toHaveBeenCalled();
  }
);

it('refuses a schema change before native compilation', () => {
  stored.set(schemaPath, '{"type":"string"}\n');
  expect(() => checkToolContract(generated, 'fast')).toThrow(schemaPath);
});

it.each([typesPath, basePath])('refuses a stale contract header: %s', path => {
  stored.set(
    path,
    stored.get(path)!.replace('contract-fingerprint', 'old-contract')
  );
  expect(() => checkToolContract(generated, 'fast')).toThrow(path);
});

it('refuses a stale bundle digest even when the contract fingerprint matches', () => {
  stored.set(
    typesPath,
    stored.get(typesPath)!.replace('bundle-digest', 'old-bundle')
  );
  expect(() => checkToolContract(generated, 'fast')).toThrow(typesPath);
});

it.each([typesPath, basePath])(
  'refuses an obsolete generator version: %s',
  path => {
    stored.set(
      path,
      stored.get(path)!.replace(/cargo-typify [^)]+/, 'cargo-typify obsolete')
    );
    expect(() => checkToolContract(generated, 'fast')).toThrow(path);
  }
);

it.each([typesPath, basePath])(
  'the full gate catches body edits with an unchanged header: %s',
  path => {
    stored.set(path, `${stored.get(path)}pub struct HandEdited;\n`);
    expect(() => checkToolContract(generated, 'fast')).not.toThrow();
    expect(() => checkToolContract(generated, 'full')).toThrow(path);
    expect(renderRust).toHaveBeenCalledOnce();
  }
);

it('the full gate passes the current bundle and dispatch to the Rust generator', () => {
  checkToolContract(generated, 'full');
  expect(renderRust).toHaveBeenCalledWith(
    header,
    generated.bundleJson,
    undefined,
    generated.dispatch
  );
});

it('the full gate preserves generator failures', () => {
  vi.mocked(renderRust).mockImplementation(() => {
    throw new Error('typify unavailable');
  });
  expect(() => checkToolContract(generated, 'full')).toThrow(
    'typify unavailable'
  );
});
