// Shared WebMCP (W3C document.modelContext, declarative form[toolname][tooldescription], and CDP WebMCP domain) observer, formatter and executor.
import type { Handler, Payload, Session } from '../cdp-connection.mjs';
import { errorMessage } from '../error-message.mjs';
import type { Bound, UnansweredCall } from '../target-events.mjs';
import {
  boundSpentCall,
  noteClosed,
  passed,
  unansweredCall,
} from '../target-events.mjs';
import { answerBy } from './live-har-wait.mjs';
import { waitCondition } from './plan-condition.mjs';
import { stageSave } from './plan-save.mjs';
import type { PlanState, StepContext } from './plan-types.mjs';

export type WebMcpAnnotations = {
  readOnly?: boolean;
  readOnlyHint?: boolean;
  untrustedContent?: boolean;
  consequential?: boolean;
  consequentialHint?: boolean;
  debugging?: boolean;
  autosubmit?: boolean;
};

export type WebMcpRawTool = {
  frameId: string;
  name: string;
  description?: string;
  inputSchema?: unknown;
  annotations?: WebMcpAnnotations;
  backendNodeId?: number;
  source?: 'cdp' | 'modelContext' | 'declarative-dom';
};

export type WebMcpToolSummary = {
  name: string;
  frameId: string;
  readOnly: boolean;
  consequential?: boolean;
  declarative?: boolean;
  autosubmit?: boolean;
  params?: string[];
  description?: string;
};

type ToolRespondedPayload = {
  invocationId?: string;
  status?: string;
  output?: unknown;
  errorText?: string;
};

const singleLine = (text: unknown): string => {
  if (text === undefined || text === null) return '';
  let raw: string;
  if (typeof text === 'string') raw = text;
  else if (
    typeof text === 'number' ||
    typeof text === 'boolean' ||
    typeof text === 'bigint'
  ) {
    raw = String(text);
  } else if (typeof text === 'symbol') {
    raw = text.toString();
  } else {
    try {
      raw = JSON.stringify(text) ?? '';
    } catch {
      raw = Object.prototype.toString.call(text);
    }
  }
  return raw.replace(/[\r\n\u2028\u2029]+/g, ' ');
};

const clip = (text: string, max = 140) => {
  const clean = singleLine(text).replace(/\s+/g, ' ').trim();
  return clean.length > max ? `${clean.slice(0, max - 1)}…` : clean;
};

export const isConsequentialWebMcpTool = (tool: {
  annotations?: WebMcpAnnotations;
}) =>
  tool.annotations?.consequential === true ||
  tool.annotations?.consequentialHint === true;

export const isDeclarativeManualSubmit = (tool: WebMcpRawTool) =>
  (typeof tool.backendNodeId === 'number' ||
    tool.source === 'declarative-dom') &&
  tool.annotations?.autosubmit !== true;

export const isReadOnlyWebMcpTool = (tool: WebMcpRawTool) =>
  !isDeclarativeManualSubmit(tool) &&
  (tool.annotations?.readOnly === true ||
    tool.annotations?.readOnlyHint === true) &&
  !isConsequentialWebMcpTool(tool);

function summarizeParams(schema: unknown): string[] | undefined {
  if (!schema || typeof schema !== 'object' || Array.isArray(schema))
    return undefined;
  const record = schema as Record<string, unknown>;
  const props =
    record.properties &&
    typeof record.properties === 'object' &&
    !Array.isArray(record.properties)
      ? Object.keys(record.properties)
      : [];
  if (!props.length) return undefined;
  const req = new Set(
    Array.isArray(record.required)
      ? record.required.filter((k): k is string => typeof k === 'string')
      : []
  );
  return props.slice(0, 8).map(name => {
    const safe = singleLine(name);
    return req.has(name) ? `${safe}*` : safe;
  });
}

export function summarizeWebMcpTool(tool: WebMcpRawTool): WebMcpToolSummary {
  const params = summarizeParams(tool.inputSchema);
  const declarative =
    typeof tool.backendNodeId === 'number' || tool.source === 'declarative-dom';
  return {
    name: singleLine(tool.name),
    frameId: singleLine(tool.frameId),
    readOnly: isReadOnlyWebMcpTool(tool),
    ...(isConsequentialWebMcpTool(tool) ? { consequential: true } : {}),
    ...(declarative
      ? {
          declarative: true,
          autosubmit: tool.annotations?.autosubmit === true,
        }
      : {}),
    ...(params ? { params } : {}),
    ...(typeof tool.description === 'string' && tool.description.trim()
      ? { description: clip(tool.description) }
      : {}),
  };
}

