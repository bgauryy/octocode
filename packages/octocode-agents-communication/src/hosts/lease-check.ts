// Optional host integrations share one read-only runtime admission call.
import {execFile} from 'node:child_process';
import {realpath} from 'node:fs/promises';
import {isAbsolute, relative, sep} from 'node:path';
import {promisify} from 'node:util';
import {bindingArgs, runtimeCommand, type HostBinding} from './shared/command.js';
const execute = promisify(execFile);
async function runBinary(binary: string, argv: string[]) {
  const invocation = runtimeCommand(binary, argv);
  return execute(invocation.command, invocation.args, {timeout: 2500, maxBuffer: 256 * 1024, windowsHide: true});
}
// The bound binary is this package's own runtime entry: the host process is already Node, so skip booting a second one.
async function runsHere(binary: string): Promise<boolean> {
  const {ENTRY} = await import('../runtime/cli.js');
  try { return await realpath(binary) === await realpath(ENTRY); } catch { return false; }
}
async function runInProcess(argv: string[]): Promise<{checks?: {lease?: {expiresAt?: number}}[]; ok?: unknown}> {
  const {capture} = await import('../runtime/cli.js');
  return await capture(argv) as {checks?: {lease?: {expiresAt?: number}}[]; ok?: unknown};
}
// Hosts normalize aliases differently. Admit plain paths only instead of guessing
// whether lexical normalization and filesystem traversal identify the same file.
export function plainHostPath(path: unknown): path is string {
  return typeof path === 'string' && path.length > 0 && !/[\0\u00A0\u2000-\u200A\u202F\u205F\u3000]/.test(path)
    && !/^[@~]|^file:/i.test(path) && !path.split(/[\\/]/).includes('..')
    && !(process.platform === 'win32' && (path.startsWith('/') || /^[a-z]:[^\\/]/i.test(path)));
}
export async function checkHostWrite(binding: Partial<HostBinding> | undefined, {vendorSession, cwd, path}: {vendorSession: unknown; cwd: string; path: unknown}): Promise<boolean> {
  const keys = ['binary', 'workspace', 'database', 'session'] as const;
  for (const key of keys) {
    const value = binding?.[key];
    if (typeof value !== 'string' || !value || /[\r\n\0]/.test(value)) throw Error('Missing host binding');
  }
  const bound = binding as HostBinding;
  for (const key of ['binary', 'workspace', 'database'] as const) if (!isAbsolute(bound[key])) throw Error('Host binding path must be absolute');
  if (typeof vendorSession !== 'string' || !vendorSession) throw Error('Missing native session');
  const workspace = await realpath(bound.workspace), directory = await realpath(cwd);
  const child = relative(workspace, directory);
  if (child === '..' || child.startsWith(`..${sep}`) || isAbsolute(child)) throw Error('Wrong workspace');
  if (!plainHostPath(path) || !plainHostPath(cwd)) throw Error('Use a plain path without host aliases or parent traversal');
  // The runtime owns canonical symlink and lease normalization for the plain target.
  const target = isAbsolute(path) ? path : `${directory}${sep}${path}`;
  const argv = ['check_write', JSON.stringify({paths: [{path: target}], vendorSession}), ...bindingArgs({workspace, database: bound.database, session: bound.session})];
  const result = await runsHere(bound.binary) ? await runInProcess(argv) : JSON.parse((await runBinary(bound.binary, argv)).stdout);
  const expiry = result.checks?.[0]?.lease?.expiresAt;
  return result.ok === true && result.checks?.length === 1 && Number.isSafeInteger(expiry) && expiry > Date.now();
}
