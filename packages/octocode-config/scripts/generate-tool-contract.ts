// The ONE place tool contracts are generated. Every consumer (MCP, CLI, and
// octocode-native) reads these outputs; nothing else generates or copies them.
//
//   core Zod schemas ── buildEnforcementContractIr ──▶ contract/tool-contract.json
//        │                                             (native embed: schemas, rules, defaults)
//        ├── buildNativeParityFixtures ───────────────▶ contract/contract-fixtures.json
//        ├── tool-contract/instruction-fixtures.ts ──▶ contract/instruction-fixtures.json
//        │                                             (native test: composed instructions equal core's)
//        ├── tool-contract/presentation.ts ───────────▶ contract/cli-presentation.json
//        │                                             (native embed: `schema` and `<tool> --help`)
//        └── tool-contract/bundle.ts ──▶ contract/tool-types.schema.json
//                 └── tool-contract/rust.ts ────────▶ contract/tool_types.rs
//                     │                               contract/tool_types_base.rs
//                     (rust-reach.ts keeps only the types native source names
//                      and what they reach; rust-merge.ts emits each shape once;
//                      rust-serde.ts derives Deserialize only where a call
//                      decodes; the base file holds what lower crates name)
//
// octocode-native's build.rs embeds contract/ in place, so regenerating here
// is the whole change. Outputs are committed and never hand-edited; `--check`
// requires cargo-typify to compare the Rust body and fails when any output is stale.
// Dev builds use `--check=fast`: compare the JSON and Rust headers without regenerating Rust.
import { createHash } from 'node:crypto';
import { rmSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import {
  buildEnforcementContractIr,
  buildNativeParityFixtures,
  canonicalizeNativeContractIr,
  type EnforcementContractIr,
} from '@octocodeai/octocode-core/schema';
import { buildToolTypesBundle } from './tool-contract/bundle.ts';
import { instructionFixtures } from './tool-contract/instruction-fixtures.ts';
import { readGenerated, writeGenerated } from './generated-files.ts';
import { isEntryPoint } from './tool-contract/entry-point.ts';
import { buildCliPresentation } from './tool-contract/presentation.ts';
import { toolNames } from './tool-contract/rust-dispatch.ts';
import {
  renderRust,
  rustBaseHeader,
  rustHeader,
  type Dispatch,
} from './tool-contract/rust.ts';

export { buildToolTypesBundle } from './tool-contract/bundle.ts';

const contractFile = (name: string): string =>
  fileURLToPath(new URL(`../contract/${name}`, import.meta.url));
const rustPath = contractFile('tool_types.rs');
const basePath = contractFile('tool_types_base.rs');

const sha256 = (text: string): string =>
  createHash('sha256').update(text).digest('hex');

/** Every generated file except the Rust body, plus the header it must start with. */
export function generateToolContract(
  ir: EnforcementContractIr = buildEnforcementContractIr()
): {
  files: Map<string, string>;
  bundleJson: string;
  rustHeader: string;
  dispatch: Dispatch;
} {
  const contractJson = canonicalizeNativeContractIr(ir);
  const { fingerprint, bundle } = buildToolTypesBundle(ir);
  const bundleJson = `${JSON.stringify(bundle, null, 2)}\n`;
  return {
    files: new Map([
      [contractFile('tool-contract.json'), contractJson],
      [
        contractFile('contract-fixtures.json'),
        `${JSON.stringify(buildNativeParityFixtures(), null, 2)}\n`,
      ],
      [
        contractFile('cli-presentation.json'),
        `${JSON.stringify(buildCliPresentation())}\n`,
      ],
      [
        contractFile('instruction-fixtures.json'),
        `${JSON.stringify(instructionFixtures(), null, 2)}\n`,
      ],
      [contractFile('tool-types.schema.json'), bundleJson],
    ]),
    bundleJson,
    rustHeader: rustHeader(fingerprint, sha256(bundleJson)),
    dispatch: {
      tools: toolNames(ir.tools),
      channels: ir.continuationChannels,
      errorChannels: ir.errorContinuationChannels,
    },
  };
}

function main(): void {
  const generated = generateToolContract();
  if (
    process.argv.includes('--check') ||
    process.argv.includes('--check=fast')
  ) {
    checkToolContract(
      generated,
      process.argv.includes('--check') ? 'full' : 'fast'
    );
  } else {
    const { files, bundleJson, rustHeader: header, dispatch } = generated;
    // Finish fallible generation before publishing any part of the contract.
    const rust = renderRust(header, bundleJson, undefined, dispatch);
    for (const [path, content] of files) writeGenerated(path, content);
    writeGenerated(basePath, rust.base);
    writeGenerated(rustPath, rust.types);
    // Package-version bookkeeping is not part of the generated contract.
    rmSync(contractFile('provenance.json'), { force: true });
  }
}

/** Build checks stop at headers; the verification gate compares every Rust byte. */
export function checkToolContract(
  {
    files,
    bundleJson,
    rustHeader: header,
    dispatch,
  }: ReturnType<typeof generateToolContract>,
  mode: 'fast' | 'full'
): void {
  const stale = [...files]
    .filter(([path, content]) => readGenerated(path) !== content)
    .map(([path]) => path);
  const rust =
    mode === 'full'
      ? renderRust(header, bundleJson, undefined, dispatch)
      : { types: header, base: rustBaseHeader(header) };
  for (const [path, expected] of [
    [rustPath, rust.types],
    [basePath, rust.base],
  ] as const) {
    const actual = readGenerated(path);
    if (!(mode === 'full' ? actual === expected : actual?.startsWith(expected)))
      stale.push(path);
  }
  if (stale.length > 0) {
    throw new Error(
      `Generated tool contract is stale (${stale.join(', ')}). Run: node skills-dev/octocode-dev/scripts/dev.mjs contracts:regen`
    );
  }
}

if (isEntryPoint(process.argv[1], import.meta.url)) main();