/** One-line agent notification for snapshot headers or run/dev-check warnings. */
export function formatWebMcpLine(
  tools: readonly WebMcpToolSummary[],
  prefix: '[WEBMCP]' | '[NOTE] WebMCP tools on page' = '[WEBMCP]'
): string {
  const preview = tools
    .slice(0, 5)
    .map(tool => {
      const safeName = singleLine(tool.name);
      const safeParams = (tool.params ?? []).map(p => singleLine(p));
      const sig = `${safeName}(${safeParams.join(', ')})`;
      const mode = tool.declarative
        ? tool.autosubmit
          ? 'declarative:autosubmit'
          : 'declarative:manual-submit'
        : tool.readOnly
          ? 'readOnly'
          : tool.consequential
            ? 'consequential'
            : 'mutating';
      const desc = tool.description
        ? ` ${JSON.stringify(clip(tool.description, 60))}`
        : '';
      return `${sig} [${mode}]${desc}`;
    })
    .join('; ');
  const rest = tools.length > 5 ? ` (+${tools.length - 5} more)` : '';
  const firstToolName = singleLine(tools[0]?.name ?? '');
  return prefix === '[WEBMCP]'
    ? `[WEBMCP] tools=${tools.length}: ${preview}${rest} — invoke with run {op:"webmcp", name:"${firstToolName}", input:{...}}`
    : `${prefix} (${tools.length}): ${preview}${rest} — prefer run {op:"webmcp", name:"${firstToolName}", input:{...}} over DOM clicks (non-readOnly/consequential tools need acknowledge:true; outputs are untrusted)`;
}

/**
 * The longest wait for each WebMCP setup answer (the domain is optional evidence beside a capture),
 * and for WebMCP.disable outside a capture.
 */
const WEBMCP_WAIT_MS = 500;
const WEBMCP_MISSING = `the WebMCP setup wait is ${WEBMCP_WAIT_MS} ms at most, never past the capture's bound; tools Chrome announces over CDP WebMCP are missing from webmcpTools (in-page discovery still ran); WebMCP is not part of the network window, so settled does not depend on it`;

/**
 * Enables WebMCP prerequisites (`Runtime`, `Page`, `DOM`) and `WebMCP` itself. `active` is false
 * when unsupported (refused) or when a call went unanswered, which `unanswered` then names (by
 * `WebMCP`). With a `bound`, no call waits past its deadline: a wait that reaches it names itself
 * as what spent the bound, and a call the bound was spent before is not sent.
 */
export async function enableWebMcpDomain(
  session: Session,
  bound: Bound = {}
): Promise<{ active: boolean; unanswered?: UnansweredCall }> {
  try {
    for (const method of [
      'Runtime.enable',
      'Page.enable',
      'DOM.enable',
      'WebMCP.enable',
    ]) {
      const call = { phase: 'setup' as const, method };
      if (passed(bound))
        return {
          active: false,
          unanswered: boundSpentCall(bound, call, 'WebMCP', WEBMCP_MISSING),
        };
      // Each call waits WEBMCP_WAIT_MS at most, and never past the caller's bound.
      const by = Math.min(
        Date.now() + WEBMCP_WAIT_MS,
        bound.deadline ?? Infinity
      );
      const reply = await answerBy(session, by, method);
      if (!reply.answered)
        return {
          active: false,
          unanswered: reply.waitedMs
            ? unansweredCall(
                bound,
                call,
                'WebMCP',
                reply.waitedMs,
                WEBMCP_MISSING,
                passed(bound)
              )
            : boundSpentCall(bound, call, 'WebMCP', WEBMCP_MISSING),
        };
    }
    return { active: true };
  } catch (error) {
    // Unsupported (refused); a closed connection is recorded on the bound, named once there.
    noteClosed(bound, error);
    return { active: false };
  }
}

