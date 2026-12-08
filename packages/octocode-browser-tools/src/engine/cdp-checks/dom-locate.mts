// Finding a step's element (snapshot ref, role + name, or CSS selector) and checking it in the page.
import { readTargetSnapshot } from './snapshot-resource.mjs';
import { collectRoleCandidates } from '../ax-snapshot.mjs';
import { PAGE_STATE_JS, coreBodyJs } from './dom-page-scripts.mjs';
import { observedDomFailure } from './dom-failure.mjs';
import { waitEndsAt } from './dom-config.mjs';
import {
  DESCRIBE_ELEMENT_FN,
  SHADOW_COMBINATOR,
  actionCachePath,
  readCacheEntry,
  type CacheEntry,
} from '../action-cache.mjs';
import { ACTIONABILITY_HELPERS_JS } from '../dom-actionability.mjs';
import { setTimeout as sleep } from 'node:timers/promises';
import type { Session } from '../cdp-connection.mjs';
import type { CdpEvaluateResult } from '../cdp-types.mjs';
import type {
  DomConfig,
  DomContext,
  DomStep,
  LocatedStep,
  RefUnit,
  RememberedLocator,
  SnapshotRef,
  StepDetails,
} from './dom-types.mjs';

/** A missed lookup, reported as the step's result. */
type Miss = { miss: LocatedStep };

// Refs come from the latest page-snapshot.json (or refs added by an earlier [NEW] diff).
export function resolveRefEntry(cdp: Session, ref: string): SnapshotRef {
  const snap = readTargetSnapshot(cdp);
  if (!snap)
    throw new Error(
      'No page-snapshot resource found for this target — run scripts/cdp-checks/page-snapshot.mjs on the same --port first.'
    );
  if (!snap.data.targetId || snap.data.targetId !== cdp.targetInfo.id)
    throw new Error(
      'Snapshot refs belong to another target or lack target identity; snapshot this target first'
    );
  const entry = snap.data.refs?.[ref];
  if (!entry)
    throw new Error(
      `Ref ${ref} not found in ${snap.path}. Available: ${Object.keys(
        snap.data.refs ?? {}
      )
        .slice(0, 40)
        .join(', ')}`
    );
  return entry;
}

const valueOf = (
  res: CdpEvaluateResult<StepDetails> | null | undefined
): StepDetails =>
  res?.result?.value ?? {
    found: false,
    error:
      res?.exceptionDetails?.exception?.description?.split('\n')[0] ??
      'No value returned',
  };

const checkArgs = (step: DomStep, cfg: DomConfig) =>
  [step.action, step.value, cfg.stabilityMs, cfg.mode, step.key]
    .map(v => JSON.stringify(v))
    .join(', ');

/**
 * The matches of a `host >>> inner` selector: each segment but the last picks hosts in the current
 * roots, whose open shadow roots become the next roots. Returns the match count and a resolver.
 */
async function piercedMatches(cdp: Session, selector: string) {
  const segments = selector.split(SHADOW_COMBINATOR).map(s => s.trim());
  const list = await cdp.send('Runtime.evaluate', {
    expression: `(() => {
      const segments = ${JSON.stringify(segments)};
      let roots = [document];
      for (const segment of segments.slice(0, -1))
        roots = roots.flatMap(r => [...r.querySelectorAll(segment)]).flatMap(el => el.shadowRoot ? [el.shadowRoot] : []);
      return roots.flatMap(r => [...r.querySelectorAll(segments[segments.length - 1])]);
    })()`,
  });
  const listId = list.result?.objectId;
  if (list.exceptionDetails || !listId)
    throw new Error(
      list.exceptionDetails?.exception?.description?.split('\n')[0] ??
        `Invalid selector: ${selector}`
    );
  const length = await cdp.send<number>('Runtime.callFunctionOn', {
    objectId: listId,
    functionDeclaration: 'function() { return this.length; }',
    returnByValue: true,
  });
  return {
    count: length.result?.value ?? 0,
    async at(index: number) {
      const item = await cdp.send('Runtime.callFunctionOn', {
        objectId: listId,
        functionDeclaration: 'function(i) { return this[i]; }',
        arguments: [{ value: index }],
      });
      return item.result?.objectId ?? null;
    },
    release: () => releaseObject(cdp, listId),
  };
}

