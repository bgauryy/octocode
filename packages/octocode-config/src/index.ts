// @octocodeai/config — Octocode home, `.env` policy, and config contract
// metadata for every TypeScript surface (CLI launcher, MCP server, VS Code,
// skills). Configuration itself is resolved by the native runtime from the same
// contract; this entry is zero-dependency (Node builtins only). The `./schema`
// subpath re-exports `@octocodeai/octocode-core`.

export { CONFIG_FIELDS, ENV_TOKEN_VARS } from './config/contract.generated.js';
export type { RuntimeSurface } from './config/contract.generated.js';
export { DEFAULT_CONFIG, configFieldEnvName } from './config/helpers.js';
export { getOctocodeHome } from './home.js';
export {
  loadOctocodeEnv,
  applyOctocodeEnv,
  propagateOctocodeEnv,
} from './dotenv.js';
export { devOverridesAllowed } from './config/devOverrides.js';
export { getKey, keyFiles, listKeys, setKey, runKeysCli } from './keys.js';
export type {
  KeyFiles,
  KeyLookup,
  KeyOptions,
  KeyScope,
  KeySource,
  KeyStatus,
  KeysCliResult,
} from './keys.js';
export { API_KEYS, TOOL_PRESETS } from './config/contract.generated.js';
export type { ApiKeySpec } from './config/contract.generated.js';