const IN_PAGE_DISCOVER_JS = `(async () => {
  const out = [];
  const seen = new Set();
  const mc = typeof document !== 'undefined' ? (document.modelContext ?? navigator?.modelContext) : undefined;
  if (mc && typeof mc.getTools === 'function') {
    try {
      const list = await mc.getTools();
      for (const t of Array.isArray(list) ? list : []) {
        if (t && typeof t.name === 'string' && t.name) {
          seen.add(t.name);
          out.push({
            frameId: 'main',
            name: t.name,
            description: typeof t.description === 'string' ? t.description : '',
            inputSchema: t.inputSchema && typeof t.inputSchema === 'object' ? t.inputSchema : { type: 'object', properties: {} },
            annotations: t.annotations && typeof t.annotations === 'object' ? t.annotations : {},
            source: 'modelContext',
          });
        }
      }
    } catch {}
  }
  if (typeof document !== 'undefined' && document.querySelectorAll) {
    for (const form of document.querySelectorAll('form[toolname][tooldescription]')) {
      const name = form.getAttribute('toolname') || '';
      if (!name || seen.has(name)) continue;
      seen.add(name);
      const props = {};
      const required = [];
      for (const el of form.querySelectorAll('input[name], select[name], textarea[name]')) {
        const field = el.getAttribute('name');
        if (!field) continue;
        props[field] = { type: el.type === 'number' ? 'number' : el.type === 'checkbox' ? 'boolean' : 'string' };
        if (el.hasAttribute('required')) required.push(field);
      }
      out.push({
        frameId: 'main',
        name,
        description: form.getAttribute('tooldescription') || '',
        inputSchema: { type: 'object', properties: props, ...(required.length ? { required } : {}) },
        annotations: { autosubmit: form.hasAttribute('toolautosubmit') },
        source: 'declarative-dom',
      });
    }
  }
  return out;
})()`;

const IN_PAGE_DECLARATIVE_SYNC_JS = `(() => {
  const out = [];
  if (typeof document === 'undefined' || !document.querySelectorAll) return out;
  for (const form of document.querySelectorAll('form[toolname][tooldescription]')) {
    const name = form.getAttribute('toolname') || '';
    if (!name) continue;
    const props = {};
    const required = [];
    for (const el of form.querySelectorAll('input[name], select[name], textarea[name]')) {
      const field = el.getAttribute('name');
      if (!field) continue;
      props[field] = { type: el.type === 'number' ? 'number' : el.type === 'checkbox' ? 'boolean' : 'string' };
      if (el.hasAttribute('required')) required.push(field);
    }
    out.push({
      frameId: 'main',
      name,
      description: form.getAttribute('tooldescription') || '',
      inputSchema: { type: 'object', properties: props, ...(required.length ? { required } : {}) },
      annotations: { autosubmit: form.hasAttribute('toolautosubmit') },
      source: 'declarative-dom',
    });
  }
  return out;
})()`;

/** Fallback in-page discovery for Origin-Trial `document.modelContext` or declarative `form[toolname][tooldescription]` when CDP `WebMCP` is absent. */
async function discoverInPageWebMcp(
  session: Session,
  cdpActive = false
): Promise<WebMcpRawTool[]> {
  try {
    // When native CDP WebMCP is active, imperative tools already streamed over WebMCP.toolsAdded;
    // run only synchronous declarative form inspection so paused virtual-time tabs never await promises.
    const res = await session.send(
      'Runtime.evaluate',
      {
        expression: cdpActive
          ? IN_PAGE_DECLARATIVE_SYNC_JS
          : IN_PAGE_DISCOVER_JS,
        ...(cdpActive ? {} : { awaitPromise: true }),
        returnByValue: true,
      },
      undefined,
      { timeoutMs: 350 }
    );
    return Array.isArray(res?.result?.value)
      ? (res.result.value as WebMcpRawTool[])
      : [];
  } catch {
    return [];
  }
}