async function selectorObject(
  cdp: Session,
  step: DomStep,
  strict = false
): Promise<{ objectId: string | null; details?: StepDetails }> {
  if (step.selector.includes(SHADOW_COMBINATOR)) return pierceObject(cdp, step);
  if (step.action === 'wait' && !strict) {
    // Waits choose a visible text match among all candidates, which native CSS
    // querying alone cannot express. The read stays in the selected frame realm.
    const located = await cdp.send<StepDetails>('Runtime.evaluate', {
      expression: `(() => {
        ${ACTIONABILITY_HELPERS_JS}
        const matches = [...document.querySelectorAll(${JSON.stringify(step.selector)})];
        return matches.find(el => isVisible(el) && (!${JSON.stringify(step.value)} || (el.innerText || '').includes(${JSON.stringify(step.value)}))) || matches[0] || null;
      })()`,
    });
    return located.exceptionDetails
      ? { objectId: null, details: valueOf(located) }
      : { objectId: located.result?.objectId ?? null };
  }
  // Scoped sessions bind the document and resolved object to the selected frame.
  const { root } = await cdp.send('DOM.getDocument', { depth: 0 });
  const { nodeIds } = await cdp.send('DOM.querySelectorAll', {
    nodeId: root.nodeId,
    selector: step.selector,
  });
  if (!nodeIds.length) return { objectId: null };
  if (step.nth !== undefined) {
    if (step.nth >= nodeIds.length) {
      return {
        objectId: null,
        details: {
          found: false,
          error: `Selector matched ${nodeIds.length} elements; nth=${step.nth} is out of range`,
        },
      };
    }
    const { object } = await cdp.send('DOM.resolveNode', {
      nodeId: nodeIds[step.nth],
    });
    return { objectId: object?.objectId ?? null };
  }
  if (nodeIds.length > 1 && (strict || step.action !== 'inspect'))
    return {
      objectId: null,
      details: {
        found: false,
        ambiguous: true,
        error: `Ambiguous selector: ${nodeIds.length} matches`,
      },
    };
  const { object } = await cdp.send('DOM.resolveNode', { nodeId: nodeIds[0] });
  return { objectId: object?.objectId ?? null };
}

async function pierceObject(
  cdp: Session,
  step: DomStep
): Promise<{ objectId: string | null; details?: StepDetails }> {
  const matches = await piercedMatches(cdp, step.selector);
  try {
    if (!matches.count) return { objectId: null };
    if (step.nth !== undefined) {
      if (step.nth >= matches.count)
        return {
          objectId: null,
          details: {
            found: false,
            error: `Selector matched ${matches.count} elements; nth=${step.nth} is out of range`,
          },
        };
      return { objectId: await matches.at(step.nth) };
    }
    if (matches.count > 1 && step.action !== 'inspect')
      return {
        objectId: null,
        details: {
          found: false,
          ambiguous: true,
          error: `Ambiguous selector: ${matches.count} matches`,
        },
      };
    return { objectId: await matches.at(0) };
  } finally {
    await matches.release();
  }
}

async function releaseObject(cdp: Session, objectId: string | null) {
  if (objectId)
    await cdp.send('Runtime.releaseObject', { objectId }).catch(() => {});
}

async function locateBySelector(cdp: Session, step: DomStep, cfg: DomConfig) {
  const located = await selectorObject(cdp, step);
  const { objectId } = located;
  let details: StepDetails;
  try {
    details =
      located.details ??
      (objectId
        ? await checkObject(cdp, step, objectId, cfg)
        : { found: false });
  } catch (error) {
    await releaseObject(cdp, objectId);
    throw error;
  }
  details.selector = step.selector;
  return { label: `selector:${step.selector}`, details, objectId };
}

function matchByName(
  pool: RefUnit[],
  name: string,
  exact: boolean | undefined
): RefUnit[] {
  if (!name) return pool;
  if (exact === false) {
    const needle = name.toLowerCase();
    return pool.filter(n => n.fullName.toLowerCase().includes(needle));
  }
  const exactMatches = pool.filter(n => n.fullName === name);
  if (exactMatches.length || exact !== undefined) return exactMatches;
  const needle = name.toLowerCase();
  const sub = pool.filter(n => n.fullName.toLowerCase().includes(needle));
  return sub.length === 1 ? sub : [];
}

