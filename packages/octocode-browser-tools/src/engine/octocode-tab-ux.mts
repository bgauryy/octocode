// Unified visual design for Octocode non-private tab groups (`'Octocode🐙'` and named visual groups):
// 1. Sets the tab's `<link rel="icon">` to the Octocode octopus logo so users immediately see
//    the Octocode mark in Chrome's tab strip alongside the purple tab-group pill.
// 2. Mounts a non-interactive (`pointer-events: none`, `aria-hidden="true"`, `inert`) closed
//    Shadow DOM overlay with an 8px 5-stop purple-violet-magenta gradient padded viewport frame
//    (14px rounded inner corners + glowing violet rim + ambient inner glow) and a frosted pill
//    badge carrying the Octocode octopus logo and `"Octocode🐙 · Automated"` (or `"Octocode🐙 · <group>"`).
//    Because the host is `aria-hidden="true"` and `inert`, Chromium excludes it from `snapshot`
//    accessibility trees and `click`/`hover`/`elementFromPoint` hit-testing.
import { readSessionMeta } from './session-meta.mjs';
import { DEFAULT_OCTOCODE_GROUP } from './visual-tab-group.mjs';

export const OCTOCODE_ICON_DATA_URI =
  'data:image/png;base64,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';

export function octocodeBadgeLabel(
  groupTitle = DEFAULT_OCTOCODE_GROUP
): string {
  const trimmed = groupTitle.trim();
  return !trimmed || trimmed === DEFAULT_OCTOCODE_GROUP
    ? `${DEFAULT_OCTOCODE_GROUP} · Automated`
    : `${DEFAULT_OCTOCODE_GROUP} · ${trimmed}`;
}

export function buildOctocodeTabUxScript(
  groupTitle = DEFAULT_OCTOCODE_GROUP
): string {
  const label = octocodeBadgeLabel(groupTitle);
  return `(() => {
  if (typeof window === 'undefined' || window.top !== window) return;
  const ICON = ${JSON.stringify(OCTOCODE_ICON_DATA_URI)};
  const LABEL = ${JSON.stringify(label)};
  const HOST_ID = '__octocode_automated_ux__';
  const applyFavicon = () => {
    const head = document.head || document.documentElement;
    if (!head) return;
    for (const el of head.querySelectorAll('link[rel~="icon"]')) {
      if (el.getAttribute('data-octocode-ui') === '1') return;
      el.remove();
    }
    const link = document.createElement('link');
    link.rel = 'icon';
    link.type = 'image/png';
    link.sizes = '32x32';
    link.setAttribute('data-octocode-ui', '1');
    link.href = ICON;
    head.prepend(link);
  };
  const mount = () => {
    if (!document.documentElement) return;
    applyFavicon();
    if (document.getElementById(HOST_ID)) return;
    const host = document.createElement('div');
    host.id = HOST_ID;
    host.setAttribute('data-octocode-ui', '1');
    host.setAttribute('aria-hidden', 'true');
    host.setAttribute('inert', '');
    host.style.cssText = 'position:fixed!important;inset:0!important;pointer-events:none!important;z-index:2147483646!important;margin:0!important;padding:0!important;border:0!important;background:transparent!important;';
    const root = host.attachShadow({ mode: 'closed' });
    root.innerHTML = \`
      <style>
        :host { all: initial; position: fixed; inset: 0; pointer-events: none; z-index: 2147483646; }
        .frame-svg { position: fixed; inset: 0; width: 100vw; height: 100vh; display: block; pointer-events: none; }
        .glow {
          position: fixed;
          inset: 8px;
          border-radius: 14px;
          box-shadow: inset 0 0 30px rgba(147, 51, 234, 0.30), inset 0 0 2px rgba(216, 180, 254, 0.78);
          pointer-events: none;
        }
        .badge {
          position: fixed;
          right: 16px;
          bottom: 16px;
          display: inline-flex;
          align-items: center;
          gap: 8px;
          padding: 5px 13px 5px 6px;
          border-radius: 999px;
          background: linear-gradient(135deg, rgba(46, 16, 101, 0.94) 0%, rgba(109, 40, 217, 0.94) 52%, rgba(162, 28, 175, 0.92) 100%);
          border: 1px solid rgba(233, 213, 255, 0.68);
          box-shadow: 0 8px 24px rgba(88, 28, 135, 0.48), 0 0 0 1px rgba(139, 92, 246, 0.30);
          backdrop-filter: blur(12px);
          -webkit-backdrop-filter: blur(12px);
          color: #faf5ff;
          font: 600 12px/1 -apple-system, BlinkMacSystemFont, "Segoe UI", Roboto, sans-serif;
          letter-spacing: 0.02em;
          pointer-events: none;
          user-select: none;
        }
        .logo {
          width: 22px;
          height: 22px;
          border-radius: 50%;
          display: block;
          box-shadow: 0 0 0 1.5px rgba(233, 213, 255, 0.85);
        }
        .label {
          text-shadow: 0 1px 2px rgba(24, 9, 54, 0.45);
        }
        .dot {
          width: 7px;
          height: 7px;
          border-radius: 50%;
          background: #e9d5ff;
          box-shadow: 0 0 10px #c084fc;
          animation: octoPulse 2.2s ease-in-out infinite;
        }
        @keyframes octoPulse {
          0%, 100% { opacity: 1; transform: scale(1); }
          50% { opacity: 0.52; transform: scale(0.82); }
        }
      </style>
      <svg class="frame-svg" aria-hidden="true">
        <defs>
          <linearGradient id="octoGrad" x1="0%" y1="0%" x2="100%" y2="100%">
            <stop offset="0%" stop-color="#3b0764" />
            <stop offset="28%" stop-color="#6d28d9" />
            <stop offset="58%" stop-color="#9333ea" />
            <stop offset="82%" stop-color="#c026d3" />
            <stop offset="100%" stop-color="#7c3aed" />
          </linearGradient>
          <mask id="octoCut">
            <rect x="0" y="0" width="100%" height="100%" fill="white" />
            <rect x="8" y="8" width="calc(100% - 16px)" height="calc(100% - 16px)" rx="14" ry="14" fill="black" />
          </mask>
        </defs>
        <rect x="0" y="0" width="100%" height="100%" fill="url(#octoGrad)" mask="url(#octoCut)" opacity="0.94" />
      </svg>
      <div class="glow"></div>
      <div class="badge">
        <img class="logo" src="\${ICON}" alt="" />
        <span class="label"></span>
        <span class="dot"></span>
      </div>
    \`;
    const labelNode = root.querySelector('.label');
    if (labelNode) labelNode.textContent = LABEL;
    (document.body || document.documentElement).appendChild(host);
  };
  if (document.readyState === 'loading') {
    document.addEventListener('DOMContentLoaded', mount, { once: true });
  }
  mount();
})();`;
}

