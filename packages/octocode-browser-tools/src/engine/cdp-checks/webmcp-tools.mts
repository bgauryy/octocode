import { writeFileSync } from 'fs';
import { join } from 'path';
import { errorMessage } from '../error-message.mjs';
import type { CheckSession } from '../cdp-runner-session.mjs';

import {
  isConsequentialWebMcpTool,
  isReadOnlyWebMcpTool,
  type WebMcpAnnotations,
} from './webmcp-observer.mjs';

/** A tool a page registered, as WebMCP.toolsAdded reports it. */
export type WebMcpTool = {
  frameId: string;
  name: string;
  description?: string;
  inputSchema?: unknown;
  annotations?: WebMcpAnnotations;
};
/** A WebMCP.toolResponded event, or the timeout this check records. */
type ToolResponse = {
  status: string;
  invocationId: string;
  output?: unknown;
  errorText?: string;
};

export type WebMcpRunOptions = {
  action?: string;
  tool?: string;
  toolName?: string;
  input?: string | Record<string, unknown>;
  frameId?: string;
  waitMs?: number;
  acknowledge?: string;
};

// webmcp intent: discover and optionally invoke tools a page declared via
// document.modelContext.registerTool(...), using the CDP WebMCP domain
// instead of DOM selectors/clicks. Requires Chrome 150+ launched with the WebMCP
// feature, which every fresh open-browser.mjs launch enables — most pages will not have
// registered any tools yet, so WEBMCP_NO_TOOLS is an expected, non-error
// outcome, not a failure.

const INVOKE_TIMEOUT_MS = 10000;
const POLL_MS = 100;

/** Strips CR/LF/line-separators so page-controlled tool names/descriptions cannot inject fake [ARTIFACT] or [FINDING] lines. */
export function sanitizeLogField(value: unknown): string {
  if (value === undefined || value === null) return '';
  let raw: string;
  if (typeof value === 'string') raw = value;
  else if (
    typeof value === 'number' ||
    typeof value === 'boolean' ||
    typeof value === 'bigint'
  ) {
    raw = String(value);
  } else if (typeof value === 'symbol') {
    raw = value.toString();
  } else {
    try {
      raw = JSON.stringify(value) ?? '';
    } catch {
      raw = Object.prototype.toString.call(value);
    }
  }
  return raw.replace(/[\r\n\u2028\u2029]+/g, ' ');
}

// Milliseconds since the current document's load event, or null while it is still loading.
const LOAD_AGE_JS = `(() => {
  if (document.readyState !== 'complete') return null;
  const nav = performance.getEntriesByType('navigation')[0];
  if (!nav) return performance.now();
  return nav.loadEventEnd > 0 ? performance.now() - nav.loadEventEnd : 0;
})()`;

function assertAllowedAction(action: string) {
  if (!['list', 'invoke'].includes(action)) {
    throw new Error(
      `Unsupported WEBMCP_ACTION=${sanitizeLogField(action)}. Use list or invoke.`
    );
  }
}

async function loadAgeMs(cdp: CheckSession): Promise<number | null> {
  try {
    const value = (
      await cdp.send('Runtime.evaluate', {
        expression: LOAD_AGE_JS,
        returnByValue: true,
      })
    ).result?.value;
    return typeof value === 'number' ? value : null;
  } catch {
    // A navigation destroyed the context; the next document has not loaded yet.
    return null;
  }
}

/**
 * Pages register tools during load and after it, once their data fetches answer, so discovery
 * lasts until waitMs after the document's load event and at least settleMs after the start.
 * Returns false when the document was still loading waitMs after the start.
 */
async function awaitDiscovery(
  cdp: CheckSession,
  startedAt: number,
  waitMs: number
) {
  const settleMs = Math.min(400, Math.max(0, waitMs));
  for (;;) {
    const age = await loadAgeMs(cdp);
    const elapsed = Date.now() - startedAt;
    if (age !== null && age >= waitMs && elapsed >= settleMs) return true;
    if (age === null && elapsed >= waitMs) return false;
    await new Promise(r => setTimeout(r, POLL_MS));
  }
}

// Unannotated or ambiguous tools default to the riskier label — the Mutation
// Gate only means something if "unknown" is treated as "assume it mutates".
function toolRisk(tool: WebMcpTool) {
  if (isReadOnlyWebMcpTool(tool)) return 'read-only';
  return isConsequentialWebMcpTool(tool) ? 'consequential' : 'mutating';
}

function toolKey(frameId: string, name: string) {
  return `${frameId}::${name}`;
}