/** Roles an action can operate on; a name-only step that matches several elements keeps these. */
const PICKER_ROLES = new Set(['Date', 'DateTime', 'InputTime', 'ColorWell']);

const ACTION_ROLES: Record<string, readonly string[]> = {
  // Date, DateTime, InputTime and ColorWell are Chrome's roles for picker inputs.
  fill: [
    'textbox',
    'searchbox',
    'spinbutton',
    'combobox',
    'slider',
    ...PICKER_ROLES,
  ],
  type: ['textbox', 'searchbox', 'spinbutton', 'combobox'],
  select: ['combobox', 'listbox'],
  check: ['checkbox', 'radio', 'switch', 'menuitemcheckbox', 'menuitemradio'],
  uncheck: ['checkbox', 'radio', 'switch', 'menuitemcheckbox', 'menuitemradio'],
};

/**
 * A name-only match narrowed to the roles its action can operate on. The full accessibility
 * tree (fallback) is consulted when the snapshot refs hold no fitting element: a date input,
 * for one, appears there only by its inner fields.
 */
function narrowToAction(
  step: DomStep,
  candidates: RefUnit[],
  fallback: RefUnit[]
) {
  const roles = ACTION_ROLES[step.action];
  if (step.role || !roles) return candidates;
  const fits = (n: RefUnit) => roles.includes(n.role);
  if (candidates.some(fits))
    return candidates.length < 2 ? candidates : candidates.filter(fits);
  const deeper = matchByName(fallback, step.name, step.exact).filter(fits);
  return deeper.length ? deeper : candidates;
}

/** The roles that carry this name when the requested role has none; names them in the miss. */
function sameNameOtherRoles(step: DomStep, others: RefUnit[] = []) {
  if (!step.role || !step.name) return [];
  return matchByName(others, step.name, step.exact)
    .filter(n => n.interactive || PICKER_ROLES.has(n.role))
    .map(n => ({ role: n.role, name: n.fullName }));
}

/** The unique snapshot-free entry for role + name (with optional `nth` and `exact: false` / unique substring fallback), or the not-found result. */
async function entryByRoleName(
  cdp: Session,
  step: DomStep,
  label: string
): Promise<Miss | { miss?: undefined; entry: SnapshotRef }> {
  const { primary, fallback, others } = await collectRoleCandidates(
    cdp,
    step.role || undefined
  );
  let candidates = matchByName(primary, step.name, step.exact);
  if (!candidates.length && fallback.length) {
    candidates = matchByName(fallback, step.name, step.exact);
  }
  candidates = narrowToAction(step, candidates, fallback);
  if (step.nth !== undefined) {
    if (step.nth >= candidates.length) {
      return {
        miss: {
          label,
          details: {
            found: false,
            error: `${candidates.length} elements match role/name; nth=${step.nth} is out of range`,
            candidates: candidates.map(n => ({
              role: n.role,
              name: n.fullName,
              backendDOMNodeId: n.backendDOMNodeId,
            })),
          },
          objectId: null,
        },
      };
    }
    const chosen = candidates[step.nth];
    return { entry: { ...chosen, name: chosen.fullName } };
  }
  if (candidates.length !== 1) {
    const otherRoles = candidates.length
      ? []
      : sameNameOtherRoles(step, others);
    return {
      miss: {
        label,
        details: {
          found: false,
          ambiguous: candidates.length > 1,
          ...(otherRoles.length ? { otherRoles } : {}),
          error: otherRoles.length
            ? `0 elements match role ${step.role} with this name; it exists as ${[...new Set(otherRoles.map(n => n.role))].join(', ')}: use that role or omit role`
            : `${candidates.length} elements match role/name`,
          candidates: candidates.map(n => ({
            role: n.role,
            name: n.fullName,
            backendDOMNodeId: n.backendDOMNodeId,
          })),
        },
        objectId: null,
      },
    };
  }
  return { entry: { ...candidates[0], name: candidates[0].fullName } };
}

