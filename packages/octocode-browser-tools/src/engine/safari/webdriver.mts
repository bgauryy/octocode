// Zero-dependency W3C WebDriver HTTP client for safaridriver: one session, fetch with an explicit timeout per call.

export const ELEMENT_KEY = 'element-6066-11e4-a52e-4f735466cecf';
export type ElementRef = { [ELEMENT_KEY]: string };
export const elementRef = (id: string): ElementRef => ({ [ELEMENT_KEY]: id });
export const elementId = (value: unknown): string | undefined =>
  typeof value === 'object' &&
  value !== null &&
  typeof (value as Record<string, unknown>)[ELEMENT_KEY] === 'string'
    ? ((value as Record<string, unknown>)[ELEMENT_KEY] as string)
    : undefined;

export const REMOTE_AUTOMATION_HELP =
  "Run 'safaridriver --enable' once in macOS Terminal, or in Safari choose Develop > Developer Settings > Allow Remote Automation. If Develop is hidden, enable Safari > Settings > Advanced > Show features for web developers.";

/** A WebDriver error: `code` is the W3C error code (`no such element`, `unexpected alert open`, ...). */
export class SafariError extends Error {
  constructor(
    message: string,
    readonly code?: string,
    readonly data?: unknown
  ) {
    super(message);
    this.name = 'SafariError';
  }
}

export const DEFAULT_TIMEOUT_MS = 30000;

type Reply = { value?: unknown };
type ErrorValue = { error?: string; message?: string; data?: unknown };

function remediate(code: string | undefined, message: string): string {
  // Safari repeats the setup steps in its refusal. Keep the complete fix
  // inside the CLI's bounded error even with a long driver message.
  if (
    /must enable.*remote automation|remote automation is (disabled|off)/i.test(
      message
    )
  )
    return `Safari remote automation is disabled. ${REMOTE_AUTOMATION_HELP}`;
  if (code === 'session not created' || /remote automation/i.test(message))
    return `Safari refused the WebDriver session (${message.trim() || 'session not created'}). ${REMOTE_AUTOMATION_HELP}`;
  return message;
}

/** Plain JSON request against a driver base URL. Throws SafariError for WebDriver errors and unreachable drivers. */
export async function webdriverRequest(
  base: string,
  method: string,
  path: string,
  body?: unknown,
  timeoutMs = DEFAULT_TIMEOUT_MS
): Promise<unknown> {
  let response: Response;
  try {
    response = await fetch(`${base}${path}`, {
      method,
      headers:
        body === undefined ? undefined : { 'content-type': 'application/json' },
      body:
        body === undefined
          ? method === 'POST'
            ? '{}'
            : undefined
          : JSON.stringify(body),
      signal: AbortSignal.timeout(Math.max(1, timeoutMs)),
    });
  } catch (error) {
    const name = (error as Error).name;
    if (name === 'TimeoutError' || name === 'AbortError')
      throw new SafariError(
        `${method} ${path} timed out after ${timeoutMs}ms`,
        'timeout'
      );
    throw new SafariError(
      `safaridriver at ${base} did not answer: ${(error as Error).message}`,
      'unreachable'
    );
  }
  const text = await response.text();
  let parsed: Reply = {};
  try {
    parsed = text ? (JSON.parse(text) as Reply) : {};
  } catch {
    throw new SafariError(
      `safaridriver sent a non-JSON reply (HTTP ${response.status}): ${text.slice(0, 200)}`,
      'invalid response'
    );
  }
  const value = parsed.value;
  if (
    !response.ok ||
    (typeof value === 'object' &&
      value !== null &&
      typeof (value as ErrorValue).error === 'string')
  ) {
    const failure = (value ?? {}) as ErrorValue;
    const message = failure.message ?? `HTTP ${response.status}`;
    throw new SafariError(
      remediate(failure.error, message),
      failure.error,
      failure.data
    );
  }
  return value;
}

export type DialogPolicy =
  'accept' | 'dismiss' | { accept?: boolean; promptText?: string };

/** One WebDriver session: every method is one W3C endpoint. */
export class WebDriverSession {
  constructor(
    readonly driverPort: number,
    readonly sessionId: string,
    readonly version?: string
  ) {}

  /** Opens a session on a running driver; surfaces the Remote Automation remediation when Safari refuses. */
  static async create(driverPort: number, timeoutMs = 60000) {
    const value = (await webdriverRequest(
      `http://127.0.0.1:${driverPort}`,
      'POST',
      '/session',
      { capabilities: { alwaysMatch: { browserName: 'safari' } } },
      timeoutMs
    )) as { sessionId?: string; capabilities?: Record<string, unknown> };
    if (!value?.sessionId)
      throw new SafariError(
        `safaridriver created no session. ${REMOTE_AUTOMATION_HELP}`,
        'session not created'
      );
    const version = value.capabilities?.browserVersion;
    return new WebDriverSession(
      driverPort,
      value.sessionId,
      typeof version === 'string' ? version : undefined
    );
  }

  /** Waits until the driver answers GET /status. */
  static async waitReady(driverPort: number, timeoutMs: number) {
    const end = Date.now() + timeoutMs;
    let last = 'no answer';
    while (Date.now() < end) {
      try {
        await webdriverRequest(
          `http://127.0.0.1:${driverPort}`,
          'GET',
          '/status',
          undefined,
          2000
        );
        return;
      } catch (error) {
        last = (error as Error).message;
        await new Promise(resolve => setTimeout(resolve, 100));
      }
    }
    throw new SafariError(
      `safaridriver was not ready within ${timeoutMs}ms (${last})`,
      'unreachable'
    );
  }

