import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

const resolveInstalledNativeBin = vi.fn<() => string | undefined>(
  () => undefined
);
const resolveNativeBin = vi.fn();
const execOrDelegateToNative = vi.fn();
const failStartup = vi.fn();

vi.mock(import('../../src/cli/native-delegate.js'), async importOriginal => ({
  ...(await importOriginal()),
  resolveInstalledNativeBin,
  resolveNativeBin,
  execOrDelegateToNative,
}));
vi.mock(import('../../src/startup-failure.js'), async importOriginal => ({
  ...(await importOriginal()),
  failStartup,
}));

const stdinTerminal = Object.getOwnPropertyDescriptor(process.stdin, 'isTTY');

/** Run the entry module once with `args` after the program name, stdin a terminal or not. */
async function launch(args: string[], { terminal = false } = {}) {
  process.argv = ['node', 'octocode-mcp', ...args];
  Object.defineProperty(process.stdin, 'isTTY', {
    value: terminal ? true : undefined,
    configurable: true,
  });
  const stderr = vi.spyOn(console, 'error').mockImplementation(() => {});
  vi.resetModules();
  await import('../../src/index.js');
  await vi.waitFor(() => {
    expect(
      process.exitCode !== undefined ||
        failStartup.mock.calls.length + stderr.mock.calls.length > 0
    ).toBe(true);
  });
  return { stderr };
}

describe('launcher', () => {
  const argv = process.argv;
  const exitCode = process.exitCode;

  beforeEach(() => {
    vi.clearAllMocks();
    process.exitCode = undefined;
    resolveInstalledNativeBin.mockReturnValue(undefined);
    resolveNativeBin.mockResolvedValue({ bin: '/native/octocode-mcp' });
  });
  afterEach(() => {
    process.argv = argv;
    process.exitCode = exitCode;
    if (stdinTerminal) {
      Object.defineProperty(process.stdin, 'isTTY', stdinTerminal);
    } else {
      delete (process.stdin as { isTTY?: boolean }).isTTY;
    }
  });

  it('forwards every argument unchanged and exits with the native code', async () => {
    for (const args of [
      [],
      ['mcp'],
      ['auth', 'login'],
      ['localSearch', '{"queries":[{"path":"a b"}]}'],
      ['--flag'],
    ]) {
      execOrDelegateToNative.mockClear();
      execOrDelegateToNative.mockResolvedValue(3);
      process.exitCode = undefined;

      await launch(args);

      expect(
        execOrDelegateToNative,
        args.join(' ')
      ).toHaveBeenCalledExactlyOnceWith('/native/octocode-mcp', args);
      expect(process.exitCode).toBe(3);
    }
    expect(failStartup).not.toHaveBeenCalled();
  });

  it('answers an MCP client with the reason the binary cannot be found', async () => {
    resolveNativeBin.mockResolvedValue({ error: 'no binary for plan9' });

    for (const [args, terminal] of [
      [[], false],
      [['mcp'], true],
    ] as const) {
      failStartup.mockClear();
      await launch([...args], { terminal });
      expect(failStartup, args.join(' ')).toHaveBeenCalledExactlyOnceWith(
        'Server initialization failed: no binary for plan9'
      );
    }
    expect(execOrDelegateToNative).not.toHaveBeenCalled();
  });

  it('answers an MCP client with the reason the binary cannot start', async () => {
    execOrDelegateToNative.mockRejectedValue(new Error('spawn EACCES'));

    await launch([]);

    expect(failStartup).toHaveBeenCalledWith(
      'Server initialization failed: spawn EACCES'
    );
  });

  it('tells a person at a terminal or running a command on stderr, exit 5', async () => {
    resolveNativeBin.mockResolvedValue({ error: 'no binary for plan9' });

    for (const [args, terminal] of [
      [[], true],
      [['auth', 'status'], false],
    ] as const) {
      process.exitCode = undefined;
      const { stderr } = await launch([...args], { terminal });
      expect(stderr, args.join(' ')).toHaveBeenCalledWith(
        'no binary for plan9'
      );
      expect(process.exitCode).toBe(5);
    }
    expect(failStartup).not.toHaveBeenCalled();
  });
});