/** The entry's live node, or null when it is gone or detached (logged as a stale ref). */
async function liveObject(
  cdp: Session,
  step: DomStep,
  entry: SnapshotRef,
  log: DomContext['log']
): Promise<{ objectId: string } | null> {
  const recovering = `recovering by role=${JSON.stringify(entry.role)} name=${JSON.stringify(entry.name)}`;
  let object: { objectId?: string } | null = null;
  try {
    ({ object } = await cdp.send('DOM.resolveNode', {
      backendNodeId: entry.backendDOMNodeId,
    }));
  } catch {
    // Client-rendered pages replace nodes after the snapshot; recover by role+name.
    log(`[FINDING] STALE_SNAPSHOT_REF ${step.ref}; ${recovering}`);
  }
  const objectId = object?.objectId;
  if (!objectId) return null;
  const connected = await cdp.send('Runtime.callFunctionOn', {
    objectId,
    functionDeclaration: 'function() { return this.isConnected; }',
    returnByValue: true,
  });
  if (connected.exceptionDetails)
    throw new Error(
      connected.exceptionDetails.exception?.description ||
        connected.exceptionDetails.text
    );
  if (connected.result?.value !== false) return { objectId };
  log(
    `[FINDING] STALE_SNAPSHOT_REF ${step.ref}; resolved node is detached; ${recovering}`
  );
  return null;
}

/** The one current node with the stale entry's role, name and frame, or the not-found result. */
async function recoverStaleObject(
  cdp: Session,
  entry: SnapshotRef,
  label: string
): Promise<Miss | { miss?: undefined; object: { objectId: string } }> {
  const { primary, fallback } = await collectRoleCandidates(cdp, entry.role);
  const filterEntry = (pool: RefUnit[]) =>
    pool.filter(
      n =>
        (!entry.role || n.role === entry.role) &&
        n.fullName === (entry.name ?? '') &&
        (!entry.frame || n.frame === entry.frame)
    );
  let candidates = filterEntry(primary);
  if (!candidates.length && fallback.length) candidates = filterEntry(fallback);
  if (candidates.length !== 1)
    return {
      miss: {
        label,
        details: {
          found: false,
          ambiguous: candidates.length > 1,
          staleRef: true,
          error: `Stale ref recovery found ${candidates.length} role/name matches; refresh the snapshot`,
        },
        objectId: null,
      },
    };
  const { object } = await cdp.send('DOM.resolveNode', {
    backendNodeId: candidates[0].backendDOMNodeId,
  });
  if (!object.objectId) {
    return {
      miss: {
        label,
        details: {
          found: false,
          staleRef: true,
          error: 'Stale ref recovery resolved node without objectId',
        },
        objectId: null,
      },
    };
  }
  return { object: { objectId: object.objectId } };
}

async function checkObject(
  cdp: Session,
  step: DomStep,
  objectId: string,
  cfg: DomConfig
) {
  if (!['upload', 'wait'].includes(step.action)) {
    try {
      await cdp.send('DOM.scrollIntoViewIfNeeded', { objectId });
    } catch (error) {
      // Non-rendered targets have no scrollable layout box. Keep their normal
      // actionability result, but do not hide a protocol failure on a live box.
      const visible = await cdp.send('Runtime.callFunctionOn', {
        objectId,
        functionDeclaration: `function() {
          ${ACTIONABILITY_HELPERS_JS}
          return Boolean(this.isConnected && isVisible(this));
        }`,
        returnByValue: true,
      });
      if (visible.exceptionDetails || visible.result?.value !== false)
        throw error;
    }
  }
  return valueOf(
    await cdp.send<StepDetails>('Runtime.callFunctionOn', {
      objectId,
      awaitPromise: true,
      returnByValue: true,
      functionDeclaration: `async function() {
      ${coreBodyJs(cfg.traceEvents)}
      const details = await checkElement(this, ${checkArgs(step, cfg)});
      details.ref = ${JSON.stringify(step.ref)};
      return details;
    }`,
    })
  );
}

// Returns { label, details, objectId }; objectId is the element handle for geometry, files, verify.
export async function locateAndCheck(
  cdp: Session,
  step: DomStep,
  ctx: DomContext
): Promise<LocatedStep> {
  if (!step.cache) return locateTarget(cdp, step, ctx);
  const located = await locateCached(cdp, step, step.cache, ctx);
  return located.details.found && located.objectId
    ? { ...located, remember: await describeElement(cdp, step, located) }
    : located;
}

