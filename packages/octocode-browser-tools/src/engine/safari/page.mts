// One browser window (a tab) over a WebDriver session: evaluate, call page scripts, locate nodes, send input.
import {
  elementId,
  elementRef,
  SafariError,
  type WebDriverSession,
} from './webdriver.mjs';

export type NodeRef = { sharedId: string };
export type Key = { type: 'keyDown' | 'keyUp'; value: string };

/** A WebDriver value as plain data; element references become `{ sharedId }`. */
export function fromWire(value: unknown): unknown {
  const id = elementId(value);
  if (id !== undefined) return { sharedId: id };
  if (Array.isArray(value)) return value.map(fromWire);
  if (typeof value === 'object' && value !== null)
    return Object.fromEntries(
      Object.entries(value).map(([key, item]) => [key, fromWire(item)])
    );
  return value;
}

const STALE = /stale element|no such element/i;
/** Whether an error says the element is gone from the page. */
export const isDetached = (error: unknown) =>
  error instanceof SafariError
    ? error.code === 'stale element reference' ||
      error.code === 'no such element' ||
      STALE.test(error.message)
    : STALE.test(String(error));

const DONE = `const done = arguments[arguments.length - 1];
const fail = e => done({ ok: false, e: String((e && e.message) || e) });`;
const ASYNC_DIRECT = (expression: string) =>
  `${DONE} try { Promise.resolve(${expression}).then(v => done({ ok: true, v }), fail); } catch (e) { fail(e); }`;
const ASYNC_EVAL = (expression: string) =>
  `${DONE} try { Promise.resolve((0, eval)(${JSON.stringify(expression)})).then(v => done({ ok: true, v }), fail); } catch (e) { fail(e); }`;

export class SfPage {
  constructor(
    readonly wd: WebDriverSession,
    readonly context: string,
    readonly deadline: () => number
  ) {}

  /** Milliseconds left before the step deadline (at least 1). */
  remaining() {
    return Math.max(1, this.deadline() - Date.now());
  }

  /** Evaluates an expression in the page; promises are awaited unless `awaitPromise` is false. */
  async evaluate(expression: string, awaitPromise = true): Promise<unknown> {
    if (!awaitPromise) {
      const value = await this.wd.executeSync(
        `/*octo:evaluate*/ return (${expression});`,
        [],
        this.remaining()
      );
      return fromWire(value);
    }
    const run = async (script: string) => {
      const reply = (await this.wd.executeAsync(
        `/*octo:evaluate*/ ${script}`,
        [],
        this.remaining()
      )) as { ok: boolean; v?: unknown; e?: string };
      if (!reply?.ok) throw new Error(reply?.e ?? 'page script failed');
      return fromWire(reply.v);
    };
    try {
      return await run(ASYNC_DIRECT(`(${expression})`));
    } catch (error) {
      // Statements and trailing semicolons are not an expression: evaluate them as a script instead.
      if (
        error instanceof SafariError &&
        /syntax|unexpected/i.test(error.message)
      )
        return run(ASYNC_EVAL(expression));
      throw error;
    }
  }

  /** Calls a named page function: the element (if any) and the params as one JSON string are its arguments. */
  async call(
    name: string,
    functionDeclaration: string,
    params: unknown,
    element?: NodeRef
  ): Promise<unknown> {
    const value = await this.wd.executeSync(
      `/*octo:${name}*/ return (${functionDeclaration}).apply(null, arguments);`,
      [
        ...(element ? [elementRef(element.sharedId)] : []),
        JSON.stringify(params ?? {}),
      ],
      this.remaining()
    );
    return fromWire(value);
  }

  /** Calls a page function declared with `this` as the element (the action cache's element describer). */
  async callOn(
    name: string,
    functionDeclaration: string,
    element: NodeRef
  ): Promise<unknown> {
    const value = await this.wd.executeSync(
      `/*octo:${name}*/ return (${functionDeclaration}).apply(arguments[0], []);`,
      [elementRef(element.sharedId)],
      this.remaining()
    );
    return fromWire(value);
  }

  async locateCss(selector: string): Promise<NodeRef[]> {
    const nodes = await this.wd.findElements(selector, this.remaining());
    return nodes.map(node => ({ sharedId: elementId(node) as string }));
  }

  click(node: NodeRef) {
    return this.wd.elementClick(node.sharedId, this.remaining());
  }

  sendKeys(node: NodeRef, text: string) {
    return this.wd.elementSendKeys(node.sharedId, text, this.remaining());
  }

  async performActions(actions: unknown[]) {
    try {
      await this.wd.performActions(actions, this.remaining());
    } finally {
      await this.wd.releaseActions(this.remaining()).catch(() => undefined);
    }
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

  navigate(url: string) {
    return this.wd.navigateTo(url, this.remaining());
  }
  reload() {
    return this.wd.refresh(this.remaining());
  }
  traverse(delta: number) {
    return delta < 0
      ? this.wd.back(this.remaining())
      : this.wd.forward(this.remaining());
  }
}