/** Passive observer attached across a page run or dev-check; silent when WebMCP is absent or empty. */
export function createWebMcpObserver(
  isPage: boolean,
  options: { disableOnDispose?: boolean } = {}
) {
  const disableOnDispose = options.disableOnDispose !== false;
  const map = new Map<string, WebMcpRawTool>();
  let bound: Session | null = null;
  let active = false;
  const unanswered: UnansweredCall[] = [];

  const keyOf = (frameId: string, name: string) => `${frameId}::${name}`;

  const onAdded: Handler = (payload: Payload) => {
    const added = Array.isArray(payload?.tools)
      ? (payload.tools as WebMcpRawTool[])
      : [];
    for (const tool of added) {
      if (typeof tool?.name !== 'string' || !tool.name) continue;
      const frameId = typeof tool.frameId === 'string' ? tool.frameId : '';
      map.set(keyOf(frameId, tool.name), {
        ...tool,
        frameId,
        source: 'cdp',
      });
    }
  };

  const onRemoved: Handler = (payload: Payload) => {
    const removed = Array.isArray(payload?.tools)
      ? (payload.tools as { frameId?: string; name?: string }[])
      : [];
    for (const item of removed) {
      if (typeof item?.name !== 'string') continue;
      map.delete(
        keyOf(typeof item.frameId === 'string' ? item.frameId : '', item.name)
      );
    }
  };

  const onFrameNavigated: Handler = (payload: Payload) => {
    const frame = payload?.frame as
      { id?: string; parentId?: string } | undefined;
    if (!frame?.id) return;
    if (!frame.parentId) {
      map.clear();
      return;
    }
    for (const [k, tool] of map) {
      if (tool.frameId === frame.id) map.delete(k);
    }
  };

  const detach = (s: Session) => {
    s.off('WebMCP.toolsAdded', onAdded);
    s.off('WebMCP.toolsRemoved', onRemoved);
    s.off('Page.frameNavigated', onFrameNavigated);
  };

  return {
    /** `limit` (the capture's bound) bounds the domain setup: no call waits past its deadline. */
    async attach(session: Session, limit?: Bound) {
      if (!isPage) return;
      if (bound && bound !== session) {
        detach(bound);
        map.clear();
      }
      bound = session;
      session.on('WebMCP.toolsAdded', onAdded);
      session.on('WebMCP.toolsRemoved', onRemoved);
      session.on('Page.frameNavigated', onFrameNavigated);
      const enabled = await enableWebMcpDomain(session, limit);
      active = enabled.active;
      if (enabled.unanswered) unanswered.push(enabled.unanswered);
      if (!active) detach(session);
    },
    /** WebMCP setup calls Chrome did not answer in time; settled does not depend on them. */
    unanswered(): UnansweredCall[] {
      return [...unanswered];
    },
    supported() {
      return active;
    },
    /**
     * Syncs declarative DOM forms or Origin-Trial `document.modelContext` tools when CDP WebMCP saw
     * none. `via` (a bounded capture's session) carries the in-page evaluation instead of the
     * attached session: the capture's bound and closure rules then apply to it.
     */
    async syncFallback(via?: Session): Promise<void> {
      if (!isPage || !bound || map.size > 0) return;
      const fallback = await discoverInPageWebMcp(via ?? bound, active);
      for (const tool of fallback) {
        map.set(keyOf(tool.frameId, tool.name), tool);
      }
    },
    tools(): WebMcpRawTool[] {
      return [...map.values()];
    },
    summaries(): WebMcpToolSummary[] {
      return [...map.values()].map(summarizeWebMcpTool);
    },
    /**
     * Stops observing. `via` (a bounded capture's session) carries WebMCP.disable as cleanup: that
     * session sets its wait (never past the bound) and names it when Chrome does not answer, as
     * every other cleanup call of the capture. Without `via` it waits WEBMCP_WAIT_MS at most.
     */
    async dispose(via?: Session) {
      if (!bound) return;
      detach(bound);
      if (active && disableOnDispose)
        // A failure is the capture session's to name (a row or the closure); alone, best effort.
        await (
          via
            ? via.send('WebMCP.disable', undefined, undefined, {
                cleanup: true,
              })
            : bound.send('WebMCP.disable', undefined, undefined, {
                timeoutMs: WEBMCP_WAIT_MS,
              })
        ).catch(() => {});
      bound = null;
      active = false;
    },
  };
}

/** One-shot WebMCP probe for `snapshot` and `open { url }`; falls back to in-page `document.modelContext` / `form[toolname]`. */
export async function probeWebMcpOnce(
  session: Session,
  settleMs = 45
): Promise<{
  supported: boolean;
  tools: WebMcpRawTool[];
  summaries: WebMcpToolSummary[];
}> {
  const observer = createWebMcpObserver(true);
  try {
    await observer.attach(session);
    if (observer.supported() && settleMs > 0)
      await new Promise(r => setTimeout(r, settleMs));
    if (observer.tools().length === 0) await observer.syncFallback();
    return {
      supported: observer.supported() || observer.tools().length > 0,
      tools: observer.tools(),
      summaries: observer.summaries(),
    };
  } finally {
    await observer.dispose();
  }
}

