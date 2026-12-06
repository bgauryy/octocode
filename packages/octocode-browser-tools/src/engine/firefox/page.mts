// One browsing context over a BiDi client: evaluate, call page scripts, locate nodes, send input.
import type { BidiClient } from './bidi.mjs';

export type Remote = {
  type: string;
  value?: unknown;
  sharedId?: string;
  handle?: string;
};
export type NodeRef = { sharedId: string };

const SPECIAL_NUMBERS: Record<string, number> = {
  NaN: NaN,
  Infinity: Infinity,
  '-Infinity': -Infinity,
  '-0': -0,
};

/** A BiDi remote value as plain JSON-able data; nodes become their shared reference. */
export function fromRemote(remote: Remote | undefined): unknown {
  if (!remote) return undefined;
  const { type, value } = remote;
  switch (type) {
    case 'undefined':
      return undefined;
    case 'null':
      return null;
    case 'string':
    case 'boolean':
      return value;
    case 'number':
      return typeof value === 'string'
        ? (SPECIAL_NUMBERS[value] ?? Number(value))
        : value;
    case 'bigint':
      return `${String(value)}n`;
    case 'array':
    case 'set':
    case 'nodelist':
    case 'htmlcollection':
      return Array.isArray(value)
        ? value.map(item => fromRemote(item as Remote))
        : `[${type}]`;
    case 'object':
      return Array.isArray(value)
        ? Object.fromEntries(
            (value as [unknown, Remote][]).map(([key, item]) => [
              typeof key === 'string' ? key : String(fromRemote(key as Remote)),
              fromRemote(item),
            ])
          )
        : '[object]';
    case 'map':
      return Array.isArray(value)
        ? (value as [unknown, Remote][]).map(([key, item]) => [
            typeof key === 'string' ? key : fromRemote(key as Remote),
            fromRemote(item),
          ])
        : '[map]';
    case 'date':
      return value;
    case 'regexp': {
      const v = value as { pattern: string; flags?: string };
      return `/${v.pattern}/${v.flags ?? ''}`;
    }
    case 'node':
      return {
        node:
          (value as { localName?: string } | undefined)?.localName ?? 'node',
        sharedId: remote.sharedId,
      };
    default:
      return `[${type}]`;
  }
}

type ScriptReply = {
  type: 'success' | 'exception';
  result?: Remote;
  exceptionDetails?: { text?: string; exception?: Remote };
};

/** The page exception text of a failed script, with the thrown message when it has one. */
function exceptionText(reply: ScriptReply) {
  const thrown = reply.exceptionDetails?.exception;
  const message = thrown ? fromRemote(thrown) : undefined;
  return typeof message === 'string' && message
    ? message
    : (reply.exceptionDetails?.text ?? 'page script failed');
}

export type Key = { type: 'keyDown' | 'keyUp'; value: string };

export class FfPage {
  constructor(
    readonly client: BidiClient,
    readonly context: string,
    readonly deadline: () => number
  ) {}

  /** Milliseconds left before the step deadline (at least 1). */
  remaining() {
    return Math.max(1, this.deadline() - Date.now());
  }

  private send(method: string, params: Record<string, unknown>) {
    return this.client.send(method, params, this.remaining());
  }

  async evaluate(expression: string, awaitPromise = true): Promise<unknown> {
    const reply = (await this.send('script.evaluate', {
      expression,
      target: { context: this.context },
      awaitPromise,
      resultOwnership: 'none',
      userActivation: false,
    })) as ScriptReply;
    if (reply.type === 'exception') throw new Error(exceptionText(reply));
    return fromRemote(reply.result);
  }

  /** Calls a page function; elements pass as shared references, params as one JSON string. */
  async call(
    functionDeclaration: string,
    params: unknown,
    element?: NodeRef
  ): Promise<Remote | undefined> {
    const reply = (await this.send('script.callFunction', {
      functionDeclaration,
      target: { context: this.context },
      awaitPromise: true,
      resultOwnership: 'none',
      serializationOptions: { maxObjectDepth: 6, maxDomDepth: 0 },
      arguments: [
        ...(element ? [{ type: 'node', sharedId: element.sharedId }] : []),
        { type: 'string', value: JSON.stringify(params ?? {}) },
      ],
    })) as ScriptReply;
    if (reply.type === 'exception') throw new Error(exceptionText(reply));
    return reply.result;
  }

  async callValue(
    functionDeclaration: string,
    params: unknown,
    element?: NodeRef
  ) {
    return fromRemote(await this.call(functionDeclaration, params, element));
  }

  async locateCss(selector: string): Promise<NodeRef[]> {
    const reply = (await this.send('browsingContext.locateNodes', {
      context: this.context,
      locator: { type: 'css', value: selector },
    })) as { nodes: Remote[] };
    return reply.nodes.map(node => ({ sharedId: node.sharedId as string }));
  }

  async locateAccessible(
    role: string | undefined,
    name: string | undefined
  ): Promise<NodeRef[]> {
    const reply = (await this.send('browsingContext.locateNodes', {
      context: this.context,
      locator: {
        type: 'accessibility',
        value: {
          ...(role ? { role } : {}),
          ...(name === undefined ? {} : { name }),
        },
      },
    })) as { nodes: Remote[] };
    return reply.nodes.map(node => ({ sharedId: node.sharedId as string }));
  }

  async performActions(actions: unknown[]) {
    await this.send('input.performActions', { context: this.context, actions });
    await this.send('input.releaseActions', { context: this.context }).catch(
      () => undefined
    );
  }

  pointer(steps: unknown[]) {
    return this.performActions([
      {
        type: 'pointer',
        id: 'mouse',
        parameters: { pointerType: 'mouse' },
        actions: steps,
      },
    ]);
  }

  keys(keys: Key[]) {
    return this.performActions([
      { type: 'key', id: 'keyboard', actions: keys },
    ]);
  }

  async navigate(url: string) {
    await this.send('browsingContext.navigate', {
      context: this.context,
      url,
      wait: 'complete',
    });
  }

  async reload(ignoreCache: boolean) {
    await this.send('browsingContext.reload', {
      context: this.context,
      ignoreCache,
      wait: 'complete',
    });
  }

  async traverse(delta: number) {
    await this.send('browsingContext.traverseHistory', {
      context: this.context,
      delta,
    });
  }

  raw(method: string, params: Record<string, unknown>) {
    return this.send(method, { context: this.context, ...params });
  }
}