  private request(
    method: string,
    path: string,
    body?: unknown,
    timeoutMs = DEFAULT_TIMEOUT_MS
  ) {
    return webdriverRequest(
      `http://127.0.0.1:${this.driverPort}`,
      method,
      `/session/${this.sessionId}${path}`,
      body,
      timeoutMs
    );
  }

  async deleteSession(timeoutMs = 5000) {
    await this.request('DELETE', '', undefined, timeoutMs);
  }
  async navigateTo(url: string, timeoutMs?: number) {
    await this.request('POST', '/url', { url }, timeoutMs);
  }
  async getUrl(timeoutMs?: number) {
    return String(await this.request('GET', '/url', undefined, timeoutMs));
  }
  async getTitle(timeoutMs?: number) {
    return String(await this.request('GET', '/title', undefined, timeoutMs));
  }
  async back(timeoutMs?: number) {
    await this.request('POST', '/back', {}, timeoutMs);
  }
  async forward(timeoutMs?: number) {
    await this.request('POST', '/forward', {}, timeoutMs);
  }
  async refresh(timeoutMs?: number) {
    await this.request('POST', '/refresh', {}, timeoutMs);
  }
  async getWindowHandles(timeoutMs?: number) {
    return (await this.request(
      'GET',
      '/window/handles',
      undefined,
      timeoutMs
    )) as string[];
  }
  async getWindowHandle(timeoutMs?: number) {
    return String(await this.request('GET', '/window', undefined, timeoutMs));
  }
  async switchToWindow(handle: string, timeoutMs?: number) {
    await this.request('POST', '/window', { handle }, timeoutMs);
  }
  async newWindow(type: 'tab' | 'window' = 'tab', timeoutMs?: number) {
    return (await this.request('POST', '/window/new', { type }, timeoutMs)) as {
      handle: string;
      type: string;
    };
  }
  async closeWindow(timeoutMs?: number) {
    return (await this.request(
      'DELETE',
      '/window',
      undefined,
      timeoutMs
    )) as string[];
  }
  async executeSync(script: string, args: unknown[] = [], timeoutMs?: number) {
    return this.request('POST', '/execute/sync', { script, args }, timeoutMs);
  }
  async executeAsync(script: string, args: unknown[] = [], timeoutMs?: number) {
    return this.request('POST', '/execute/async', { script, args }, timeoutMs);
  }
  async findElements(selector: string, timeoutMs?: number) {
    return (await this.request(
      'POST',
      '/elements',
      { using: 'css selector', value: selector },
      timeoutMs
    )) as ElementRef[];
  }
  async elementClick(id: string, timeoutMs?: number) {
    await this.request('POST', `/element/${id}/click`, {}, timeoutMs);
  }
  async elementSendKeys(id: string, text: string, timeoutMs?: number) {
    await this.request('POST', `/element/${id}/value`, { text }, timeoutMs);
  }
  async performActions(actions: unknown[], timeoutMs?: number) {
    await this.request('POST', '/actions', { actions }, timeoutMs);
  }
  async releaseActions(timeoutMs?: number) {
    await this.request('DELETE', '/actions', undefined, timeoutMs);
  }
  async takeScreenshot(timeoutMs?: number) {
    return String(
      await this.request('GET', '/screenshot', undefined, timeoutMs)
    );
  }
  async takeElementScreenshot(id: string, timeoutMs?: number) {
    return String(
      await this.request(
        'GET',
        `/element/${id}/screenshot`,
        undefined,
        timeoutMs
      )
    );
  }
  /** Base64 PDF. Safari versions without print support answer an error this turns into an explanation. */
  async printPage(options: Record<string, unknown> = {}, timeoutMs?: number) {
    try {
      return String(await this.request('POST', '/print', options, timeoutMs));
    } catch (error) {
      if (
        error instanceof SafariError &&
        (error.code === 'unknown command' ||
          error.code === 'unsupported operation' ||
          error.code === 'unknown error')
      )
        throw new SafariError(
          `This Safari version cannot print to PDF over WebDriver (${error.message}). pdf needs a safaridriver with the W3C Print Page command (Safari 15.4 or newer); use Chrome or Firefox for pdf otherwise.`,
          error.code
        );
      throw error;
    }
  }
  async getAlertText(timeoutMs?: number) {
    return String(
      await this.request('GET', '/alert/text', undefined, timeoutMs)
    );
  }
  async acceptAlert(timeoutMs?: number) {
    await this.request('POST', '/alert/accept', {}, timeoutMs);
  }
  async dismissAlert(timeoutMs?: number) {
    await this.request('POST', '/alert/dismiss', {}, timeoutMs);
  }
  async sendAlertText(text: string, timeoutMs?: number) {
    await this.request('POST', '/alert/text', { text }, timeoutMs);
  }

  /** Applies a dialog policy to the open alert; returns what was done, or undefined when no alert is open. */
  async handleAlert(policy: DialogPolicy = 'dismiss', timeoutMs = 3000) {
    let message: string;
    try {
      message = await this.getAlertText(timeoutMs);
    } catch (error) {
      if (error instanceof SafariError && error.code === 'no such alert')
        return undefined;
      throw error;
    }
    const accept =
      policy === 'accept' || (typeof policy === 'object' && !!policy.accept);
    const promptText =
      typeof policy === 'object' ? policy.promptText : undefined;
    if (accept && promptText !== undefined)
      await this.sendAlertText(promptText, timeoutMs).catch(error => {
        // Plain alerts and confirms take no text.
        if (!(error instanceof SafariError)) throw error;
      });
    if (accept) await this.acceptAlert(timeoutMs);
    else await this.dismissAlert(timeoutMs);
    return {
      message,
      accepted: accept,
      handled: accept ? 'accepted' : 'dismissed',
      ...(accept && promptText !== undefined ? { promptText } : {}),
    };
  }
}