const LOAD_AGE_JS = `(() => {
  if (document.readyState !== 'complete') return null;
  const nav = performance.getEntriesByType('navigation')[0];
  if (!nav) return performance.now();
  return nav.loadEventEnd > 0 ? performance.now() - nav.loadEventEnd : 0;
})()`;

async function waitAfterLoad(
  session: Session,
  waitMs: number,
  budgetMs: number
) {
  const started = Date.now();
  const settle = Math.min(250, waitMs);
  for (;;) {
    let age: number | null = null;
    try {
      const val = (
        await session.send('Runtime.evaluate', {
          expression: LOAD_AGE_JS,
          returnByValue: true,
        })
      ).result?.value;
      if (typeof val === 'number') age = val;
    } catch {
      age = null;
    }
    const elapsed = Date.now() - started;
    if (age !== null && age >= waitMs && elapsed >= settle) return;
    if (elapsed >= Math.min(waitMs, budgetMs)) return;
    await new Promise(r => setTimeout(r, 80));
  }
}

async function invokeInPageWebMcp(
  session: Session,
  tool: WebMcpRawTool,
  input: Record<string, unknown>
): Promise<{
  status: string;
  output: unknown;
  navigated?: boolean;
  prefilled?: boolean;
  note?: string;
}> {
  if (
    tool.source === 'declarative-dom' &&
    tool.annotations?.autosubmit !== true
  ) {
    const res = await session.send('Runtime.evaluate', {
      expression: `((name, args) => {
        const form = [...document.querySelectorAll('form[toolname][tooldescription]')].find(f => f.getAttribute('toolname') === name);
        if (!form) throw new Error('Declarative WebMCP form not found');
        for (const [k, v] of Object.entries(args || {})) {
          const el = form.elements.namedItem(k);
          if (!el || !('value' in el)) continue;
          if (el.type === 'checkbox') el.checked = Boolean(v);
          else el.value = String(v);
          el.dispatchEvent(new Event('input', { bubbles: true }));
          el.dispatchEvent(new Event('change', { bubbles: true }));
        }
        return { prefilled: true };
      })(${JSON.stringify(tool.name)}, ${JSON.stringify(input)})`,
      returnByValue: true,
    });
    if (res?.exceptionDetails) {
      throw new Error('Declarative WebMCP form prefill failed');
    }
    return {
      status: 'PendingUserSubmit',
      output: null,
      prefilled: true,
      note: 'Declarative form without toolautosubmit pre-filled; awaiting manual user submit.',
    };
  }
  try {
    const res = await session.send('Runtime.evaluate', {
      expression: `(async (name, args) => {
        const mc = document.modelContext ?? navigator?.modelContext;
        if (!mc || typeof mc.getTools !== 'function' || typeof mc.executeTool !== 'function') {
          throw new Error('document.modelContext.executeTool is unavailable');
        }
        const tools = await mc.getTools();
        const found = (Array.isArray(tools) ? tools : []).find(t => t && t.name === name);
        if (!found) throw new Error('WebMCP tool not found in document.modelContext');
        return await mc.executeTool(found, args);
      })(${JSON.stringify(tool.name)}, ${JSON.stringify(input)})`,
      awaitPromise: true,
      returnByValue: true,
    });
    if (res?.exceptionDetails) {
      const desc =
        (
          res.exceptionDetails as {
            exception?: { description?: string };
            text?: string;
          }
        ).exception?.description ??
        (res.exceptionDetails as { text?: string }).text ??
        'execution failed';
      throw new Error(desc);
    }
    const raw = res?.result?.value;
    if (raw === null) {
      return {
        status: 'Navigated',
        output: null,
        navigated: true,
        note: 'Tool returned null (navigation triggered); re-fetch WebMCP tools on the new document.',
      };
    }
    if (typeof raw === 'string') {
      try {
        return { status: 'Completed', output: JSON.parse(raw) };
      } catch {
        return { status: 'Completed', output: raw };
      }
    }
    return { status: 'Completed', output: raw ?? null };
  } catch (error) {
    if (
      /Inspected target navigated|Execution context was destroyed/i.test(
        errorMessage(error)
      )
    ) {
      return {
        status: 'Navigated',
        output: null,
        navigated: true,
        note: 'Tool triggered navigation; re-fetch WebMCP tools on the new document.',
      };
    }
    throw error;
  }
}

