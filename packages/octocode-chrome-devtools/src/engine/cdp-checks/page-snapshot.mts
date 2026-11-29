import {
  readTargetSnapshot,
  recordTargetSnapshot,
  writePageNodes,
} from './snapshot-resource.mjs';
import { writeFileSync } from 'fs';
import { dirname, join } from 'path';
import { fileURLToPath } from 'url';

import { waitForPageReady } from '../dom-actionability.mjs';
import { collectRefs, clip, flat } from '../ax-snapshot.mjs';
import { errorMessage } from '../error-message.mjs';
import type { CheckSession } from '../cdp-runner-session.mjs';
import type { RefUnit } from './dom-types.mjs';

/** ENRICH_FN's answer per printed ref; null for iframe refs it cannot reach. */
type Enrichment = {
  key: number | null;
  context: string;
  hint: string;
  href: string;
} | null;
type SavedRef = Pick<RefUnit, 'backendDOMNodeId' | 'role' | 'name'> & {
  frame?: string;
};

// Compact, ref-based page view from the accessibility tree: controls, headings, and
// non-semantic clickables in document order (same-process iframes inlined), each with a
// ref backed by a backendDOMNodeId that dom-operations-check.mjs accepts as DOM_REF.
// Every ref of the run is saved to page-snapshot.json; stdout shows one page of them.
//
// Env:
//   SNAPSHOT_MAX       refs per printed page (default 90, max 300)
//   SNAPSHOT_PAGE      page to print (default 1); refs keep global numbers e91…
//   SNAPSHOT_ROOT      only this region: CSS selector, eN ref, or rN region from the outline
//   SNAPSHOT_VIEWPORT  1 keeps only elements intersecting the current viewport
//   SNAPSHOT_OUTLINE   1 prints landmarks/headings with ref spans instead of refs
//   SNAPSHOT_CONTEXT   0 drops row/card context lines and inferred names (default on)
//   SNAPSHOT_URLS      1 appends link targets (→ /path)
//   SNAPSHOT_CLICKABLE 0 skips cursor:pointer/onclick detection (one DOMSnapshot call)
//   SNAPSHOT_TEXT      print the first N chars (max 4000) of document/root text; full text -> page-text.txt
//   SNAPSHOT_STDOUT    summary keeps refs on disk
//   SNAPSHOT_DEPTH     max AX tree depth (default unlimited)

type Env = Record<string, string | undefined>;

/** The recipe's settings from SNAPSHOT_* variables: the process env standalone, the validated options in a plan. */
function readConfig(env: Env) {
  const int = (name: string, fallback: number) =>
    Number.parseInt(env[name] ?? String(fallback), 10);
  return {
    DEPTH: int('SNAPSHOT_DEPTH', -1),
    MAX_REFS: Math.max(1, Math.min(300, int('SNAPSHOT_MAX', 90) || 90)),
    PAGE: Math.max(1, int('SNAPSHOT_PAGE', 1) || 1),
    ROOT: (env.SNAPSHOT_ROOT ?? '').trim(),
    VIEWPORT: env.SNAPSHOT_VIEWPORT === '1',
    OUTLINE: env.SNAPSHOT_OUTLINE === '1',
    CONTEXT: env.SNAPSHOT_CONTEXT !== '0',
    URLS: env.SNAPSHOT_URLS === '1',
    CLICKABLE: env.SNAPSHOT_CLICKABLE !== '0',
    SUMMARY: env.SNAPSHOT_STDOUT === 'summary',
    TEXT_CHARS: Math.max(0, Math.min(4000, int('SNAPSHOT_TEXT', 0) || 0)),
  };
}
const MAX_CONTEXT = 110;

