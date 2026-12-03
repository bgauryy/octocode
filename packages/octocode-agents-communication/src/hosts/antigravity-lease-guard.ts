// Optional Antigravity structured-edit admission: a PreToolUse command hook that runs this bundled file under Node.
import {isAbsolute} from 'node:path';
import {parseArgs} from 'node:util';
import {fileURLToPath} from 'node:url';

import {checkHostWrite} from './lease-check.js';
import {realpath} from '../runtime/paths.js';
import {isObject} from '../runtime/validation.js';
// Structured edit tools in Antigravity and the args field naming the file each one writes.
const EDIT_TOOLS: Record<string, string> = {write_file: 'Path', edit_file: 'Path'};
const allow = () => ({decision: 'allow' as const});
const deny = (reason: string) => ({decision: 'deny' as const, reason});
const options = Object.fromEntries(['binary', 'workspace', 'database', 'session', 'host-session'].map(name => [name, {type: 'string'}]));
async function input(): Promise<unknown> {
  const chunks: Buffer[] = []; let bytes = 0;
  const timer = setTimeout(() => process.stdin.destroy(Error('Hook input timed out')), 1500);
  try {
    for await (const chunk of process.stdin) {
      bytes += chunk.length;
      if (bytes > 1024 * 1024) throw Error('Hook input exceeds 1 MiB');
      chunks.push(chunk);
    }
    return JSON.parse(Buffer.concat(chunks).toString('utf8'));
  } finally { clearTimeout(timer); }
}
type Values = Record<string, string | boolean | undefined>;
function validate(values: Values): asserts values is Record<string, string> {
  for (const key of Object.keys(options)) {
    if (typeof values[key] !== 'string' || !values[key] || /[\r\n\0]/.test(values[key] as string)) throw Error(`Missing or invalid --${key}`);
  }
  for (const key of ['binary', 'workspace', 'database']) if (!isAbsolute(values[key] as string)) throw Error(`--${key} must be absolute`);
}
function configuration(values: Values) {
  validate(values);
  if (process.platform === 'win32') throw Error('This config preview requires a POSIX command shell');
  const quote = (value: string) => `'${value.replaceAll("'", "'\\''")}'`;
  const command = [process.execPath, fileURLToPath(import.meta.url), ...Object.keys(options).flatMap(key => [`--${key}`, values[key]])].map(quote).join(' ');
  process.stderr.write(`${JSON.stringify({type: 'leaseGuard', vendor: 'antigravity', configured: false,
    supportedOperations: Object.keys(EDIT_TOOLS), advisory: true,
    reason: 'Preview only: merge these synchronous hooks into the intended session. run_command/call_mcp_tool/custom tools and OS writes are not fenced.'})}\n`);
  return {'octocode-agents-communication-guard': {PreToolUse: [{matcher: `^(${Object.keys(EDIT_TOOLS).join('|')})$`, hooks: [{type: 'command', command, timeout: 10}]}]}};
}
function resolves(path: unknown): string | null {
  if (typeof path !== 'string' || !path.trim() || !isAbsolute(path)) return null;
  try { return realpath(path, true); } catch { return null; }
}
async function guard(values: Values) {
  const event = await input();
  if (!isObject(event) || event.hookEventName !== 'PreToolUse') return {};
  const toolCall = isObject(event.toolCall) ? event.toolCall : null;
  const toolName = toolCall?.name;
  // A broad PreToolUse matcher must delegate read, shell, MCP or custom tools without auto-approving them.
  if (typeof toolName !== 'string' || !Object.hasOwn(EDIT_TOOLS, toolName)) return allow();
  validate(values);
  if (event.conversationId !== values['host-session']) throw Error('Wrong native session');
  if (event.agent_id !== undefined && event.agent_id !== null) {
    return deny('File edit blocked: subagents cannot write under the parent communication lease.');
  }
  const pathField = EDIT_TOOLS[toolName]!;
  const rawPath = isObject(toolCall?.args) ? toolCall.args[pathField] : undefined;
  let cwd: string | undefined;
  if (typeof event.cwd === 'string' && event.cwd.trim() !== '') {
    cwd = event.cwd;
  } else if (event.cwd === '' && Array.isArray(event.workspacePaths) && typeof rawPath === 'string' && isAbsolute(rawPath)) {
    const expected = realpath(values.workspace, true);
    if (event.workspacePaths.some(root => resolves(root) === expected)) cwd = values.workspace;
  }
  if (!cwd) throw Error('Missing hook working directory');
  const covered = await checkHostWrite(values, {vendorSession: event.conversationId, cwd, path: rawPath});
  if (!covered) return deny('File edit blocked: acquire or renew your own covering communication lease, then retry.');
  // decision: "allow" delegates to the next hook or default policy without auto-approving.
  return allow();
}
try {
  const {values} = parseArgs({options: {...options, config: {type: 'boolean'}, help: {type: 'boolean'}}, strict: true});
  const result = values.help
    ? {usage: 'node antigravity-lease-guard.js [--config] --binary ABSOLUTE_CLI --workspace ABSOLUTE_REPO --database ABSOLUTE_DB --session DB_ID --host-session CONVERSATION_ID', coverage: 'PreToolUse write_file/edit_file only; raw CLI needs no Node. Config is a preview and writes no settings.'}
    : values.config ? configuration(values) : await guard(values);
  process.stdout.write(`${JSON.stringify(result)}\n`);
} catch {
  if (process.argv.includes('--config')) {
    process.stderr.write('Invalid lease guard configuration. Use --help for required absolute paths and session bindings.\n');
    process.exitCode = 1;
  } else process.stdout.write(`${JSON.stringify(deny('File edit blocked because live lease ownership or the host binding could not be verified.'))}\n`);
}