export async function run(cdp: CheckSession, options: WebMcpRunOptions = {}) {
  const action = options.action ?? process.env.WEBMCP_ACTION ?? 'list';
  const toolName =
    options.tool ?? options.toolName ?? process.env.WEBMCP_TOOL ?? '';
  const rawInput =
    options.input !== undefined
      ? typeof options.input === 'string'
        ? options.input
        : JSON.stringify(options.input)
      : (process.env.WEBMCP_INPUT ?? '{}');
  const wantFrame = options.frameId ?? process.env.WEBMCP_FRAME ?? '';
  const parsedWait =
    options.waitMs ?? Number.parseInt(process.env.WEBMCP_WAIT_MS ?? '2500', 10);
  const waitMs = Number.isFinite(parsedWait) ? Math.max(0, parsedWait) : 2500;
  const acknowledge = (
    options.acknowledge ??
    process.env.WEBMCP_ACKNOWLEDGE ??
    ''
  ).trim();

  assertAllowedAction(action);
  await cdp.send('Runtime.enable');
  await cdp.send('Page.enable').catch(() => {});
  await cdp.send('DOM.enable').catch(() => {});

  const tools = new Map<string, WebMcpTool>();
  cdp.on('WebMCP.toolsAdded', ({ tools: added }) => {
    for (const tool of added ?? [])
      tools.set(toolKey(tool.frameId, tool.name), tool);
  });
  cdp.on('WebMCP.toolsRemoved', ({ tools: removed }) => {
    for (const tool of removed ?? [])
      tools.delete(toolKey(tool.frameId, tool.name));
  });

  const startedAt = Date.now();
  const safeTargetUrl = sanitizeLogField(cdp.targetInfo.url);
  try {
    await cdp.send('WebMCP.enable');
  } catch (error) {
    console.log(
      `[FINDING] WEBMCP_UNAVAILABLE ${safeTargetUrl} — ${sanitizeLogField(errorMessage(error))}`
    );
    console.log(
      '[REASON] WebMCP CDP domain not supported by this Chrome build/flags. A fresh open launch enables WebMCP on Chrome 150+; a reused browser keeps its own flags, so run cleanup or use another port, or fall back to the automate/scrape intents.'
    );
    return { untrustedContent: true as const, tools: [] as WebMcpTool[] };
  }

  const documentLoaded = await awaitDiscovery(cdp, startedAt, waitMs);

  const artifactPath = join(cdp.outputDir, 'webmcp-tools.json');
  const toolList = [...tools.values()];
  const listPayload = {
    url: cdp.targetInfo.url,
    untrustedContent: true as const,
    documentLoaded,
    tools: toolList,
  };
  writeFileSync(artifactPath, `${JSON.stringify(listPayload, null, 2)}\n`, {
    mode: 0o600,
  });
  cdp.upsertResourceMap?.('webmcp-tools', {
    type: 'webmcp-tools',
    targetUrl: cdp.targetInfo.url,
    untrustedContent: true,
    toolCount: toolList.length,
    toolNames: toolList.map(t => sanitizeLogField(t.name)),
    artifactPath,
  });

  if (toolList.length === 0) {
    console.log(
      `[FINDING] WEBMCP_NO_TOOLS no page-declared tools found on ${safeTargetUrl}`
    );
    if (!documentLoaded)
      console.log(
        `[REASON] The document was still loading ${waitMs}ms after discovery started; it may register tools once loaded. Run again or raise WEBMCP_WAIT_MS.`
      );
    console.log(`[ARTIFACT] WEBMCP_TOOLS ${artifactPath}`);
    return listPayload;
  }

  if (action === 'list') {
    for (const tool of toolList) {
      const risk = toolRisk(tool);
      const safeName = sanitizeLogField(tool.name);
      const safeFrame = sanitizeLogField(tool.frameId);
      const safeDesc =
        tool.description === undefined
          ? undefined
          : sanitizeLogField(tool.description);
      console.log(
        `[WEBMCP_TOOL] name=${safeName} risk=${risk} frameId=${safeFrame} description=${JSON.stringify(safeDesc)}`
      );
      process.stdout.write(
        `[METRIC] WEBMCP_TOOL name=${safeName} risk=${risk} description=${JSON.stringify(safeDesc ?? '')} inputSchema=${JSON.stringify(tool.inputSchema ?? {}).replace(/[\r\n\u2028\u2029]+/g, ' ')}\n`
      );
    }
    console.log(`[ARTIFACT] WEBMCP_TOOLS ${artifactPath}`);
    return listPayload;
  }

  // action === 'invoke'
  const safeRequestedName = sanitizeLogField(toolName);
  const matches = toolList.filter(t => t.name === toolName);
  if (matches.length === 0) {
    console.log(
      `[FINDING] WEBMCP_TOOL_NOT_FOUND name=${safeRequestedName} available=${JSON.stringify(toolList.map(t => sanitizeLogField(t.name)))}`
    );
    return { untrustedContent: true as const, error: 'WEBMCP_TOOL_NOT_FOUND' };
  }
  let tool = matches[0];
  if (matches.length > 1) {
    const disambiguated = wantFrame
      ? matches.find(t => t.frameId === wantFrame)
      : null;
    if (!disambiguated) {
      console.log(
        `[FINDING] WEBMCP_TOOL_AMBIGUOUS name=${safeRequestedName} frames=${JSON.stringify(matches.map(t => sanitizeLogField(t.frameId)))} — set WEBMCP_FRAME to one of these to disambiguate`
      );
      return {
        untrustedContent: true as const,
        error: 'WEBMCP_TOOL_AMBIGUOUS',
      };
    }
    tool = disambiguated;
  }

  // Enforce acknowledgment gate whenever the tool is not declared read-only
  const ackAccepted =
    (options as { acknowledge?: unknown }).acknowledge === true ||
    acknowledge === 'true' ||
    acknowledge === '1' ||
    acknowledge.length >= 8;
  if (!isReadOnlyWebMcpTool(tool)) {
    if (!ackAccepted) {
      const safeName = sanitizeLogField(tool.name);
      const policyMsg = `[POLICY] WebMCP.invokeTool on non-read-only tool ${JSON.stringify(safeName)} requires acknowledge (true or non-empty string >= 8 chars) because tool is not read-only`;
      console.log(`[FINDING] WEBMCP_POLICY_REFUSED ${policyMsg}`);
      process.exitCode = 1;
      throw new Error(policyMsg);
    }
  }

  let input: unknown;
  try {
    input = JSON.parse(rawInput);
  } catch (error) {
    console.log(
      `[FINDING] WEBMCP_INVALID_INPUT WEBMCP_INPUT is not valid JSON: ${sanitizeLogField(errorMessage(error))}`
    );
    return { untrustedContent: true as const, error: 'WEBMCP_INVALID_INPUT' };
  }

  const risk = toolRisk(tool);
  console.log(
    `[REASON] Invoking WebMCP tool ${JSON.stringify(safeRequestedName)} (risk=${risk}) with explicit input — page code runs with page privileges, same trust boundary as a real click.`
  );

  // Buffer every toolResponded event from before the invoke call even goes
  // out, so a response that arrives faster than we can attach a filtered
  // listener afterward still gets caught instead of causing a false Timeout.
  const responseBuffer = new Map<string, ToolResponse>();
  const bufferResponse = (params: ToolResponse) =>
    responseBuffer.set(params.invocationId, params);
  cdp.on('WebMCP.toolResponded', bufferResponse);

  const { invocationId } = await cdp.send('WebMCP.invokeTool', {
    frameId: tool.frameId,
    toolName,
    input,
  });
  console.log(
    `[ACTION] invoked WebMCP tool ${safeRequestedName} invocationId=${sanitizeLogField(invocationId)}`
  );

  const responded = await new Promise<ToolResponse>(resolve => {
    const buffered = responseBuffer.get(invocationId);
    if (buffered) {
      cdp.off('WebMCP.toolResponded', bufferResponse);
      resolve(buffered);
      return;
    }
    const timer = setTimeout(() => {
      cdp.off('WebMCP.toolResponded', bufferResponse);
      cdp.off('WebMCP.toolResponded', liveHandler);
      cdp.send('WebMCP.cancelInvocation', { invocationId }).catch(() => {});
      resolve({ status: 'Timeout', invocationId });
    }, INVOKE_TIMEOUT_MS);
    const liveHandler = (params: ToolResponse) => {
      if (params.invocationId !== invocationId) return;
      clearTimeout(timer);
      cdp.off('WebMCP.toolResponded', bufferResponse);
      cdp.off('WebMCP.toolResponded', liveHandler);
      resolve(params);
    };
    cdp.on('WebMCP.toolResponded', liveHandler);
  });

  const invocationArtifact = {
    ...responded,
    tool: toolName,
    frameId: tool.frameId,
    untrustedContent: true as const,
  };
  const resultPath = join(cdp.outputDir, 'webmcp-invocation.json');
  writeFileSync(
    resultPath,
    `${JSON.stringify(invocationArtifact, null, 2)}\n`,
    {
      mode: 0o600,
    }
  );

  const safeStatus = sanitizeLogField(responded.status);
  const safeOutputJson = JSON.stringify(responded.output ?? null).replace(
    /[\r\n\u2028\u2029]+/g,
    ' '
  );
  console.log(
    `[WEBMCP_RESULT] tool=${safeRequestedName} status=${safeStatus} output=${safeOutputJson}`
  );
  process.stdout.write(
    `[METRIC] WEBMCP_RESULT tool=${safeRequestedName} status=${safeStatus} output=${safeOutputJson}\n`
  );
  if (responded.status === 'Error')
    console.log(
      `[FINDING] WEBMCP_INVOCATION_ERROR ${sanitizeLogField(responded.errorText ?? 'unknown error')}`
    );
  if (responded.status === 'Timeout')
    console.log(
      `[FINDING] WEBMCP_INVOCATION_TIMEOUT no toolResponded within ${INVOKE_TIMEOUT_MS}ms`
    );
  console.log(`[ARTIFACT] WEBMCP_INVOCATION ${resultPath}`);
  return invocationArtifact;
}
