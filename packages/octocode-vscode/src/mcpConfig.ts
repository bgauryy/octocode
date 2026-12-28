import * as fs from 'fs/promises';
import * as path from 'path';
import { randomUUID } from 'crypto';
import { readJsonFile } from './jsonUtils';

export const MCP_COMMAND = 'npx';
export const MCP_ARGS = ['-y', '@octocodeai/octocode-mcp@latest'];
export type ConfigKey = 'mcpServers' | 'servers';
type JsonObject = Record<string, unknown>;

function object(value: unknown): value is JsonObject {
  return value !== null && typeof value === 'object' && !Array.isArray(value);
}

async function readConfig(file: string, key: ConfigKey) {
  const config = await readJsonFile<unknown>(file);
  if (config === undefined) return {};
  if (!object(config) || (key in config && !object(config[key]))) {
    throw new Error(`Invalid MCP configuration at ${file}`);
  }
  const servers = config[key] as JsonObject | undefined;
  if (servers && 'octocode' in servers) {
    const server = servers.octocode;
    if (!object(server) || ('env' in server && !object(server.env))) {
      throw new Error(`Invalid Octocode server configuration at ${file}`);
    }
  }
  return config;
}

/**
 * GH_TOKEN has token priority 0, so the signed-in token wins over an inherited
 * GITHUB_TOKEN. Earlier extension versions wrote GITHUB_TOKEN and then
 * OCTOCODE_TOKEN; drop both so a stale secret cannot linger.
 */
export const MCP_TOKEN_ENV = 'GH_TOKEN';
const EARLIER_TOKEN_ENVS = ['GITHUB_TOKEN', 'OCTOCODE_TOKEN'];

function setToken(server: JsonObject, token: string | undefined) {
  const env = { ...(server.env as JsonObject | undefined) };
  for (const name of EARLIER_TOKEN_ENVS) delete env[name];
  if (token) env[MCP_TOKEN_ENV] = token;
  else delete env[MCP_TOKEN_ENV];
  if (Object.keys(env).length) server.env = env;
  else delete server.env;
}

/**
 * The setting that lists the local tools (`local.enabled`). The server lists
 * the GitHub and package tools only by default; the extension runs in an
 * editor with a project open, so it turns the local tools on in every entry it
 * installs, new or already present, and in the Start Server process. A value
 * the user already set (in the entry, or in the editor's environment for Start
 * Server) stays.
 */
export const MCP_LOCAL_TOOLS_ENV = 'OCTOCODE_ENABLE_LOCAL';

export function defaultLocalTools(env: Record<string, unknown>): void {
  env[MCP_LOCAL_TOOLS_ENV] ??= 'true';
}

function setLocalTools(server: JsonObject) {
  const env = { ...(server.env as JsonObject | undefined) };
  defaultLocalTools(env);
  server.env = env;
}

async function writeConfig(file: string, config: JsonObject) {
  await fs.mkdir(path.dirname(file), { recursive: true });
  const temporary = `${file}.${randomUUID()}.tmp`;
  try {
    await fs.writeFile(temporary, JSON.stringify(config, null, 2), {
      encoding: 'utf8',
      mode: 0o600,
      flag: 'wx',
    });
    await fs.rename(temporary, file);
  } finally {
    await fs.rm(temporary, { force: true });
  }
}

const writes = new Map<string, Promise<unknown>>();

async function serialize<T>(
  file: string,
  action: () => Promise<T>
): Promise<T> {
  const key = path.resolve(file);
  const previous = writes.get(key) ?? Promise.resolve();
  const current = previous.catch(() => {}).then(action);
  writes.set(key, current);
  try {
    return await current;
  } finally {
    if (writes.get(key) === current) writes.delete(key);
  }
}

export async function configureMcpServer(
  file: string,
  token: string | undefined,
  key: ConfigKey = 'mcpServers'
): Promise<'installed' | 'unchanged'> {
  return serialize(file, async () => {
    const config = await readConfig(file, key);
    const servers = (config[key] ?? {}) as JsonObject;
    const existing = servers.octocode;
    const server: JsonObject = {
      ...(existing as JsonObject | undefined),
      command: MCP_COMMAND,
      type: 'stdio',
      args: [...MCP_ARGS],
    };
    setToken(server, token);
    setLocalTools(server);
    if (JSON.stringify(existing) === JSON.stringify(server)) return 'unchanged';
    servers.octocode = server;
    config[key] = servers;
    await writeConfig(file, config);
    return 'installed';
  });
}

export async function updateMcpConfigToken(
  file: string,
  token: string | undefined,
  key: ConfigKey = 'mcpServers'
): Promise<void> {
  return serialize(file, async () => {
    const config = await readConfig(file, key);
    const servers = config[key] as JsonObject | undefined;
    if (!servers?.octocode) return;
    setToken(servers.octocode as JsonObject, token);
    await writeConfig(file, config);
  });
}