async function rootBackendId(cdp: CheckSession, ROOT: string): Promise<number> {
  if (/^[er]\d+$/.test(ROOT)) {
    const prev = readTargetSnapshot(cdp)?.data;
    const entry = ROOT.startsWith('e')
      ? prev?.refs?.[ROOT]
      : prev?.regions?.[ROOT];
    if (!entry)
      throw new Error(
        `SNAPSHOT_ROOT=${ROOT} not in the last snapshot; run page-snapshot (SNAPSHOT_OUTLINE=1 for regions) first`
      );
    return entry.backendDOMNodeId;
  }
  const { root } = await cdp.send('DOM.getDocument', { depth: 0 });
  const { nodeId } = await cdp.send('DOM.querySelector', {
    nodeId: root.nodeId,
    selector: ROOT,
  });
  if (!nodeId)
    throw new Error(
      `SNAPSHOT_ROOT selector ${JSON.stringify(ROOT)} matched nothing`
    );
  return (await cdp.send('DOM.describeNode', { nodeId })).node.backendNodeId;
}

/** Passively inspects registered Chrome 150+ WebMCP tools on top-level snapshots; silent when unsupported or empty. */
async function probeWebMcpTools(cdp: CheckSession): Promise<
  {
    name: string;
    frameId: string;
    readOnly: boolean;
    description?: string;
  }[]
> {
  const discovered = new Map<
    string,
    {
      name: string;
      frameId: string;
      readOnly: boolean;
      description?: string;
    }
  >();
  const onAdded = (payload: {
    tools?: {
      frameId?: string;
      name?: string;
      description?: string;
      annotations?: { readOnly?: boolean };
    }[];
  }) => {
    for (const tool of payload?.tools ?? []) {
      if (typeof tool?.name !== 'string' || !tool.name) continue;
      const frameId = typeof tool.frameId === 'string' ? tool.frameId : '';
      discovered.set(`${frameId}::${tool.name}`, {
        name: tool.name,
        frameId,
        readOnly: tool.annotations?.readOnly === true,
        ...(typeof tool.description === 'string' && tool.description
          ? { description: clip(tool.description, 120) }
          : {}),
      });
    }
  };
  cdp.on('WebMCP.toolsAdded', onAdded);
  try {
    await cdp.send('WebMCP.enable');
    await new Promise(r => setTimeout(r, 45));
    await cdp.send('WebMCP.disable').catch(() => {});
  } catch {
    // Browser build or flags do not enable WebMCP; stay silent.
  } finally {
    cdp.off('WebMCP.toolsAdded', onAdded);
  }
  return [...discovered.values()];
}
// One page-side pass over the printed refs: inferred names for unnamed controls, link
// targets, and the row/card text around each ref (list items, table rows, articles, cards).
const ENRICH_FN = `function(...els) {
  const ROW = 'tr, li, article, [role=row], [role=listitem], [role=article], [class*=card i], [class*=item i]';
  const groups = new Map();
  const text = (el) => (el?.innerText || '').replace(/\\s+/g, ' ').trim();
  const isItemStart = (el) => /^\\s*\\d+[.)]/.test(text(el));
  const pathOf = (href) => { try { const u = new URL(href, location.href); return (u.origin === location.origin ? '' : u.host) + u.pathname + u.search; } catch { return ''; } };
  function hint(el) {
    const own = text(el);
    if (own) return own.slice(0, 80);
    const t = el.getAttribute('title') || el.querySelector('[title]')?.getAttribute('title');
    if (t) return t;
    const desc = el.getAttribute('aria-describedby');
    if (desc) { const d = text(document.getElementById(desc)); if (d) return d; }
    const img = el.querySelector('img, svg');
    if (img) {
      const alt = img.getAttribute('alt') || img.querySelector?.('title')?.textContent;
      if (alt) return alt;
      const src = img.getAttribute('src');
      if (src) return 'img ' + src.split(/[?#]/)[0].split('/').pop();
    }
    const cls = [el, ...el.querySelectorAll('*')].map((n) => (typeof n.className === 'string' ? n.className : '')).join(' ').split(/\\s+/).find((c) => c.length > 2);
    const href = el.getAttribute('href');
    return [cls, href && '\\u2192 ' + pathOf(href).slice(0, 50)].filter(Boolean).join(' ');
  }
  return els.map((el) => {
    if (!el || el.nodeType !== 1) return null;
    const row = el.closest(ROW);
    let key = null;
    let context = '';
    if (row && row !== document.body) {
      // Item row + meta row tables (Hacker News style): fold the following row in.
      const owner = row.localName === 'tr' && !isItemStart(row) && row.previousElementSibling && isItemStart(row.previousElementSibling) ? row.previousElementSibling : row;
      if (!groups.has(owner)) {
        let t = text(owner);
        const next = owner.nextElementSibling;
        if (owner.localName === 'tr' && isItemStart(owner) && next && !isItemStart(next)) t += ' \\u00b7 ' + text(next);
        groups.set(owner, { id: groups.size + 1, t });
      }
      const g = groups.get(owner);
      key = g.id; context = g.t;
    }
    const href = el.closest('a[href]')?.getAttribute('href');
    return { key, context, hint: hint(el), href: href ? pathOf(href).slice(0, 80) : '' };
  });
}`;

