// Octocode🐙 Chrome Bridge MV3 Service Worker (Codex / Claude / Playwright-style extension bridge).
// Connects outbound over loopback WebSocket to local `default-browser-bridge` ports (9223, 9222),
// exposing `chrome.debugger` (full CDP) + `chrome.tabs` + `chrome.tabGroups` (purple "Octocode🐙" pill)
// strictly confined to tabs owned by Octocode (`octoOwnedTabs`).
const CANDIDATE_PORTS = [9223, 9222, 9224];
const sockets = new Map();
const attachedTabs = new Set();
const octoGroupedTabs = new Map();
const octoOwnedTabs = new Set();

function assertOctoOwnedTab(tabId) {
  if (!Number.isInteger(tabId) || tabId <= 0 || !octoOwnedTabs.has(tabId)) {
    throw new Error(
      `Refusing debugger access to non-Octocode tab ${String(tabId)}`
    );
  }
}

function injectOctocodeTabUx(tabId, groupTitle = 'Octocode🐙') {
  if (
    !chrome.scripting ||
    typeof tabId !== 'number' ||
    !octoOwnedTabs.has(tabId)
  ) {
    return;
  }
  const iconUrl = chrome.runtime.getURL('icons/icon-32.png');
  const trimmed = (groupTitle || '').trim();
  const label =
    !trimmed || trimmed === 'Octocode🐙'
      ? 'Octocode🐙 · Automated'
      : `Octocode🐙 · ${trimmed}`;
  chrome.scripting
    .executeScript({
      target: { tabId },
      func: (icon, badgeText) => {
        if (window.top !== window) return;
        const HOST_ID = '__octocode_automated_ux__';
        const head = document.head || document.documentElement;
        if (head) {
          for (const el of head.querySelectorAll('link[rel~="icon"]')) {
            if (el.getAttribute('data-octocode-ui') === '1') break;
            el.remove();
          }
          if (!head.querySelector('link[data-octocode-ui="1"]')) {
            const link = document.createElement('link');
            link.rel = 'icon';
            link.type = 'image/png';
            link.sizes = '32x32';
            link.setAttribute('data-octocode-ui', '1');
            link.href = icon;
            head.prepend(link);
          }
        }
        if (document.getElementById(HOST_ID)) return;
        const host = document.createElement('div');
        host.id = HOST_ID;
        host.setAttribute('data-octocode-ui', '1');
        host.setAttribute('aria-hidden', 'true');
        host.setAttribute('inert', '');
        host.style.cssText =
          'position:fixed!important;inset:0!important;pointer-events:none!important;z-index:2147483646!important;';
        const root = host.attachShadow({ mode: 'closed' });
        root.innerHTML = `
          <style>
            :host { all: initial; position: fixed; inset: 0; pointer-events: none; z-index: 2147483646; }
            .frame-svg { position: fixed; inset: 0; width: 100vw; height: 100vh; display: block; pointer-events: none; }
            .glow { position: fixed; inset: 8px; border-radius: 14px; box-shadow: inset 0 0 30px rgba(147, 51, 234, 0.30), inset 0 0 2px rgba(216, 180, 254, 0.78); pointer-events: none; }
            .badge { position: fixed; right: 16px; bottom: 16px; display: inline-flex; align-items: center; gap: 8px; padding: 5px 13px 5px 6px; border-radius: 999px; background: linear-gradient(135deg, rgba(46, 16, 101, 0.94), rgba(109, 40, 217, 0.94) 52%, rgba(162, 28, 175, 0.92)); border: 1px solid rgba(233, 213, 255, 0.68); box-shadow: 0 8px 24px rgba(88, 28, 135, 0.48); backdrop-filter: blur(12px); color: #faf5ff; font: 600 12px/1 -apple-system, BlinkMacSystemFont, "Segoe UI", sans-serif; pointer-events: none; }
            .logo { width: 22px; height: 22px; border-radius: 50%; display: block; box-shadow: 0 0 0 1.5px rgba(233, 213, 255, 0.85); }
            .dot { width: 7px; height: 7px; border-radius: 50%; background: #e9d5ff; box-shadow: 0 0 10px #c084fc; }
          </style>
          <svg class="frame-svg" aria-hidden="true">
            <defs>
              <linearGradient id="octoGrad" x1="0%" y1="0%" x2="100%" y2="100%">
                <stop offset="0%" stop-color="#3b0764" /><stop offset="28%" stop-color="#6d28d9" /><stop offset="58%" stop-color="#9333ea" /><stop offset="82%" stop-color="#c026d3" /><stop offset="100%" stop-color="#7c3aed" />
              </linearGradient>
              <mask id="octoCut">
                <rect x="0" y="0" width="100%" height="100%" fill="white" />
                <rect x="8" y="8" width="calc(100% - 16px)" height="calc(100% - 16px)" rx="14" ry="14" fill="black" />
              </mask>
            </defs>
            <rect x="0" y="0" width="100%" height="100%" fill="url(#octoGrad)" mask="url(#octoCut)" opacity="0.94" />
          </svg>
          <div class="glow"></div>
          <div class="badge"><img class="logo" src="${icon}" alt="" /><span class="label"></span><span class="dot"></span></div>
        `;
        const labelEl = root.querySelector('.label');
        if (labelEl) labelEl.textContent = badgeText;
        (document.body || document.documentElement).appendChild(host);
      },
      args: [iconUrl, label],
    })
    .catch(() => {});
}

