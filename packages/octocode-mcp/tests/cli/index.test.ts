import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

const mocks = vi.hoisted(() => ({
  delegate: vi.fn(async () => 0),
  resolveInstalled: vi.fn<() => string | undefined>(() => undefined),
  resolve: vi.fn(async (): Promise<{ bin: string } | { error: string }> => ({
    bin: '/native/octocode-mcp',
  })),
}));

vi.mock('../../src/cli/native-delegate.js', async importOriginal => ({
  ...(await importOriginal<
    typeof import('../../src/cli/native-delegate.js')
  >()),
  resolveInstalledNativeBin: mocks.resolveInstalled,
  resolveNativeBin: mocks.resolve,
  execOrDelegateToNative: mocks.delegate,
}));

import { runCLI } from '../../src/cli/index.js';

describe('runCLI native boundary', () => {
  const originalExitCode = process.exitCode;

  beforeEach(() => {
    vi.clearAllMocks();
    process.exitCode = undefined;
    mocks.resolveInstalled.mockReturnValue(undefined);
    mocks.resolve.mockResolvedValue({ bin: '/native/octocode-mcp' });
    mocks.delegate.mockResolvedValue(0);
  });

  afterEach(() => {
    process.exitCode = originalExitCode;
  });

  it('forwards every argument vector to native unchanged, never interpreting it', async () => {
    const vectors = [
      [],
      ['--help'],
      ['--version', '--bogus'],
      ['--', '--help'],
      ['install', '--json=true'],
      ['config', 'view', '--json', '--idle-timeout=abc'],
      ['skill', 'install', '--all', '--platform', 'codex', '--global'],
      ['localFetch', '{"queries":[{"path":"a b","ranges":["1-2"]}]}'],
      ['unknown', '--flag=value=with=equals'],
    ];
    for (const argv of vectors) {
      mocks.delegate.mockClear();
      await runCLI(Object.freeze([...argv]));
      expect(mocks.delegate, argv.join(' ')).toHaveBeenCalledExactlyOnceWith(
        '/native/octocode-mcp',
        argv
      );
    }
  });

  it('leaves terminal behavior to native', async () => {
    const saved = Object.getOwnPropertyDescriptor(process.stdout, 'isTTY');
    Object.defineProperty(process.stdout, 'isTTY', {
      value: true,
      configurable: true,
    });
    try {
      await runCLI([]);
      expect(mocks.delegate).toHaveBeenCalledExactlyOnceWith(
        '/native/octocode-mcp',
        []
      );
    } finally {
      if (saved) Object.defineProperty(process.stdout, 'isTTY', saved);
      else delete (process.stdout as { isTTY?: boolean }).isTTY;
    }
  });

  it('preserves every native exit code, including signal exits', async () => {
    for (const code of [0, 2, 5, 130, 143]) {
      mocks.delegate.mockResolvedValue(code);
      await runCLI(['config']);
      expect(process.exitCode, `exit ${code}`).toBe(code);
    }
  });

  it('reports resolution failure without interpreting CLI flags', async () => {
    mocks.resolve.mockResolvedValue({
      error: 'Missing platform package; npm install it.',
    });
    await expect(runCLI(['--json'])).rejects.toThrow(
      'Missing platform package; npm install it.'
    );
    expect(mocks.delegate).not.toHaveBeenCalled();
  });

  it('propagates spawn failure to the launcher boundary', async () => {
    mocks.delegate.mockRejectedValue(new Error('EACCES'));
    await expect(runCLI([])).rejects.toThrow('EACCES');
  });

  it('uses synchronous installed-binary fast path without calling async resolveNativeBin', async () => {
    const savedOverride = process.env.OCTOCODE_NATIVE_BIN;
    delete process.env.OCTOCODE_NATIVE_BIN;
    try {
      mocks.resolveInstalled.mockReturnValue('/installed/octocode-mcp');
      await runCLI(['--version']);
      expect(mocks.resolve).not.toHaveBeenCalled();
      expect(mocks.delegate).toHaveBeenCalledExactlyOnceWith(
        '/installed/octocode-mcp',
        ['--version']
      );
    } finally {
      if (savedOverride !== undefined)
        process.env.OCTOCODE_NATIVE_BIN = savedOverride;
    }
  });
});