async function enrich(
  cdp: CheckSession,
  nodes: RefUnit[]
): Promise<Enrichment[]> {
  if (!nodes.length) return [];
  const objectIds: (string | null)[] = [];
  for (const n of nodes) {
    if (n.frame) {
      objectIds.push(null);
      continue;
    }
    const r = await cdp
      .send('DOM.resolveNode', {
        backendNodeId: n.backendDOMNodeId,
        objectGroup: 'snapshot',
      })
      .catch(() => null);
    objectIds.push(r?.object?.objectId ?? null);
  }
  const anchor = objectIds.find(Boolean);
  if (!anchor) return [];
  try {
    // Iframe elements live in another execution context, so they are passed as null and keep AX names only.
    const res = await cdp.send('Runtime.callFunctionOn', {
      objectId: anchor,
      functionDeclaration: ENRICH_FN,
      arguments: objectIds.map(objectId =>
        objectId ? { objectId } : { value: null }
      ),
      returnByValue: true,
    });
    return res.result?.value ?? [];
  } catch {
    return [];
  } finally {
    await cdp
      .send('Runtime.releaseObjectGroup', { objectGroup: 'snapshot' })
      .catch(() => {});
  }
}

export async function run(cdp: CheckSession, env: Env = process.env) {
  const {
    DEPTH,
    MAX_REFS,
    PAGE,
    ROOT,
    VIEWPORT,
    OUTLINE,
    CONTEXT,
    URLS,
    CLICKABLE,
    SUMMARY,
    TEXT_CHARS,
  } = readConfig(env);
  const ready = await waitForPageReady(
    cdp,
    Number(env.SNAPSHOT_WAIT_MS || 8000),
    {
      selector: env.SNAPSHOT_WAIT_SELECTOR || '',
      text: env.SNAPSHOT_WAIT_TEXT || '',
    }
  );
  if (!ready && (env.SNAPSHOT_WAIT_SELECTOR || env.SNAPSHOT_WAIT_TEXT))
    process.exitCode = 1;
  if (!ready)
    console.log(
      '[FINDING] PAGE_NOT_FULLY_LOADED document or requested content did not become ready within timeout — snapshot may be incomplete'
    );

  const viewport = VIEWPORT
    ? (await cdp.send('Page.getLayoutMetrics')).cssVisualViewport
    : null;
  const selectedRootBackendId = ROOT ? await rootBackendId(cdp, ROOT) : null;
  const { useful, regions, totalNodes, findings } = await collectRefs(cdp, {
    rootBackendId: selectedRootBackendId,
    viewport,
    clickable: CLICKABLE,
    depth: DEPTH,
  });
  for (const f of findings) console.log(`[FINDING] ${f}`);

  const refs: Record<string, SavedRef> = {};
  useful.forEach((n, i) => {
    refs[`e${i + 1}`] = {
      backendDOMNodeId: n.backendDOMNodeId,
      role: n.role,
      name: n.fullName,
      frame: n.frame,
    };
  });
  const regionRefs: Record<string, SavedRef> = {};
  regions.forEach((r, i) => {
    regionRefs[`r${i + 1}`] = {
      backendDOMNodeId: r.backendDOMNodeId,
      role: r.role,
      name: r.name,
    };
  });

  const pages = Math.max(1, Math.ceil(useful.length / MAX_REFS));
  const first = (PAGE - 1) * MAX_REFS;
  const shown = useful.slice(first, first + MAX_REFS);

  const artifactPath = join(cdp.outputDir, 'page-snapshot.json');
  const snapshot: Record<string, unknown> = {
    targetId: cdp.targetInfo.id,
    url: cdp.targetInfo.url,
    root: ROOT || null,
    viewport: VIEWPORT,
    refs,
    regions: regionRefs,
    coverage: { totalAxNodes: totalNodes, findings },
  };
  const continuation = (view: string) =>
    JSON.stringify({
      command: process.execPath,
      args: [
        join(dirname(fileURLToPath(import.meta.url)), 'snapshot-query.mjs'),
        '--file',
        artifactPath,
        '--page',
        String(PAGE + 1),
        '--limit',
        String(MAX_REFS),
        '--view',
        view,
      ],
    });
  recordTargetSnapshot(cdp, {
    type: 'page-snapshot',
    targetUrl: cdp.targetInfo.url,
    refCount: useful.length,
    totalAxNodes: totalNodes,
    artifactPath,
  });

  const title =
    (
      await cdp
        .send('Runtime.evaluate', {
          expression: 'document.title',
          returnByValue: true,
        })
        .catch(() => null)
    )?.result?.value ?? '';
  snapshot.title = String(title);
  console.log(
    `[PAGE] "${clip(String(title), 120)}" ${cdp.targetInfo.url}${ROOT ? ` root=${ROOT}` : ''}${VIEWPORT ? ' viewport' : ''}`
  );
  const span =
    shown.length && !OUTLINE
      ? ` showing=e${first + 1}-e${first + shown.length}`
      : '';
  console.log(
    `[METRIC] SNAPSHOT refs=${useful.length}${span}${OUTLINE ? '' : ` page=${PAGE}/${pages}`} totalAxNodes=${totalNodes}`
  );
  if (!OUTLINE && pages > 1 && regions.length > 0) {
    const regionSummary = regions
      .slice(0, 6)
      .map(
        (r, idx) =>
          `r${idx + 1} ${r.role}${r.name ? ` "${clip(r.name, 30)}"` : ''} e${r.start + 1}-e${r.end} (${r.end - r.start})`
      )
      .join(' | ');
    const mainReg = regions.find(r => r.role === 'main');
    const mainControls =
      mainReg && mainReg.end - mainReg.start <= 12
        ? `: ${useful
            .slice(mainReg.start, mainReg.end)
            .map(
              (n, idx) =>
                `[e${mainReg.start + idx + 1}] ${n.role === 'heading' && n.level ? `h${n.level}` : n.role}${n.name ? ` "${clip(n.name, 40)}"` : ''}`
            )
            .join(', ')}`
        : '';
    console.log(
      `[METRIC] SNAPSHOT_OUTLINE ${regionSummary}${mainControls} (narrow with options: {"SNAPSHOT_ROOT":"main"})`
    );
  }
  if (!ROOT && PAGE === 1) {
    const webmcpTools = await probeWebMcpTools(cdp);
    if (webmcpTools.length > 0) {
      snapshot.webmcpTools = webmcpTools;
      console.log(
        `[WEBMCP] tools=${webmcpTools.length} names=${webmcpTools.map(t => t.name).join(',')} — prefer cdp WebMCP.invokeTool or check --recipe webmcp-tools`
      );
    }
  }

  if (OUTLINE) {
    const items: { at: number; order: number; line: string }[] = [];
    const regionNames = new Set(regions.map(r => r.name).filter(Boolean));
    regions.forEach((r, i) =>
      items.push({
        at: r.start,
        order: i,
        line: `r${i + 1} ${r.role}${r.name ? ` "${r.name}"` : ''} — ${r.end - r.start} refs${r.end > r.start ? ` e${r.start + 1}-e${r.end}` : ''}`,
      })
    );
    useful.forEach((n, i) => {
      if (
        n.role === 'heading' &&
        (n.level ?? 9) <= 3 &&
        !regionNames.has(n.name)
      )
        items.push({
          at: i,
          order: Infinity,
          line: `  h${n.level ?? ''} "${n.name}" e${i + 1}`,
        });
    });
    items.sort((a, b) => a.at - b.at || a.order - b.order);
    snapshot.outline = items;
    for (const it of items.slice(first, first + MAX_REFS))
      console.log(`[OUTLINE] ${it.line}`);
    if (first + MAX_REFS < items.length)
      console.log(`[NEXT] ${continuation('outline')}`);
    console.log(
      '[REASON] Narrow with SNAPSHOT_ROOT=rN (or a CSS selector), or page with SNAPSHOT_PAGE.'
    );
  } else if (!SUMMARY) {
    const extra = CONTEXT || URLS ? await enrich(cdp, shown) : [];
    const namesByGroup = new Map<number, string[]>();
    shown.forEach((n, i) => {
      const k = extra[i]?.key;
      if (k)
        namesByGroup.set(k, [
          ...(namesByGroup.get(k) ?? []),
          n.fullName || flat(extra[i]?.hint),
        ]);
    });
    let lastKey: number | null = null;
    let lastFrame: string | undefined;
    shown.forEach((n, i) => {
      const e = extra[i];
      if (n.frame !== lastFrame && n.frame)
        console.log(`[SNAPSHOT] — iframe ${clip(n.frame, 90)}`);
      lastFrame = n.frame;
      if (CONTEXT && e?.key && e.key !== lastKey) {
        const ctx = flat(e.context);
        // Print context only when it says more than the group's own control names.
        let residual = ctx;
        for (const name of namesByGroup.get(e.key) ?? [])
          if (name) residual = residual.split(name).join(' ');
        if (residual.replace(/[^\p{L}\p{N}]/gu, '').length >= 8)
          console.log(`[SNAPSHOT] — ${clip(ctx, MAX_CONTEXT)}`);
      }
      lastKey = e?.key ?? null;
      const role =
        n.role === 'heading' ? (n.level ? `h${n.level}` : 'heading') : n.role;
      const label = n.name
        ? ` "${n.name}"`
        : CONTEXT && e?.hint
          ? ` ~"${clip(flat(e.hint), 60)}"`
          : '';
      const url = URLS && e?.href && n.role === 'link' ? ` → ${e.href}` : '';
      console.log(`[SNAPSHOT] [e${first + i + 1}] ${role}${label}${url}`);
    });
    if (PAGE < pages) console.log(`[NEXT] ${continuation('refs')}`);
  }
  writeFileSync(artifactPath, `${JSON.stringify(snapshot, null, 2)}\n`, {
    mode: 0o600,
  });
  console.log(`[ARTIFACT] PAGE_SNAPSHOT ${artifactPath}`);
  writePageNodes(join(cdp.outputDir, 'page-nodes.txt'), useful);
  if (TEXT_CHARS > 0) {
    let text: string;
    try {
      let response;
      if (selectedRootBackendId !== null) {
        const { object } = await cdp.send('DOM.resolveNode', {
          backendNodeId: selectedRootBackendId,
          objectGroup: 'snapshot-text',
        });
        response = await cdp.send('Runtime.callFunctionOn', {
          objectId: object.objectId,
          functionDeclaration: 'function() { return this.innerText; }',
          returnByValue: true,
        });
      } else {
        response = await cdp.send('Runtime.evaluate', {
          returnByValue: true,
          expression: '(document.body || document.documentElement).innerText',
        });
      }
      if (
        response.exceptionDetails ||
        typeof response.result?.value !== 'string'
      )
        throw new Error('Document or selected root text could not be read');
      text = response.result.value;
    } catch (error) {
      throw new Error(`PAGE_TEXT_UNAVAILABLE: ${errorMessage(error)}`);
    } finally {
      if (selectedRootBackendId !== null)
        await cdp
          .send('Runtime.releaseObjectGroup', { objectGroup: 'snapshot-text' })
          .catch(() => {});
    }
    const textPath = join(cdp.outputDir, 'page-text.txt');
    writeFileSync(textPath, `${text}\n`, { mode: 0o600 });
    console.log(
      `[TEXT] ${text.slice(0, TEXT_CHARS)}${text.length > TEXT_CHARS ? `… (+${text.length - TEXT_CHARS} chars)` : ''}`
    );
    console.log(`[ARTIFACT] PAGE_TEXT ${textPath}`);
  }
}
