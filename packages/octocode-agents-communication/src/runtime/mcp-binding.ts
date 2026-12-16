/** One connection's pending, externally owned or managed coordination identity. */
import { createHash } from 'node:crypto';
import * as catalog from './catalog.js';
import { databasePath } from './config.js';
import { ValidationError } from './errors.js';
import { claimDeliveryOwner, deliveryOwnerLive, OWNED_ELSEWHERE } from './owner-lock.js';
import { autoInitialize, initialize } from './sessions.js';
import { Store } from './store.js';
import { isBlank } from './text.js';
import { mcpInstructions } from './mcp-instructions.js';
import { callerIdentity } from './caller.js';

export interface McpArgs {
  session?: string;
  database?: string;
  workspace: string;
  vendor?: string;
  name?: string;
  tools?: string;
  managed: boolean;
  autoSession?: boolean;
}

export function isAutoSessionEnabled(args: Pick<McpArgs, 'autoSession' | 'managed' | 'session'>): boolean {
  if (args.managed || args.session) return false;
  if (args.autoSession) return true;
  const env = process.env.COMMUNICATION_AUTO_SESSION?.trim().toLowerCase();
  return env === '1' || env === 'true';
}

export class McpBinding {
  store: Store | null = null;
  session = '';
  managed = false;
  private owner: Awaited<ReturnType<typeof claimDeliveryOwner>> | null = null;
  private leave = false;

  constructor(private readonly args: McpArgs) {}

  private effectiveTools(): string | undefined {
    return this.args.tools ?? (isAutoSessionEnabled(this.args) ? 'editing' : undefined);
  }

  private open(create: boolean): Store {
    return this.store = new Store(databasePath(this.args.database), this.args.workspace, false, create);
  }

  async start(): Promise<void> {
    if (isAutoSessionEnabled(this.args)) {
      const store = this.open(true);
      try {
        const vendor = this.args.vendor && !isBlank(this.args.vendor) ? this.args.vendor : 'mcp-host';
        const digest = createHash('sha256')
          .update(`${store.workspace}:${process.ppid}`)
          .digest('hex')
          .slice(0, 16);
        const vendorSession = `auto:${digest}`;
        const name = this.args.name && !isBlank(this.args.name) ? this.args.name : `agent-${process.ppid}`;
        const bound = autoInitialize(store, { name, vendor, vendorSession });
        this.session = bound.session;
        if (!deliveryOwnerLive(store.database, bound.session)) {
          this.leave = bound.created;
          try {
            await this.own();
          } catch (error) {
            // A connection that won the lock after our probe owns this identity; we only borrow it.
            if (!(error instanceof Error) || error.message !== OWNED_ELSEWHERE) throw error;
          }
        }
      } catch (error) {
        await this.close();
        throw error;
      }
      return;
    }
    if (!this.args.managed) {
      if (this.args.session) {
        const store = this.open(false);
        this.session = store.known(this.args.session).id;
      }
      return;
    }
    const vendor = this.args.vendor;
    if (vendor === undefined || isBlank(vendor)) throw new ValidationError('--vendor required for managed MCP');
    const create = !this.args.session;
    const input = { name: this.args.name ?? '', vendor };
    if (create) catalog.command('join', input);
    const store = this.open(create);
    if (this.args.session) {
      this.session = this.args.session;
      if (store.known(this.session, false).vendor !== vendor) throw new ValidationError('Vendor mismatch for managed MCP identity');
    } else {
      this.session = (await store.call('', 'join', input)).id;
      this.leave = true;
    }
    await this.own();
  }

  async init(value: unknown): Promise<void> {
    if (this.session) throw new ValidationError('This MCP connection is already initialized');
    const { input } = catalog.command('join', value);
    catalog.text(input, 'name');
    catalog.text(input, 'vendor');
    if (input.vendorSession !== undefined) catalog.text(input, 'vendorSession');
    const store = this.open(true);
    try {
      const binding = initialize(store, input);
      this.session = binding.session;
      this.leave = binding.created;
      if (binding.created) await this.own();
    } catch (error) {
      await this.close();
      throw error;
    }
  }

  private async own(): Promise<void> {
    const store = this.store!;
    try {
      this.owner = await claimDeliveryOwner(store.database, this.session);
    } catch (error) {
      // Failing to acquire ownership never authorizes ending a concurrent owner's identity.
      this.leave = false;
      throw error;
    }
    this.manual();
    await store.present(this.session);
    this.leave = true;
    this.managed = true;
  }

  private manual(): void {
    if (this.store!.db.value("SELECT EXISTS(SELECT 1 FROM attachments WHERE session=? AND transport!='raw')", [this.session])) {
      throw new ValidationError('Managed MCP owns manual inbox presence only; use plain mcp alongside the existing native delivery owner');
    }
  }

  async renew(): Promise<void> {
    this.manual();
    await this.store!.call(this.session, 'heartbeat', { renewLeases: true });
  }

  describe() {
    const store = this.store!;
    const identity = store.known(this.session, false);
    return { session: this.session, caller: callerIdentity(identity), workspace: store.workspace, coordinationScope: store.coordinationScope,
      branch: identity.branch ?? null, tools: catalog.selectedTools(this.effectiveTools()).map(tool => tool.name) };
  }

  instructions(): string {
    return this.session
      ? mcpInstructions(this.describe(), this.managed, catalog.selectedTools(this.effectiveTools()))
      : 'Introduce yourself with init: preserve your existing agent name and vendor (provider/host label). Supply vendorSession when you know your exact current native ID; never invent it or copy a peer identity. Initialization returns binding.caller to include on subsequent tool calls. Static MCP hosts that ignore notifications/tools/list_changed must start the server with --auto-session (COMMUNICATION_AUTO_SESSION=1), --session <id>, or --managed --vendor <host>; raw CLI join identities expire in 60s unless renewed via heartbeat.';
  }

  async close(): Promise<void> {
    try {
      if (this.leave && this.session) await this.store?.call(this.session, 'leave', {});
    } finally {
      try { await this.owner?.release(); }
      finally {
        this.store?.close();
        this.store = null;
        this.session = '';
        this.owner = null;
        this.leave = false;
        this.managed = false;
      }
    }
  }
}

export function initTool() {
  return { name: 'init', description: 'Create a managed identity or reuse an exact live vendorSession binding under its external lifecycle owner. Returns tools/instructions; disappears after success.',
    inputSchema: catalog.definition('join').inputSchema,
    annotations: { readOnlyHint: false, destructiveHint: false, openWorldHint: false } };
}
