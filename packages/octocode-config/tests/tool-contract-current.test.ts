import { createHash } from 'node:crypto';
import { readFileSync } from 'node:fs';
import { dirname, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { beforeAll, expect, it } from 'vitest';
import { getNativeContractFingerprint } from '@octocodeai/octocode-core/schema';
import {
  checkToolContract,
  generateToolContract,
} from '../scripts/generate-tool-contract.ts';
import { contractIr } from './contract-ir.ts';

const packageRoot = resolve(dirname(fileURLToPath(import.meta.url)), '..');
const read = (path: string): string =>
  readFileSync(resolve(packageRoot, path), 'utf8');

// Full-contract generation is an integration check; its own file lets vitest run it beside the
// other contract checks instead of after them.
let generated: ReturnType<typeof generateToolContract>;
beforeAll(() => {
  generated = generateToolContract(contractIr());
});

it('requires contract artifacts without package-version provenance', () => {
  expect(
    generated.files.has(resolve(packageRoot, 'contract/provenance.json'))
  ).toBe(false);
  const contract = JSON.parse(
    generated.files.get(resolve(packageRoot, 'contract/tool-contract.json'))!
  );
  expect(contract.fingerprint).toBe(getNativeContractFingerprint());
});

it('generated tool types are current with the core Zod contract (embed, fixtures, bundle, Rust header)', () => {
  const { rustHeader } = generated;
  checkToolContract(generated, 'fast');
  expect(rustHeader).toContain(
    `pub const TOOL_TYPES_CONTRACT_FINGERPRINT: &str = "${getNativeContractFingerprint()}";`
  );
});

it('pins the Rust types to the exact bundle they were generated from', () => {
  const digest = createHash('sha256')
    .update(read('contract/tool-types.schema.json'))
    .digest('hex');
  expect(read('contract/tool_types.rs')).toContain(
    `pub const TOOL_TYPES_SCHEMA_SHA256: &str = "${digest}";`
  );
});

// A row `next` key pattern as core writes it: channel names, each with an optional
// branch (2, 3, …) or numbered (0, 1, …) suffix. A name runs until a suffix or `|`,
// so each one is read one way only.
const NEXT_KEY_PATTERN =
  /^\^\(\?:(?=[A-Za-z])(?:[A-Za-z]+(?:(?:\(\?:\[2-9\]\|\[1-9\]\[0-9\]\+\)\?|\(\?:0\|\[1-9\]\[0-9\]\*\))\|?|\|))*[A-Za-z]*\)\$$/;

it('reads a next key pattern as channel names with optional suffixes', () => {
  const branch = '(?:[2-9]|[1-9][0-9]+)?';
  const numbered = '(?:0|[1-9][0-9]*)';
  const cases: Array<[string, boolean]> = [
    [`^(?:nextPage|retry${branch}|cycle${numbered})$`, true],
    [`^(?:nextPage|)$`, true],
    [`^(?:retry${branch}restart)$`, true],
    ['^(?:nextPage)$', true],
    ['^(?:)$', false],
    ['^(?:|nextPage)$', false],
    ['^(?:next||page)$', false],
    [`^(?:${branch})$`, false],
    [`^(?:retry${branch}${numbered})$`, false],
    ['^(?:next_page)$', false],
    ['^(?:nextPage)', false],
  ];
  expect(
    cases.map(([pattern]) => [pattern, NEXT_KEY_PATTERN.test(pattern)])
  ).toEqual(cases);
});

it('declares every next key an output schema admits, error-row channels included', () => {
  const contract = JSON.parse(read('contract/tool-contract.json'));
  const declared = new Set<string>([
    ...Object.values<{ row: object }>(contract.continuationChannels).flatMap(
      ({ row }) => Object.keys(row)
    ),
    ...Object.keys(contract.errorContinuationChannels ?? {}),
  ]);
  const admitted = new Set<string>();
  JSON.stringify(contract, (key, value) => {
    if (
      key === 'pattern' &&
      typeof value === 'string' &&
      NEXT_KEY_PATTERN.test(value)
    )
      for (const name of value.slice(4, -2).match(/\b[A-Za-z]+\b/g) ?? [])
        admitted.add(name);
    return value;
  });
  expect(admitted.size).toBeGreaterThan(0);
  expect([...admitted].filter(name => !declared.has(name))).toEqual([]);
});
