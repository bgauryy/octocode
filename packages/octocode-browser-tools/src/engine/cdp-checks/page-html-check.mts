/**
 * Page HTML: PAGEHTML_URL, PAGEHTML_SELECTOR, PAGEHTML_FRAMES (1/0), PAGEHTML_SHADOW (1/0).
 * Writes page.html (whole document, doctype included), frame-<n>.html per other frame,
 * selector-<n>.html per match and html-index.json. HTML stays in files; stdout carries counts.
 */
import type { Payload, Session } from '../cdp-connection.mjs';
import { errorMessage } from '../error-message.mjs';
import {
  attachFrameSessions,
  listFrames,
  type FrameRef,
} from './evidence-frames.mjs';
import {
  navigateAndWait,
  out,
  saveEvidence,
  saveIndex,
  showRows,
} from './evidence-io.mjs';
import { flagOption, textOption } from './stream-options.mjs';

type HtmlRow = {
  file: string;
  url: string;
  frame: string;
  bytes?: number;
  sha256?: string;
  selector?: string;
  shadowRoots?: number;
  error?: string;
};

type DomNode = {
  nodeId?: number;
  backendNodeId?: number;
  nodeType: number;
  nodeName: string;
  localName?: string;
  nodeValue?: string;
  publicId?: string;
  systemId?: string;
  shadowRootType?: string;
  attributes?: string[];
  children?: DomNode[];
  shadowRoots?: DomNode[];
  templateContent?: DomNode;
  contentDocument?: DomNode;
};

const VOID_TAGS = new Set([
  'area',
  'base',
  'br',
  'col',
  'embed',
  'hr',
  'img',
  'input',
  'link',
  'meta',
  'source',
  'track',
  'wbr',
]);

const RAW_TEXT_TAGS = new Set([
  'script',
  'style',
  'xmp',
  'iframe',
  'noembed',
  'noframes',
  'plaintext',
  'noscript',
]);

const authorShadowRoots = (node: DomNode) =>
  (node.shadowRoots ?? []).filter(
    sr => sr.shadowRootType === 'open' || sr.shadowRootType === 'closed'
  );

function countShadowRoots(root: DomNode): { total: number; closed: number } {
  let total = 0,
    closed = 0;
  const walk = (node: DomNode) => {
    for (const sr of authorShadowRoots(node)) {
      total++;
      if (sr.shadowRootType === 'closed') closed++;
      walk(sr);
    }
    if (node.templateContent) walk(node.templateContent);
    for (const child of node.children ?? []) walk(child);
  };
  walk(root);
  return { total, closed };
}

function collectShadowTree(root: DomNode) {
  const scopeNodeIds: number[] = [];
  const nodesById = new Map<number, DomNode>();
  const walk = (node: DomNode) => {
    if (typeof node.nodeId === 'number') nodesById.set(node.nodeId, node);
    for (const sr of authorShadowRoots(node)) {
      if (typeof sr.nodeId === 'number') scopeNodeIds.push(sr.nodeId);
      walk(sr);
    }
    if (node.templateContent) walk(node.templateContent);
    for (const child of node.children ?? []) walk(child);
  };
  walk(root);
  return { scopeNodeIds, nodesById };
}

const escapeText = (value: string) =>
  value.replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;');