/** Executes `{ op: "webmcp" }` inside a `run` plan (lists registered tools or invokes a named tool). */
export async function executeWebMcpStep(
  state: PlanState,
  current: StepContext,
  rootTools?: () => WebMcpRawTool[]
) {
  const { step, index, timeout, row, target } = current;
  const stepStarted = Date.parse(row.startedAt);
  const local = createWebMcpObserver(true, {
    disableOnDispose: target !== state.cdp,
  });
  try {
    await local.attach(target);
    const mergedTools = (): WebMcpRawTool[] => {
      const byKey = new Map<string, WebMcpRawTool>();
      for (const item of rootTools?.() ?? [])
        byKey.set(`${item.frameId}::${item.name}`, item);
      for (const item of local.tools())
        byKey.set(`${item.frameId}::${item.name}`, item);
      return [...byKey.values()];
    };

    const discoveryWait =
      typeof step.waitMs === 'number' && step.waitMs > 0 ? step.waitMs : 0;
    if (discoveryWait > 0) {
      await waitAfterLoad(
        target,
        discoveryWait,
        Math.max(100, timeout - (Date.now() - stepStarted))
      );
    } else if (mergedTools().length === 0) {
      await new Promise(r => setTimeout(r, 50));
    }
    if (mergedTools().length === 0) {
      await local.syncFallback();
    }

    // Mode 1: List registered WebMCP tools
    if (!step.name) {
      const tools = mergedTools();
      const payload = {
        count: tools.length,
        cdpSupported: local.supported(),
        untrustedContent: true as const,
        tools: tools.map(tool => ({
          ...summarizeWebMcpTool(tool),
          untrustedContent: true as const,
          inputSchema: tool.inputSchema ?? { type: 'object', properties: {} },
        })),
      };
      const file = state.cdp.saveArtifact(
        `webmcp-${index + 1}.json`,
        payload
      ).file;
      row.artifact = file;
      state.artifacts.set(index + 1, file);
      row.count = tools.length;
      stageSave(current, payload);
      return;
    }

    // Mode 2: Invoke a named WebMCP tool
    const wantedName = step.name;
    let matches = mergedTools().filter(t => t.name === wantedName);
    const pollUntil =
      stepStarted + Math.min(timeout, Math.max(discoveryWait, 1200));
    while (matches.length === 0 && Date.now() < pollUntil) {
      await new Promise(r => setTimeout(r, 80));
      await local.syncFallback();
      matches = mergedTools().filter(t => t.name === wantedName);
    }

    const allTools = mergedTools();
    if (matches.length === 0) {
      const available = allTools.map(t => singleLine(t.name));
      const safeWanted = singleLine(wantedName);
      throw new Error(
        available.length
          ? `WebMCP tool "${safeWanted}" not found; available tools on page: ${available.join(', ')}`
          : `No page-declared WebMCP tools registered on ${singleLine(target.targetInfo.url ?? 'this page')}`
      );
    }

    let chosen = matches[0];
    if (matches.length > 1) {
      const byFrame = step.frameId
        ? matches.find(t => t.frameId === step.frameId)
        : undefined;
      if (!byFrame) {
        throw new Error(
          `WebMCP tool "${singleLine(wantedName)}" is registered in multiple frames (${matches.map(t => singleLine(t.frameId)).join(', ')}); pass frameId to disambiguate`
        );
      }
      chosen = byFrame;
    }

    const readOnly = isReadOnlyWebMcpTool(chosen);
    if (!readOnly && step.acknowledge !== true) {
      const kind = isDeclarativeManualSubmit(chosen)
        ? 'a declarative form without toolautosubmit'
        : isConsequentialWebMcpTool(chosen)
          ? 'consequential'
          : 'mutating or unannotated';
      const desc = chosen.description
        ? ` (${clip(chosen.description, 100)})`
        : '';
      throw new Error(
        `[POLICY] WebMCP tool "${singleLine(chosen.name)}" is ${kind}${desc} and inherits the browser session: ask the user for confirmation, then retry with acknowledge: true`
      );
    }

    const resolvedInput = state.resolveParams(step.input ?? {});
    if (
      !resolvedInput ||
      typeof resolvedInput !== 'object' ||
      Array.isArray(resolvedInput)
    ) {
      throw new Error('webmcp input must resolve to a JSON object');
    }

    let resultPayload: Record<string, unknown>;
    if (!local.supported() || chosen.source !== 'cdp') {
      const inPage = await invokeInPageWebMcp(
        target,
        chosen,
        resolvedInput as Record<string, unknown>
      );
      resultPayload = {
        tool: chosen.name,
        frameId: chosen.frameId,
        readOnly,
        untrustedContent: true,
        ...inPage,
      };
    } else {
      const responseBuffer = new Map<string, ToolRespondedPayload>();
      let frameNavigated = false;
      const onResponded: Handler = (params: Payload) => {
        const ev = params as ToolRespondedPayload;
        if (typeof ev?.invocationId === 'string')
          responseBuffer.set(ev.invocationId, ev);
      };
      const onNav: Handler = (params: Payload) => {
        const frame = params?.frame as
          { id?: string; parentId?: string } | undefined;
        if (!frame?.parentId || frame?.id === chosen.frameId)
          frameNavigated = true;
      };
      target.on('WebMCP.toolResponded', onResponded);
      target.on('Page.frameNavigated', onNav);

      let responded: ToolRespondedPayload;
      let invocationId = '';
      const manualForm = isDeclarativeManualSubmit(chosen);
      try {
        const startedInvoke = await target.send('WebMCP.invokeTool', {
          frameId: chosen.frameId,
          toolName: chosen.name,
          input: resolvedInput as Payload,
        });
        invocationId =
          typeof startedInvoke?.invocationId === 'string'
            ? startedInvoke.invocationId
            : '';
        const waitBudget = manualForm
          ? Math.min(1200, Math.max(250, stepStarted + timeout - Date.now()))
          : Math.max(250, stepStarted + timeout - Date.now());
        responded = await new Promise<ToolRespondedPayload>(resolve => {
          const already = responseBuffer.get(invocationId);
          if (already) {
            resolve(already);
            return;
          }
          const timer = setTimeout(() => {
            target.off('WebMCP.toolResponded', onLive);
            if (!manualForm && !frameNavigated && invocationId) {
              target
                .send('WebMCP.cancelInvocation', { invocationId })
                .catch(() => {});
            }
            resolve({
              status: frameNavigated
                ? 'Navigated'
                : manualForm
                  ? 'PendingUserSubmit'
                  : 'Timeout',
              invocationId,
            });
          }, waitBudget);
          const onLive: Handler = (params: Payload) => {
            const ev = params as ToolRespondedPayload;
            if (ev?.invocationId !== invocationId) return;
            clearTimeout(timer);
            target.off('WebMCP.toolResponded', onLive);
            resolve(ev);
          };
          target.on('WebMCP.toolResponded', onLive);
        });
      } finally {
        target.off('WebMCP.toolResponded', onResponded);
        target.off('Page.frameNavigated', onNav);
      }

      if (responded.status === 'Timeout') {
        throw new Error(
          `WebMCP tool "${chosen.name}" timed out waiting for toolResponded`
        );
      }
      if (
        responded.status &&
        !['Completed', 'Navigated', 'PendingUserSubmit'].includes(
          responded.status
        )
      ) {
        throw new Error(
          `WebMCP tool "${chosen.name}" ${responded.status}: ${responded.errorText ?? JSON.stringify(responded.output ?? 'invocation failed')}`
        );
      }

      resultPayload = {
        tool: chosen.name,
        frameId: chosen.frameId,
        readOnly,
        untrustedContent: true,
        status: responded.status ?? 'Completed',
        output: responded.output ?? null,
        ...(responded.status === 'Navigated'
          ? {
              navigated: true,
              note: 'Tool triggered navigation; re-fetch WebMCP tools on the new document.',
            }
          : {}),
        ...(responded.status === 'PendingUserSubmit'
          ? {
              prefilled: true,
              note: 'Declarative form without toolautosubmit pre-filled; awaiting manual user submit.',
            }
          : {}),
      };
    }

    const file = state.cdp.saveArtifact(
      `webmcp-${index + 1}.json`,
      resultPayload
    ).file;
    row.artifact = file;
    state.artifacts.set(index + 1, file);

    if (step.after) {
      const afterBudget = Math.max(0, stepStarted + timeout - Date.now());
      row.condition = await waitCondition(
        target,
        step.after,
        afterBudget,
        state.log
      );
    }
    stageSave(current, resultPayload);
  } catch (error) {
    throw new Error(errorMessage(error), { cause: error });
  } finally {
    await local.dispose();
  }
}
