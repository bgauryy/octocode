import { McpServer as BaseMcpServer } from '@modelcontextprotocol/server';
import { patchToolConfig, wrapToolHandle, type LeanHookState } from './mcp.js';
import type { LeanMcpOptions } from './types.js';

type BaseServerInfo = ConstructorParameters<typeof BaseMcpServer>[0];
type BaseServerOptions = NonNullable<ConstructorParameters<typeof BaseMcpServer>[1]>;

const LEAN_STATE_SYMBOL = Symbol.for('@octocodeai/octocode-lean-protocols/mcp-server-state');

/** Options accepted by `new McpServer(serverInfo, options)` from `@octocodeai/octocode-lean-protocols/mcp`. */
export interface LeanMcpServerOptions extends BaseServerOptions {
  /** Lean JSON Schema normalization options applied to every registered tool. */
  lean?: LeanMcpOptions;
}

/**
 * Drop-in `McpServer` subclass for `@modelcontextprotocol/server` (v2).
 *
 * Swap `import { McpServer } from '@modelcontextprotocol/server'` to
 * `import { McpServer } from '@octocodeai/octocode-lean-protocols/mcp'` and every registered
 * tool automatically serves Lean JSON Schema on `tools/list` while validating `tools/call`
 * against the original unmodified Zod 4 schema.
 */
export class LeanMcpServer extends BaseMcpServer {
  readonly [LEAN_STATE_SYMBOL]: LeanHookState;

  constructor(serverInfo: BaseServerInfo, options?: LeanMcpServerOptions) {
    const { lean, ...serverOptions } = options ?? {};
    super(serverInfo, Object.keys(serverOptions).length > 0 ? serverOptions : undefined);
    const { includeOutputSchema = true, ...simplifyOptions } = lean ?? {};
    this[LEAN_STATE_SYMBOL] = { simplifyOptions, includeOutputSchema };
  }
}

// Defined on `LeanMcpServer.prototype` (not as an own instance property) so subclasses can
// cleanly override `registerTool` and call `super.registerTool(...)` while inheriting all
// generic overloads of `BaseMcpServer.registerTool` without mutating `BaseMcpServer.prototype`.
Object.defineProperty(LeanMcpServer.prototype, 'registerTool', {
  configurable: true,
  writable: true,
  enumerable: false,
  value(this: LeanMcpServer, name: string, config: unknown, cb: unknown) {
    const state = this[LEAN_STATE_SYMBOL];
    const handle = BaseMcpServer.prototype.registerTool.call(
      this,
      name,
      patchToolConfig(config, state) as Parameters<BaseMcpServer['registerTool']>[1],
      cb as Parameters<BaseMcpServer['registerTool']>[2],
    );
    return wrapToolHandle(handle, state);
  },
});

export { LeanMcpServer as McpServer };
export type { LeanMcpOptions };