export const OCTOCODE_TAB_UX_SCRIPT = buildOctocodeTabUxScript(
  DEFAULT_OCTOCODE_GROUP
);

/**
 * Resolves the visual (non-private) group name owning `targetId` on `port`, or `null` when
 * the tab belongs to a plain ungrouped isolated browser or a private context.
 */
export function resolveVisualGroupForTab(
  port: string | number,
  targetId: string | undefined,
  workspace = process.cwd()
): string | null {
  const meta = readSessionMeta(port, workspace);
  if (meta.defaultBrowser) return DEFAULT_OCTOCODE_GROUP;
  if (!targetId || !meta.groups) return null;
  for (const [name, ids] of Object.entries(meta.groups)) {
    if (meta.contexts?.[name]) continue;
    if (ids.includes(targetId)) return name;
  }
  return null;
}

export function isTabInOctocodeGroup(
  port: string | number,
  targetId: string | undefined,
  workspace = process.cwd()
): boolean {
  return resolveVisualGroupForTab(port, targetId, workspace) !== null;
}

type CdpSender = {
  send(method: string, params?: Record<string, unknown>): Promise<unknown>;
};

/** Installs the Octocode🐙 favicon + purple-gradient viewport frame on the current and future navigations of a grouped tab. */
export async function installOctocodeTabUx(
  cdp: CdpSender,
  groupTitle = DEFAULT_OCTOCODE_GROUP
): Promise<void> {
  const source = buildOctocodeTabUxScript(groupTitle);
  await cdp.send('Page.enable').catch(() => {});
  await cdp
    .send('Page.addScriptToEvaluateOnNewDocument', { source })
    .catch(() => {});
  await cdp
    .send('Runtime.evaluate', { expression: source, returnByValue: true })
    .catch(() => {});
}