async function ensureAttached(tabId) {
  assertOctoOwnedTab(tabId);
  if (attachedTabs.has(tabId)) return;
  await chrome.debugger.attach({ tabId }, '1.3');
  attachedTabs.add(tabId);
}

async function handleExtensionRequest(msg) {
  const { method, params = {} } = msg;
  if (method === 'Browser.getVersion') {
    return {
      product: navigator.userAgent.match(/Chrome\/[\d.]+/)?.[0] ?? 'Chrome',
      protocolVersion: '1.3',
      userAgent: navigator.userAgent,
      jsVersion: '',
    };
  }
  if (method === 'Target.getTargets') {
    const tabs = await chrome.tabs.query({});
    return {
      targetInfos: tabs
        .filter(t => typeof t.id === 'number' && octoOwnedTabs.has(t.id))
        .map(t => ({
          targetId: String(t.id),
          type: 'page',
          title: t.title ?? '',
          url: t.url ?? '',
          attached: attachedTabs.has(t.id),
        })),
    };
  }
  if (method === 'Target.createTarget' || method === 'Octocode.createTab') {
    const tab = await chrome.tabs.create({
      url: params.url || 'about:blank',
      active: params.background !== true,
    });
    if (typeof tab.id === 'number') {
      octoOwnedTabs.add(tab.id);
    }
    return { targetId: String(tab.id), tabId: tab.id };
  }
  if (method === 'Octocode.cdpAttach') {
    const tabId = Number(params.tabId ?? params.targetId);
    await ensureAttached(tabId);
    return { attached: true, tabId };
  }
  if (method === 'Octocode.cdpSend') {
    const tabId = Number(params.tabId ?? params.targetId);
    assertOctoOwnedTab(tabId);
    await ensureAttached(tabId);
    const cdpMethod = String(params.method ?? '');
    const cdpParams =
      params.params && typeof params.params === 'object' ? params.params : {};
    return (
      (await chrome.debugger.sendCommand({ tabId }, cdpMethod, cdpParams)) ?? {}
    );
  }
  if (method === 'Octocode.cdpDetach') {
    const tabId = Number(params.tabId ?? params.targetId);
    assertOctoOwnedTab(tabId);
    if (attachedTabs.has(tabId)) {
      await chrome.debugger.detach({ tabId }).catch(() => {});
      attachedTabs.delete(tabId);
    }
    return { detached: true, tabId };
  }
  if (method === 'Target.activateTarget') {
    const tabId = Number(params.targetId);
    assertOctoOwnedTab(tabId);
    const tab = await chrome.tabs.update(tabId, { active: true });
    if (tab?.windowId !== undefined) {
      await chrome.windows.update(tab.windowId, { focused: true });
    }
    return {};
  }
  if (method === 'Target.closeTarget') {
    const tabId = Number(params.targetId);
    assertOctoOwnedTab(tabId);
    if (attachedTabs.has(tabId)) {
      await chrome.debugger.detach({ tabId }).catch(() => {});
      attachedTabs.delete(tabId);
    }
    octoOwnedTabs.delete(tabId);
    octoGroupedTabs.delete(tabId);
    await chrome.tabs.remove(tabId);
    return { success: true };
  }
  if (method === 'Octocode.groupTabs') {
    const title = params.title || 'Octocode🐙';
    const color = params.color || 'purple';
    const rawIds = (params.targetIds ?? []).map(id => String(id));
    let tabIds = rawIds
      .map(id => Number(id))
      .filter(n => Number.isInteger(n) && n > 0 && octoOwnedTabs.has(n));
    if (!tabIds.length && rawIds.length && chrome.debugger?.getTargets) {
      const wanted = new Set(rawIds.filter(id => !/^\d+$/.test(id)));
      if (wanted.size > 0) {
        const dbgTargets = await chrome.debugger.getTargets().catch(() => []);
        tabIds = dbgTargets
          .filter(t => wanted.has(t.id) && typeof t.tabId === 'number')
          .map(t => t.tabId);
        for (const id of tabIds) octoOwnedTabs.add(id);
      }
    }
    if (!tabIds.length) return { grouped: 0, title, color };
    const firstTab = await chrome.tabs.get(tabIds[0]);
    const existing = await chrome.tabGroups.query({
      title,
      windowId: firstTab.windowId,
    });
    const groupId =
      existing[0]?.id !== undefined
        ? await chrome.tabs.group({ groupId: existing[0].id, tabIds })
        : await chrome.tabs.group({ tabIds });
    const updated = await chrome.tabGroups.update(groupId, {
      title,
      color,
      collapsed: false,
    });
    for (const id of tabIds) {
      octoOwnedTabs.add(id);
      octoGroupedTabs.set(id, title);
      injectOctocodeTabUx(id, title);
    }
    return {
      grouped: tabIds.length,
      groupId,
      title: updated.title ?? title,
      color: updated.color ?? color,
    };
  }
  if (params.octoTargetId !== undefined) {
    const tabId = Number(params.octoTargetId);
    assertOctoOwnedTab(tabId);
    const cleanParams = { ...params };
    delete cleanParams.octoTargetId;
    await ensureAttached(tabId);
    if (method === 'Target.detachFromTarget') {
      await chrome.debugger.detach({ tabId }).catch(() => {});
      attachedTabs.delete(tabId);
      return {};
    }
    return (
      (await chrome.debugger.sendCommand({ tabId }, method, cleanParams)) ?? {}
    );
  }
  if (
    method.endsWith('.enable') ||
    method.endsWith('.disable') ||
    method === 'Target.setDiscoverTargets' ||
    method === 'Target.setAutoAttach'
  ) {
    return {};
  }
  throw new Error(
    `${method} requires browser-level CDP: enable chrome://inspect/#remote-debugging in Chrome and re-run open.`
  );
}