const escapeAttr = (value: string) =>
  value.replace(/&/g, '&amp;').replace(/"/g, '&quot;');

/** Serializes a pierced CDP DOM node tree, including open and closed author shadow roots. */
function serializeDomNode(node: DomNode, parentTag = ''): string {
  switch (node.nodeType) {
    case 9:
    case 11:
      return (node.children ?? [])
        .map(child => serializeDomNode(child))
        .join('');
    case 10: {
      const pub = node.publicId
        ? ` PUBLIC "${node.publicId}"${node.systemId ? ` "${node.systemId}"` : ''}`
        : node.systemId
          ? ` SYSTEM "${node.systemId}"`
          : '';
      return `<!DOCTYPE ${node.nodeName || 'html'}${pub}>`;
    }
    case 3:
      return RAW_TEXT_TAGS.has(parentTag)
        ? (node.nodeValue ?? '')
        : escapeText(node.nodeValue ?? '');
    case 8:
      return `<!--${node.nodeValue ?? ''}-->`;
    case 1: {
      const tag = (node.localName || node.nodeName || 'div').toLowerCase();
      const rawAttrs = node.attributes ?? [];
      let attrs = '';
      for (let i = 0; i + 1 < rawAttrs.length; i += 2)
        attrs += ` ${rawAttrs[i]}="${escapeAttr(rawAttrs[i + 1])}"`;
      if (VOID_TAGS.has(tag)) return `<${tag}${attrs}>`;
      const shadows = authorShadowRoots(node)
        .map(
          sr =>
            `<template shadowrootmode="${sr.shadowRootType}">${serializeDomNode(sr)}</template>`
        )
        .join('');
      const body =
        tag === 'template' && node.templateContent
          ? serializeDomNode(node.templateContent)
          : (node.children ?? [])
              .map(child => serializeDomNode(child, tag))
              .join('');
      return `<${tag}${attrs}>${shadows}${body}</${tag}>`;
    }
    default:
      return '';
  }
}

// Serializes a document with every open shadow root (declarative shadow DOM form), doctype first.
const DOCUMENT_HTML = `function (doc) {
  const roots = [];
  const walk = root => {
    for (const el of root.querySelectorAll("*"))
      if (el.shadowRoot) { roots.push(el.shadowRoot); walk(el.shadowRoot); }
  };
  walk(doc);
  const doctype = doc.doctype ? new XMLSerializer().serializeToString(doc.doctype) : "";
  return { html: doctype + doc.documentElement.getHTML({ serializableShadowRoots: true, shadowRoots: roots }), roots: roots.length };
}`;

/** Runs the in-page serializer on the document of `sessionId` (the page session when undefined). */
async function shadowDocumentHtml(cdp: Session, sessionId?: string) {
  const { root } = (await cdp.send(
    'DOM.getDocument',
    { depth: -1, pierce: true },
    sessionId
  )) as { root: DomNode };
  const counts = countShadowRoots(root);
  if (counts.closed > 0)
    return { html: serializeDomNode(root), roots: counts.total };
  const { result, exceptionDetails } = await cdp.send<{
    html: string;
    roots: number;
  }>(
    'Runtime.evaluate',
    {
      expression: `(${DOCUMENT_HTML})(document)`,
      returnByValue: true,
    },
    sessionId
  );
  if (exceptionDetails || !result?.value)
    throw new Error(
      `element.getHTML is unavailable in this Chrome: ${exceptionDetails?.exception?.description ?? exceptionDetails?.text ?? 'no result'}`
    );
  return result.value;
}

async function documentHtml(
  cdp: Session,
  frame: FrameRef,
  shadow: boolean
): Promise<{ html: string; roots?: number }> {
  const { sessionId } = frame;
  if (shadow && (frame.main || sessionId)) {
    const { html, roots } = await shadowDocumentHtml(cdp, sessionId);
    return { html, roots };
  }
  if (frame.main || sessionId) {
    const { root } = await cdp.send(
      'DOM.getDocument',
      { depth: 0, pierce: false },
      sessionId
    );
    const { outerHTML } = await cdp.send(
      'DOM.getOuterHTML',
      { nodeId: root.nodeId },
      sessionId
    );
    return { html: outerHTML };
  }
  throw new Error('frame has no session');
}

/** A same-process child frame's document: the frame owner's contentDocument. */
async function childFrameHtml(
  cdp: Session,
  frame: FrameRef,
  shadow: boolean
): Promise<{ html: string; roots?: number }> {
  await cdp.send('DOM.getDocument', { depth: 0 }, frame.sessionId);
  const owner = await cdp.send(
    'DOM.getFrameOwner',
    { frameId: frame.frameId },
    frame.sessionId
  );
  const { node } = (await cdp.send(
    'DOM.describeNode',
    {
      backendNodeId: owner.backendNodeId,
      depth: shadow ? -1 : 1,
      pierce: true,
    },
    frame.sessionId
  )) as { node: DomNode };
  const content = node.contentDocument;
  if (!content?.backendNodeId)
    throw new Error('frame document is not reachable from its owner');
  if (shadow) {
    const counts = countShadowRoots(content);
    if (counts.closed > 0)
      return { html: serializeDomNode(content), roots: counts.total };
    const { object } = await cdp.send(
      'DOM.resolveNode',
      { backendNodeId: content.backendNodeId },
      frame.sessionId
    );
    const { result, exceptionDetails } = await cdp.send<{
      html: string;
      roots?: number;
    }>(
      'Runtime.callFunctionOn',
      {
        objectId: object.objectId,
        functionDeclaration: `function () { return (${DOCUMENT_HTML})(this); }`,
        returnByValue: true,
      },
      frame.sessionId
    );
    if (exceptionDetails || !result?.value)
      throw new Error(exceptionDetails?.text ?? 'no frame HTML result');
    return result.value;
  }
  const { outerHTML } = await cdp.send(
    'DOM.getOuterHTML',
    { backendNodeId: content.backendNodeId },
    frame.sessionId
  );
  return { html: outerHTML };
}

export async function run(cdp: Session) {
  const url = textOption('PAGEHTML_URL');
  const selector = textOption('PAGEHTML_SELECTOR');
  const frames = flagOption('PAGEHTML_FRAMES', false);
  const shadow = flagOption('PAGEHTML_SHADOW', false);
  const dir = cdp.outputDir;
  const rows: HtmlRow[] = [];
  const failures: { file: string; frame: string; error: string }[] = [];

  const fail = (row: HtmlRow, error: unknown) => {
    row.error = errorMessage(error);
    failures.push({ file: row.file, frame: row.frame, error: row.error });
  };

  const attached = frames ? await attachFrameSessions(cdp, ['Page']) : null;
  if (url) {
    const nav = await navigateAndWait(cdp, url);
    if (nav.errorText) {
      out(
        `[FINDING] PAGE_HTML_NAVIGATION_FAILED ${JSON.stringify({ url, error: nav.errorText })}`
      );
      process.exitCode = 1;
      return;
    }
  }
  await attached?.settle();
  const tree: FrameRef[] = await listFrames(
    cdp,
    attached?.sessions ?? new Map()
  );
  const main = tree.find(f => f.main) as FrameRef;

  // page.html: the document of the main frame.
  const pageRow: HtmlRow = {
    file: 'page.html',
    url: main.url,
    frame: main.frameId,
  };
  try {
    const { html, roots } = await documentHtml(cdp, main, shadow);
    Object.assign(pageRow, saveEvidence(dir, pageRow.file, html));
    if (shadow) pageRow.shadowRoots = roots;
  } catch (error) {
    fail(pageRow, error);
  }
  rows.push(pageRow);

  // frame-<n>.html: every other frame.
  if (frames) {
    let n = 0;
    for (const frame of tree.filter(f => !f.main)) {
      n++;
      const row: HtmlRow = {
        file: `frame-${n}.html`,
        url: frame.url,
        frame: frame.frameId,
      };
      try {
        const { html, roots } = frame.sessionId
          ? await documentHtml(cdp, { ...frame, main: false }, shadow)
          : await childFrameHtml(cdp, frame, shadow);
        Object.assign(row, saveEvidence(dir, row.file, html));
        if (shadow) row.shadowRoots = roots;
      } catch (error) {
        fail(row, error);
      }
      rows.push(row);
    }
  }
  await attached?.stop();

  // selector-<n>.html: one file per match.
  let matches = 0;
  if (selector) {
    try {
      const { root } = (await cdp.send('DOM.getDocument', {
        depth: -1,
        pierce: shadow,
      })) as { root: DomNode };
      const { scopeNodeIds, nodesById } = shadow
        ? collectShadowTree(root)
        : { scopeNodeIds: [], nodesById: new Map<number, DomNode>() };
      const queryRoots = [
        ...(typeof root.nodeId === 'number' ? [root.nodeId] : []),
        ...scopeNodeIds,
      ];
      const matchedIds: number[] = [];
      for (const scopeId of queryRoots) {
        const found: Payload = await cdp.send('DOM.querySelectorAll', {
          nodeId: scopeId,
          selector,
        });
        for (const nodeId of (found.nodeIds as number[] | undefined) ?? [])
          matchedIds.push(nodeId);
      }
      for (const nodeId of matchedIds) {
        matches++;
        const row: HtmlRow = {
          file: `selector-${matches}.html`,
          url: main.url,
          frame: main.frameId,
          selector,
        };
        try {
          const domNode = nodesById.get(nodeId);
          const outerHTML =
            shadow && domNode && countShadowRoots(domNode).total > 0
              ? serializeDomNode(domNode)
              : (await cdp.send('DOM.getOuterHTML', { nodeId })).outerHTML;
          Object.assign(row, saveEvidence(dir, row.file, outerHTML));
        } catch (error) {
          fail(row, error);
        }
        rows.push(row);
      }
      if (!matches) {
        out(
          `[FINDING] PAGE_HTML_NO_MATCH ${JSON.stringify({ selector, url: main.url })}`
        );
        process.exitCode = 1;
      }
    } catch (error) {
      out(
        `[FINDING] PAGE_HTML_SELECTOR_FAILED ${JSON.stringify({ selector, error: errorMessage(error) })}`
      );
      process.exitCode = 1;
    }
  }

  const index = saveIndex(dir, 'html-index.json', rows);
  const saved = rows.filter(r => r.file && !r.error);
  out(
    `[METRIC] PAGE_HTML files=${saved.length} frames=${rows.filter(r => r.file.startsWith('frame-')).length} matches=${matches} bytes=${saved.reduce((s, r) => s + (r.bytes ?? 0), 0)} shadow=${shadow}`
  );
  showRows(
    rows,
    r =>
      `[HTML] ${r.file} ${r.error ? `unreadable ${r.error}` : `${r.bytes} bytes`} ${r.url}${r.selector ? ` selector=${r.selector}` : ''}`,
    'HTML',
    index
  );
  for (const row of rows.filter(r => r.error))
    out(`[FINDING] PAGE_HTML_UNAVAILABLE ${JSON.stringify(row)}`);
  out(`[ARTIFACT] PAGE_HTML ${index}`);
  for (const row of saved) out(`[ARTIFACT] HTML_FILE ${dir}/${row.file}`);
  if (failures.length) process.exitCode = 1;
}