/** The step's own target: press without target, selector, ref or role + name. */
async function locateTarget(
  cdp: Session,
  step: DomStep,
  { cfg, log }: DomContext
): Promise<LocatedStep> {
  if (
    !step.ref &&
    !step.role &&
    !step.name &&
    !step.selector &&
    step.action === 'press'
  ) {
    const beforeState =
      (
        await cdp
          .send<{ url?: string; focus?: string; mutations?: number }>(
            'Runtime.evaluate',
            {
              expression: PAGE_STATE_JS,
              returnByValue: true,
            }
          )
          .catch(() => null)
      )?.result?.value ?? {};
    if (cfg.mode !== 'trusted') {
      await cdp
        .send('Runtime.evaluate', {
          expression: `(() => {
            const target = document.activeElement || document.body || document.documentElement;
            const parts = ${JSON.stringify(step.key)}.split('+');
            const key = parts.pop();
            const init = {
              key,
              bubbles: true,
              cancelable: true,
              composed: true,
              altKey: parts.includes('Alt'),
              ctrlKey: parts.includes('Control') || parts.includes('Ctrl'),
              metaKey: parts.includes('Meta') || parts.includes('Cmd'),
              shiftKey: parts.includes('Shift'),
            };
            for (const type of ['keydown', 'keyup']) {
              target?.dispatchEvent(new KeyboardEvent(type, init));
            }
          })()`,
          returnByValue: true,
        })
        .catch(() => null);
    }
    return {
      label: `key:${step.key}`,
      details: {
        found: true,
        action: 'press',
        mode: cfg.mode,
        location: beforeState?.url ?? '',
        tag: 'document',
        path: beforeState?.focus ?? 'document',
        role: 'document',
        accessibleNameGuess: beforeState?.focus ?? 'activeElement',
        visible: true,
        disabled: false,
        canOperate: true,
        pending: cfg.mode === 'trusted',
        operation: cfg.mode === 'trusted' ? undefined : 'pressed',
        mutationsBefore: beforeState?.mutations ?? 0,
      },
      objectId: null,
    };
  }
  if (!step.ref && !step.role && !step.name)
    return locateBySelector(cdp, step, cfg);
  return locateByRefOrRole(cdp, step, { cfg, log });
}

async function locateByRefOrRole(
  cdp: Session,
  step: DomStep,
  { cfg, log }: DomContext
): Promise<LocatedStep> {
  const label = step.ref
    ? `ref:${step.ref}`
    : `role:${step.role} name:${step.name}`;
  let entry: SnapshotRef;
  if (step.ref) entry = step.resolved ?? resolveRefEntry(cdp, step.ref);
  else {
    const found = await entryByRoleName(cdp, step, label);
    if (found.miss) return found.miss;
    entry = found.entry;
  }
  const live = await liveObject(cdp, step, entry, log);
  let object = live;
  if (!object) {
    const recovery = await recoverStaleObject(cdp, entry, label);
    if (recovery.miss) return recovery.miss;
    object = recovery.object;
  }
  const details = await checkObject(cdp, step, object.objectId, cfg);
  if (!live) details.recoveredFromStaleRef = true;
  return { label, details, objectId: object.objectId };
}

const pageOrigin = async (cdp: Session) =>
  (
    await cdp
      .send<string>('Runtime.evaluate', {
        expression: 'location.origin',
        returnByValue: true,
      })
      .catch(() => null)
  )?.result?.value ?? '';

/** The element's accessibility role and name; both '' for an element outside the accessibility tree. */
async function axIdentity(cdp: Session, objectId: string | null) {
  // Elements outside the accessibility tree make the protocol call fail: they have no role or name.
  const ax = await cdp
    .send<{
      nodes?: { role?: { value?: string }; name?: { value?: string } }[];
    }>('Accessibility.getPartialAXTree', {
      objectId: objectId ?? undefined,
      fetchRelatives: false,
    })
    .catch(() => null);
  const node = ax?.nodes?.[0];
  return { role: node?.role?.value ?? '', name: node?.name?.value ?? '' };
}

