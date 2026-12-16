import { afterAll, describe, it, expect, vi } from 'vitest';
import { chmodSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import {
  resolveNativeBin,
  delegateToNative,
  NativeLaunchError,
} from '../../src/cli/native-delegate.js';

const tempDirs: string[] = [];

afterAll(() => {
  for (const dir of tempDirs) rmSync(dir, { recursive: true, force: true });
});

function makeFakeBin(body: string): string {
  const dir = mkdtempSync(join(tmpdir(), 'native-bin-'));
  tempDirs.push(dir);
  const bin = join(dir, 'octocode-mcp');
  writeFileSync(bin, `#!/usr/bin/env node\n${body}\n`);
  chmodSync(bin, 0o755);
  return bin;
}

describe('resolveNativeBin', () => {
  it('names the missing path when OCTOCODE_NATIVE_BIN points nowhere', async () => {
    const resolved = await resolveNativeBin({
      OCTOCODE_NATIVE_BIN: '/no/such/octocode-mcp',
    });
    expect(resolved).toEqual({
      error: expect.stringContaining('OCTOCODE_NATIVE_BIN'),
    });
    expect('error' in resolved && resolved.error).toContain(
      '/no/such/octocode-mcp'
    );
  });

  it('keeps the resolver error, with its install fix, instead of a generic line', async () => {
    const platform = Object.getOwnPropertyDescriptor(process, 'platform')!;
    Object.defineProperty(process, 'platform', { value: 'plan9' });
    try {
      const resolved = await resolveNativeBin({});
      expect(resolved).toEqual({
        error: expect.stringContaining("unsupported platform 'plan9-"),
      });
    } finally {
      Object.defineProperty(process, 'platform', platform);
    }
  });

  it('rejects OCTOCODE_NATIVE_BIN when it points at a directory', async () => {
    const dir = mkdtempSync(join(tmpdir(), 'native-bin-dir-'));
    tempDirs.push(dir);
    const resolved = await resolveNativeBin({ OCTOCODE_NATIVE_BIN: dir });
    expect(resolved).toEqual({
      error: expect.stringContaining('does not point at a regular file'),
    });
  });

  it('returns the explicit path when it exists', async () => {
    const bin = makeFakeBin('process.exit(0)');
    await expect(
      resolveNativeBin({ OCTOCODE_NATIVE_BIN: bin })
    ).resolves.toEqual({ bin });
  });

  it('ignores OCTOCODE_NATIVE_BIN in production and says so on stderr', async () => {
    const bin = makeFakeBin('process.exit(0)');
    const fallback = await resolveNativeBin({});
    const stderr = vi
      .spyOn(process.stderr, 'write')
      .mockImplementation(() => true);
    try {
      await expect(
        resolveNativeBin({ OCTOCODE_NATIVE_BIN: bin, NODE_ENV: 'production' })
      ).resolves.toEqual(fallback);
      expect(stderr).toHaveBeenCalledWith(
        expect.stringContaining(
          `OCTOCODE_NATIVE_BIN is ignored with NODE_ENV=production; set NODE_ENV=development to run ${bin}`
        )
      );
    } finally {
      stderr.mockRestore();
    }
    await expect(
      resolveNativeBin({
        OCTOCODE_NATIVE_BIN: '/no/such/octocode-mcp',
        NODE_ENV: 'production',
      })
    ).resolves.toEqual(fallback);
  });
});

describe('delegateToNative', () => {
  it('passes through the child exit code (success)', async () => {
    await expect(
      delegateToNative(process.execPath, ['-e', 'process.exit(0)'])
    ).resolves.toBe(0);
  });

  it('passes through a non-zero exit code', async () => {
    await expect(
      delegateToNative(process.execPath, ['-e', 'process.exit(7)'])
    ).resolves.toBe(7);
  });

  it('fails with the bin and the cause when the binary cannot be spawned', async () => {
    const failure = await delegateToNative(
      '/no/such/octocode-binary',
      []
    ).catch((error: unknown) => error);
    // Not exit 1 ("empty result") and not silent: a typed launch error.
    expect(failure).toBeInstanceOf(NativeLaunchError);
    const { message } = failure as NativeLaunchError;
    expect(message).toContain('/no/such/octocode-binary');
    expect(message).toMatch(/ENOENT/);
  });

  it.skipIf(process.platform === 'win32')(
    'reports a binary that is not executable',
    async () => {
      const bin = makeFakeBin('process.exit(0)');
      chmodSync(bin, 0o644);
      await expect(delegateToNative(bin, [])).rejects.toThrow(/EACCES/);
    }
  );

  it('preserves argument boundaries, environment, and working directory', async () => {
    const args = ['value with spaces', '--literal=equals=value', 'Unicode: λ'];
    const script = `
      const expected = JSON.parse(process.env.OCTOCODE_TEST_EXPECTED);
      const valid = JSON.stringify(process.argv.slice(1)) === JSON.stringify(expected.args)
        && process.cwd() === expected.cwd;
      process.exit(valid ? 0 : 9);
    `;
    await expect(
      delegateToNative(process.execPath, ['-e', script, '--', ...args], {
        ...process.env,
        OCTOCODE_TEST_EXPECTED: JSON.stringify({ args, cwd: process.cwd() }),
      })
    ).resolves.toBe(0);
  });
});

describe('@octocodeai/octocode-mcp/native re-exports', () => {
  it('re-exports resolveNativeBin, resolveInstalledNativeBin, and delegateToNative', async () => {
    const nativeEntry = await import('../../src/native.js');
    expect(nativeEntry.resolveNativeBin).toBe(resolveNativeBin);
    expect(nativeEntry.delegateToNative).toBe(delegateToNative);
    const installed = nativeEntry.resolveInstalledNativeBin();
    expect(installed === undefined || typeof installed === 'string').toBe(true);
  });
});