Object.assign(globalThis, {
  __octocodeServiceWorker: {
    handleExtensionRequest,
    octoOwnedTabs,
    attachedTabs,
    octoGroupedTabs,
  },
});

function connectPort(port) {
  const existing = sockets.get(port);
  if (
    existing &&
    (existing.readyState === WebSocket.OPEN ||
      existing.readyState === WebSocket.CONNECTING)
  ) {
    return;
  }
  try {
    const ws = new WebSocket(`ws://127.0.0.1:${port}/octocode-extension`);
    sockets.set(port, ws);
    ws.addEventListener('message', async event => {
      let msg;
      try {
        msg = JSON.parse(String(event.data));
      } catch {
        return;
      }
      if (typeof msg?.id !== 'number') return;
      try {
        const result = await handleExtensionRequest(msg);
        ws.send(JSON.stringify({ id: msg.id, result }));
      } catch (err) {
        ws.send(
          JSON.stringify({
            id: msg.id,
            error: {
              code: -32000,
              message: err instanceof Error ? err.message : String(err),
            },
          })
        );
      }
    });
    ws.addEventListener('close', () => {
      if (sockets.get(port) === ws) sockets.delete(port);
    });
    ws.addEventListener('error', () => {
      try {
        ws.close();
      } catch {
        // Ignore socket close error.
      }
    });
  } catch {
    // Bridge port is not listening yet.
  }
}

function pollAll() {
  for (const port of CANDIDATE_PORTS) connectPort(port);
}

if (typeof chrome !== 'undefined' && chrome?.tabs && chrome?.alarms) {
  chrome.tabs.onCreated?.addListener(tab => {
    if (
      typeof tab?.id === 'number' &&
      typeof tab?.openerTabId === 'number' &&
      octoOwnedTabs.has(tab.openerTabId)
    ) {
      octoOwnedTabs.add(tab.id);
    }
  });

  chrome.tabs.onUpdated.addListener((tabId, changeInfo) => {
    if (
      octoOwnedTabs.has(tabId) &&
      octoGroupedTabs.has(tabId) &&
      changeInfo.status === 'complete'
    ) {
      injectOctocodeTabUx(tabId, octoGroupedTabs.get(tabId));
    }
  });

  chrome.tabs.onRemoved.addListener(tabId => {
    octoOwnedTabs.delete(tabId);
    octoGroupedTabs.delete(tabId);
    attachedTabs.delete(tabId);
  });

  chrome.debugger.onEvent.addListener((source, method, params) => {
    if (typeof source.tabId !== 'number' || !octoOwnedTabs.has(source.tabId)) {
      return;
    }
    const payload = JSON.stringify({
      type: 'cdp-event',
      targetId: String(source.tabId),
      method,
      params: params ?? {},
    });
    for (const ws of sockets.values()) {
      if (ws.readyState === WebSocket.OPEN) ws.send(payload);
    }
  });

  chrome.debugger.onDetach.addListener(source => {
    if (typeof source.tabId === 'number') attachedTabs.delete(source.tabId);
  });

  chrome.alarms.create('octocode-bridge-poll', { periodInMinutes: 0.25 });
  chrome.alarms.onAlarm.addListener(pollAll);
  chrome.runtime.onStartup.addListener(pollAll);
  chrome.runtime.onInstalled.addListener(pollAll);
  pollAll();
}