/** The locator facts of the element a cached step used: selector, tag and origin from the page, role and name from its accessibility node. */
async function describeElement(
  cdp: Session,
  step: DomStep,
  { objectId }: LocatedStep
): Promise<RememberedLocator | undefined> {
  const described = await cdp.send<Pick<RememberedLocator, 'selector' | 'tag'>>(
    'Runtime.callFunctionOn',
    {
      objectId: objectId ?? undefined,
      functionDeclaration: DESCRIBE_ELEMENT_FN,
      returnByValue: true,
    }
  );
  const page = described.result?.value;
  if (!page) return undefined;
  const { role, name: axName } = await axIdentity(cdp, objectId);
  let name = axName;
  // A typed value that became the accessible name is page content: never remember it.
  if (step.value && name.includes(step.value)) name = '';
  return { ...page, origin: await pageOrigin(cdp), role, name };
}

const cacheMiss = (label: string, error: string): LocatedStep => ({
  label,
  details: { found: false, cacheMissing: true, error },
  objectId: null,
});

/** True when the element has the remembered tag and accessibility role (its name may differ). */
async function sameKind(cdp: Session, objectId: string, entry: CacheEntry) {
  const tag = await cdp.send<string>('Runtime.callFunctionOn', {
    objectId,
    functionDeclaration: 'function() { return this.localName; }',
    returnByValue: true,
  });
  if (tag.result?.value !== entry.tag) return false;
  return (await axIdentity(cdp, objectId)).role === entry.role;
}

/** The remembered selector when it matches exactly one element of the remembered tag and role. */
async function healBySelector(
  cdp: Session,
  step: DomStep,
  entry: CacheEntry,
  cfg: DomConfig
): Promise<LocatedStep | null> {
  if (!entry.selector) return null;
  const probe = { ...step, ref: '', role: '', name: '', nth: undefined };
  const { objectId } = await selectorObject(
    cdp,
    { ...probe, selector: entry.selector },
    true
  );
  if (!objectId) return null;
  // The selector may now name another control (a renamed id, a reordered path): only the remembered kind of element counts.
  const same = await sameKind(cdp, objectId, entry);
  const details = same
    ? await checkObject(cdp, step, objectId, cfg).catch(
        async (error: unknown) => {
          await releaseObject(cdp, objectId);
          throw error;
        }
      )
    : null;
  if (!details) {
    await releaseObject(cdp, objectId);
    return null;
  }
  details.selector = entry.selector;
  return { label: `selector:${entry.selector}`, details, objectId };
}

/** The remembered role + name when exactly one element has both. */
async function healByRoleName(
  cdp: Session,
  step: DomStep,
  entry: CacheEntry,
  ctx: DomContext
): Promise<LocatedStep | null> {
  if (!entry.role || !entry.name) return null;
  const located = await locateByRefOrRole(
    cdp,
    {
      ...step,
      ref: '',
      selector: '',
      role: entry.role,
      name: entry.name,
      exact: true,
      nth: undefined,
    },
    ctx
  );
  return located.details.found ? located : null;
}

/**
 * The step's own target first; when it matches nothing (or the step has none), the remembered selector,
 * then the remembered role + name. A remembered candidate counts only when it resolves to one element.
 */
async function locateCached(
  cdp: Session,
  step: DomStep,
  cache: string,
  ctx: DomContext
): Promise<LocatedStep> {
  const targeted = Boolean(step.ref || step.role || step.name || step.selector);
  const own = targeted ? await locateTarget(cdp, step, ctx) : null;
  if (own && (own.details.found || own.details.ambiguous)) return own;
  const origin = await pageOrigin(cdp);
  const entry = origin
    ? readCacheEntry(actionCachePath(), origin, cache, message =>
        ctx.log(`[WARN] ${message}`)
      )
    : null;
  if (!entry)
    return (
      own ??
      cacheMiss(
        `cache:${cache}`,
        `No remembered element for cache "${cache}" on ${origin || 'this page'}: give a target (role+name, selector or ref) once to record it`
      )
    );
  for (const [via, heal] of [
    ['selector', () => healBySelector(cdp, step, entry, ctx.cfg)],
    ['role+name', () => healByRoleName(cdp, step, entry, ctx)],
  ] as const) {
    const healed = await heal();
    if (!healed) continue;
    if (own) {
      await releaseObject(cdp, own.objectId);
      healed.details.healed = { cache, via };
    }
    return healed;
  }
  return (
    own ??
    cacheMiss(
      `cache:${cache}`,
      `Remembered element for cache "${cache}" on ${origin} matches no single element (tried selector and role+name): give a target to record it again`
    )
  );
}

function readyToReport(step: DomStep, d: StepDetails) {
  // A name held by another role will not change role by waiting.
  if (
    step.action === 'inspect' ||
    d.ambiguous ||
    d.staleRef ||
    d.otherRoles ||
    d.cacheMissing
  )
    return true;
  if (step.action === 'wait')
    return Boolean(d.found && d.visible && d.waitTextMatches);
  return Boolean(
    d.acted ||
    d.pending ||
    (d.found && d.operation !== 'blocked-by-actionability')
  );
}

/** Fast-fail probe for unmounted virtualized rows or closed `<dialog>` containers on idle pages. */
export async function probeUnmountedWaitReason(
  cdp: Pick<Session, 'send'>,
  query: { selector?: string; texts?: readonly string[] }
): Promise<{ bodyLen: number; reason: string | null } | null> {
  const res = await cdp
    .send<{ bodyLen: number; reason: string | null }>('Runtime.evaluate', {
      returnByValue: true,
      expression: `(() => {
        const q = ${JSON.stringify(query)};
        if (document.readyState !== 'complete') return { bodyLen: -1, reason: null };
        const bodyLen = (document.body?.innerText || '').length;
        const closed = [...document.querySelectorAll('dialog:not([open]), [role="dialog"][aria-hidden="true"]')];
        const inClosed = closed.some(d =>
          (q.selector && (d.matches?.(q.selector) || Boolean(d.querySelector?.(q.selector)))) ||
          (Array.isArray(q.texts) && q.texts.some(t => t && (d.textContent || '').includes(t)))
        );
        if (inClosed) return { bodyLen, reason: 'target is inside a closed <dialog> — open the dialog trigger before waiting' };
        const grids = [...document.querySelectorAll('[role="grid"], [role="treegrid"], [aria-rowcount], [data-virtualized], .ReactVirtualized__Grid')];
        const virtualized = grids.some(g => {
          const total = Number(g.getAttribute('aria-rowcount') || '0');
          const mounted = g.querySelectorAll('[role="row"], tr').length;
          return (total > 0 && total > mounted) || g.scrollHeight > g.clientHeight + 32;
        });
        if (virtualized) return { bodyLen, reason: 'virtualized grid mounts only visible rows — scroll the container before waiting on off-screen content' };
        return { bodyLen, reason: null };
      })()`,
    })
    .catch(() => null);
  return res?.result?.value ?? null;
}

/** Re-checks the target until it can be reported or acted on, or the wait deadline passes. */
export async function locateWhenReady(
  cdp: Session,
  step: DomStep,
  ctx: DomContext
): Promise<LocatedStep> {
  const start = Date.now();
  const endsAt = waitEndsAt(ctx.cfg, start);
  let result: LocatedStep | undefined;
  let lastProgress = -Infinity;
  let prevBodyLen: number | undefined;
  do {
    try {
      const next = await locateAndCheck(cdp, step, ctx);
      if (result?.objectId && result.objectId !== next.objectId)
        await releaseObject(cdp, result.objectId);
      result = next;
    } catch (error) {
      await releaseObject(cdp, result?.objectId ?? null);
      throw result ? observedDomFailure(error, result) : error;
    }
    const d = result.details;
    if (readyToReport(step, d)) return result;
    if (
      step.action === 'wait' &&
      endsAt - start > 1500 &&
      Date.now() - start >= 1050
    ) {
      const probe = await probeUnmountedWaitReason(cdp, {
        selector: step.selector,
        texts: step.value ? [step.value] : undefined,
      });
      if (probe && probe.bodyLen >= 0) {
        if (prevBodyLen === probe.bodyLen && probe.reason) {
          d.error = probe.reason;
          return result;
        }
        prevBodyLen = probe.bodyLen;
      }
    }
    if (Date.now() - start - lastProgress >= 1000) {
      lastProgress = Date.now() - start;
      ctx.log(
        `[PROGRESS] waiting target=${JSON.stringify(result.label)} elapsedMs=${lastProgress} found=${Boolean(d.found)} visible=${Boolean(d.visible)} disabled=${Boolean(d.disabled)}`
      );
    }
    await sleep(150);
  } while (Date.now() < endsAt);
  return result;
}
