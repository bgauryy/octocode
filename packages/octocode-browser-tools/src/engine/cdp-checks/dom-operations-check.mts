import { scrubTyped, typedValues } from './plan-redact.mjs';
import { writeFileSync } from 'fs';
import { join } from 'path';
import { waitForPageReady } from '../dom-actionability.mjs';
import { collectRefs } from '../ax-snapshot.mjs';
import { readDomConfig, readSteps } from './dom-config.mjs';
import { runStep, waitForText } from './dom-act.mjs';
import { actionabilityReason } from './dom-failure.mjs';
import { locateWhenReady, resolveRefEntry } from './dom-locate.mjs';
import { scopedSession } from './plan-scopes.mjs';
import { recordNewRefs } from './dom-ref-diff.mjs';
import { actionCachePath, writeCacheEntry } from '../action-cache.mjs';
import { errorMessage } from '../error-message.mjs';
import type { Session } from '../cdp-connection.mjs';
import type { RunnerSession } from '../cdp-runner-session.mjs';
import type { DisposableScope, PlanScope } from './plan-types.mjs';
import type {
  DialogAnswer,
  DomContext,
  DomEffects,
  DomOptions,
  DomStep,
  LocatedStep,
  RefUnit,
  RememberedLocator,
  SnapshotRef,
  StepPreview,
  StepDetails,
} from './dom-types.mjs';

/** The runner's session: it may bring a page to the front and record a resource. */
type OperationSession = Session &
  Partial<Pick<RunnerSession, 'foreground' | 'upsertResourceMap'>>;
type NavigatedFrame = { parentId?: string; url: string };
// Page.javascriptDialogOpening; the protocol sends message as a string.
type DialogEvent = { type: string; message: string };
type TargetCreated = {
  targetInfo: {
    targetId: string;
    type: string;
    url: string;
    openerId?: string;
  };
};
/** A flattened session on an isolated iframe target a step's ref lives in. */
type FrameScope = { scope: DisposableScope; sessionId: string };

/** The form around a control: up to 20 named fields, secrets masked. */
const FORM_FIELDS_FN = `function() {
  const form = this.form || this.closest('form');
  if (!form) return [];
  const label = el => ((el.labels && el.labels[0] && el.labels[0].innerText) || el.getAttribute('aria-label') || el.getAttribute('placeholder') || '').trim().slice(0, 100);
  const skip = ['button', 'submit', 'reset', 'image', 'fieldset', 'object', 'output'];
  return [...form.elements]
    .filter(el => (el.name || el.id) && !skip.includes(el.type || el.localName))
    .slice(0, 20)
    .map(el => {
      const name = el.name || el.id;
      const type = el.type || el.localName;
      const secret = type === 'password' || /pass|secret|token|cvv|cvc/i.test(name);
      const value = type === 'checkbox' || type === 'radio' ? String(el.checked) : String(el.value ?? '');
      return { name, label: label(el), type, value: secret ? '[REDACTED]' : value.slice(0, 200) };
    });
}`;

const AUTH_WORDS =
  /\b(log[\s-]?in|sign[\s-]?in|sso|oauth|mfa|2fa|verify|challenge|captcha)\b/i;

/** True when the page shows a login, MFA or CAPTCHA challenge. */
const AUTH_BLOCKER_JS = `(() => {
  const found = document.querySelector('input[type="password"], input[autocomplete="one-time-code"], iframe[src*="turnstile"], iframe[src*="recaptcha"], iframe[src*="hcaptcha"], iframe[src*="challenges.cloudflare"], .g-recaptcha, .h-captcha, .cf-turnstile');
  const words = ${AUTH_WORDS.toString()};
  return Boolean(found) || words.test(location.pathname + location.search) || words.test(document.title);
})()`;
const AUTH_FINDING =
  'AUTH_HANDOFF_REQUIRED: login, MFA, or CAPTCHA challenge detected on current page';
// A step aimed at the login form itself is not blocked by it.
const AUTH_TARGET =
  /pass|log.?in|sign.?in|otp|code|user|e-?mail|captcha|verify/i;
type StepRow = {
  step: DomStep;
  label?: string;
  details?: StepDetails;
  objectId?: string | null;
  found?: boolean;
  ms?: number | null;
  postActionWait?: { text: string; found: boolean; ms: number };
};

const REASONS: Record<string, (details: StepDetails, step: DomStep) => string> =
  {
    'blocked-by-actionability': d => `DOM_BLOCKED ${actionabilityReason(d)}`,
    'not-fillable': d =>
      `DOM_NOT_FILLABLE ${d.role} is not an editable field; pick a textbox/searchbox/contenteditable ref`,
    'not-checkable': d =>
      `DOM_NOT_CHECKABLE ${d.role} is not a checkbox/radio/switch`,
    'not-selectable': d =>
      `DOM_NOT_SELECTABLE ${d.role} is not a native <select>; click the custom combobox, then click its option ref`,
    'option-not-found': (d, s) =>
      `DOM_OPTION_NOT_FOUND ${JSON.stringify(s.value)}; options: ${JSON.stringify(d.options ?? [])}`,
    'not-focused': () =>
      'DOM_NOT_FOCUSED target did not acquire focus (nonfocusable control or focus trap); inspect the active element before another action',
    'not-file-input': d =>
      `DOM_NOT_FILE_INPUT ${d.role} is neither <input type=file> nor a button that opened a file chooser when clicked`,
    'no-files': () =>
      'DOM_NO_FILES upload needs DOM_VALUE=/abs/path[|/abs/path2]',
  };

const STEP_FAILED = 'DOM action or wait failed; action will not be repeated';

/**
 * One line for a failed DOM step that names its target and why: not found within the time the
 * step looked, the locate or action error, or the refusal (blocked, wrong control kind). A wait
 * row has no target label; its error already names what it waited for.
 */
export function domStepError(
  row: Pick<StepRow, 'step' | 'label' | 'details'> | undefined,
  elapsedMs: number
) {
  const details = row?.details;
  if (!row?.label || !details) return details?.error || STEP_FAILED;
  const target = `DOM target ${JSON.stringify(row.label)}`;
  if (!details.found && !details.ambiguous)
    return `${target} not found within ${elapsedMs}ms${details.error ? `: ${details.error}` : '; action will not be repeated'}`;
  const refusal = details.operation ? REASONS[details.operation] : undefined;
  const cause =
    details.error ||
    (refusal
      ? `${refusal(details, row.step)}${details.operation === 'blocked-by-actionability' ? '. Inspect the blocker and refresh the target before retrying.' : ''}`
      : STEP_FAILED);
  return `${target}: ${cause}`;
}

// Env (one step):
//   DOM_REF | DOM_SELECTOR  target (snapshot ref, or CSS; default first control)
//   DOM_ACTION    inspect | click | dblclick | rightclick | fill | type | press | hover | select | check | uncheck |
//                 focus | scroll | upload | drag | wait
//   DOM_VALUE     fill/type text, select option, scroll deltaY, upload paths ('|'-separated), wait text
//   DOM_KEY       press: Enter, Tab, Escape, ArrowDown, a, Control+A, Shift+Tab…
//   DOM_TO_REF | DOM_TO_SELECTOR  drag destination
// Env (batch): DOM_STEPS='[{"ref":"e1","action":"fill","value":"a"},{"ref":"e4","action":"click"}]'
//   (step keys: ref, selector, action, value, key, toRef, toSelector); stops at the first failed step.
// Shared:
//   DOM_WAIT_TEXT text that must appear after the step(s) ('|' = any of); DOM_WAIT_MS (8000)
//   DOM_INPUT     trusted (default: real CDP mouse/keyboard, isTrusted=true) | js (DOM calls)
//   DOM_SETTLE_MS wait before verifying (default 500)
//   DOM_DIALOG    dismiss (default) | accept, for alert/confirm/prompt opened by the action
//   DOM_DIFF=0    skip the after-action [NEW] ref diff
/** What a missed wait waited for: its target (ref, selector, role and name) and text. */
function waitTargetLabel(step: DomStep, waitText: string) {
  const text = step.value || waitText;
  const target = step.waitTarget
    ? [
        step.ref && `ref ${step.ref}`,
        step.selector && `selector ${JSON.stringify(step.selector)}`,
        (step.role || step.name) &&
          `role ${JSON.stringify(step.role)} name ${JSON.stringify(step.name)}`,
      ]
    : [];
  return [...target, text && `text ${JSON.stringify(text)}`]
    .filter(Boolean)
    .join(', ');
}

export function createDomOperations(options: DomOptions = {}) {
  const cfg = readDomConfig(options);
  const MODE = cfg.mode;
  const WAIT_TEXT = cfg.waitText;
  const DIFF = cfg.diff;
  // The last step's effect may arrive after the action settles: a no-effect verdict waits for the post-action text, and a caller-awaited condition (selector, URL) replaces it.
  let deferredNoEffect: string | undefined;
  const STEPS = readSteps(options, WAIT_TEXT);
  // Typed text must not reach any line this check prints (logs are persisted as captures).
  const secrets = typedValues(STEPS);
  const emit = (line: string) => console.log(scrubTyped(line, secrets));
  const ctx: DomContext = { cfg, log: line => emit(line) };

  // Prints one step; returns false when the batch should stop.
  function reportStep(
    step: DomStep,
    label: string,
    details: StepDetails,
    effects: DomEffects,
    prefix: string
  ) {
    if (!details.found) {
      emit(
        `[FINDING] ${prefix}DOM target not found target=${JSON.stringify(label)}${details.error ? ` error=${JSON.stringify(details.error)}` : ''}`
      );
      return false;
    }
    if (effects.dialog?.error) {
      details.effects = { ...effects };
      details.error = `JS_DIALOG_FAILED ${effects.dialog.type}: ${effects.dialog.error}; inspect the dialog before retrying`;
      details.outcomeUncertain = true;
      emit(`[FINDING] ${prefix}${details.error}`);
      return false;
    }
    if (details.acted) {
      const how =
        MODE === 'trusted' &&
        !['select', 'focus', 'upload'].includes(step.action)
          ? 'trusted input'
          : 'DOM';
      const valuePart = ['fill', 'type'].includes(step.action)
        ? ` value=[redacted ${(step.value ?? '').length} chars]`
        : ['select', 'upload'].includes(step.action)
          ? ` value=${JSON.stringify(step.value)}`
          : step.action === 'press'
            ? ` key=${JSON.stringify(step.key)}`
            : step.action === 'drag'
              ? ` to=${JSON.stringify(step.toRef || step.toSelector)} (${details.dragKind ?? 'pointer'})`
              : '';
      emit(
        `[ACTION] ${prefix}${details.operation} ${JSON.stringify(details.accessibleNameGuess)} (${details.role}) via ${how}${valuePart}`
      );
      emit(
        `[CODE] ${prefix}locator=${JSON.stringify(details.path)} action=${step.action}${valuePart}`
      );
      const a = details.after ?? {};
      const mutations = Math.max(
        0,
        (a.mutations ?? 0) - (details.mutationsBefore ?? 0)
      );
      const parts: string[] = [];
      if (details.verified !== undefined)
        parts.push(details.verified ? 'ok' : 'MISMATCH');
      if (effects.navigatedTo) parts.push(`navigated=${effects.navigatedTo}`);
      else if (a.url && a.url !== details.location) parts.push(`url=${a.url}`);
      if (!effects.navigatedTo) parts.push(`mutations=${mutations}`);
      if (a.state && Object.keys(a.state).length)
        parts.push(`state=${JSON.stringify(a.state)}`);
      if (step.action === 'scroll') parts.push(`scrollY=${a.scrollY}`);
      if (a.focus) parts.push(`focus=${a.focus}`);
      if (details.reaimed) parts.push('reaimed (target moved during approach)');
      if (a.dialogs) parts.push(`dialogs=${a.dialogs}`);
      if (effects.popup) parts.push(`popup=${effects.popup.url}`);
      if (a.connected === false && !effects.navigatedTo)
        parts.push('target-removed');
      emit(`[VERIFY] ${prefix}${parts.join(' ')}`);
      if (a.events)
        emit(
          `[METRIC] ${prefix}USER_EVENTS count=${a.events.length} trusted=${a.events.filter((e: { trusted?: boolean }) => e.trusted).length}`
        );
      if (effects.dialog)
        emit(
          `[FINDING] ${prefix}JS_DIALOG ${effects.dialog.type} ${JSON.stringify(effects.dialog.message)} ${effects.dialog.accepted ? 'accepted' : 'dismissed (DOM_DIALOG=accept to accept)'}`
        );
      if (details.verified === false) {
        const finding = `VERIFY_MISMATCH expected=${JSON.stringify(details.expected)} — inspect the actual and expected state before deciding whether another action is needed`;
        details.error = finding;
        emit(`[FINDING] ${prefix}${finding}`);
      }
      const noEffect =
        !effects.navigatedTo &&
        !effects.popup &&
        !effects.dialog &&
        mutations === 0 &&
        a.url === details.location;
      details.noEffect = noEffect;
      const last = step === STEPS.at(-1);
      if (
        noEffect &&
        !(last && options.afterAwaited) &&
        ['click', 'dblclick', 'rightclick', 'press', 'drag'].includes(
          step.action
        )
      ) {
        const finding =
          'NO_VISIBLE_EFFECT nothing changed in the DOM or URL; the target may need another action, or the handler is async (set after.text to wait for the result, or raise timeoutMs)';
        if (last && WAIT_TEXT) deferredNoEffect = `${prefix}${finding}`;
        else {
          details.error = finding;
          emit(`[FINDING] ${prefix}${finding}`);
        }
      }
      return details.verified !== false;
    }
    emit(
      `[METRIC] ${prefix}DOM target=${JSON.stringify(label)} found=true visible=${details.visible} disabled=${details.disabled} stable=${details.stable} covered=${details.covered} canOperate=${details.canOperate}`
    );
    emit(
      `[METRIC] ${prefix}DOM role=${JSON.stringify(details.role)} name=${JSON.stringify(details.accessibleNameGuess)} bbox=${JSON.stringify(details.bbox)}${details.before && Object.keys(details.before).length ? ` state=${JSON.stringify(details.before)}` : ''}`
    );
    if (details.coveredBy)
      emit(`[FINDING] ${prefix}DOM element is covered by ${details.coveredBy}`);
    if (details.operation?.startsWith('already-')) {
      emit(
        `[ACTION] ${prefix}${details.operation} ${JSON.stringify(details.accessibleNameGuess)} (no change needed)`
      );
      return true;
    }
    const reason = details.operation ? REASONS[details.operation] : undefined;
    if (reason) emit(`[FINDING] ${prefix}${reason(details, step)}`);
    return step.action === 'inspect';
  }

  // After a step that acted: say how a cached step was found again, and remember the element it used.
  function rememberStep(
    step: DomStep,
    details: StepDetails,
    remember: RememberedLocator | undefined,
    prefix: string
  ) {
    if (!step.cache) return;
    if (details.healed)
      emit(
        `[HEALED] ${prefix}cache=${details.healed.cache} via=${details.healed.via}`
      );
    const done = details.acted || details.operation?.startsWith('already-');
    if (!done || !remember?.origin || remember.origin === 'null') return;
    const { origin, ...locator } = remember;
    try {
      writeCacheEntry(
        actionCachePath(),
        origin,
        step.cache,
        locator,
        undefined,
        undefined,
        message => emit(`[WARN] ${prefix}${message}`)
      );
    } catch (error) {
      emit(
        `[FINDING] ${prefix}ACTION_CACHE_WRITE_FAILED ${errorMessage(error)}`
      );
    }
  }

  const currentRefs = async (cdp: Session): Promise<RefUnit[]> =>
    (await collectRefs(cdp, {}).catch(() => ({ useful: [] }))).useful;

  function reportNewRefs(cdp: Session, before: RefUnit[], after: RefUnit[]) {
    const diff = recordNewRefs(cdp, before, after);
    if (!diff) return 0;
    emit(`[DIFF] new=${diff.added} gone=${diff.gone}`);
    for (const line of diff.lines.slice(0, 20)) emit(line);
    if (diff.lines.length > 20)
      emit(`[NEW] … ${diff.lines.length - 20} more (run page-snapshot)`);
    return diff.added;
  }

  /** Flags a missed target on a page that shows a login, MFA or CAPTCHA challenge. */
  async function flagAuthBlocker(
    cdp: OperationSession,
    step: DomStep,
    details: StepDetails,
    prefix: string
  ) {
    if (AUTH_TARGET.test([step.role, step.name, step.selector].join(' ')))
      return;
    const blocked = await cdp
      .send<boolean>('Runtime.evaluate', {
        expression: AUTH_BLOCKER_JS,
        returnByValue: true,
      })
      .catch(() => null);
    const isAuthPage =
      blocked?.result?.value === true ||
      (blocked === null &&
        AUTH_WORDS.test(
          `${cdp.targetInfo?.url ?? ''} ${cdp.targetInfo?.title ?? ''}`
        ));
    if (!isAuthPage) return;
    details.authHandoffRequired = true;
    details.error = [details.error, AUTH_FINDING].filter(Boolean).join('; ');
    emit(`[FINDING] ${prefix}${AUTH_FINDING}`);
  }

  /** What an act step would target and the form around it; nothing is dispatched. */
  async function previewStep(
    session: OperationSession,
    step: DomStep
  ): Promise<LocatedStep> {
    const located = await locateWhenReady(
      session,
      { ...step, action: 'inspect' },
      ctx
    );
    const { details, objectId } = located;
    if (!details.found) return located;
    if (!details.visible || details.disabled || details.covered) {
      details.operation = 'blocked-by-actionability';
      details.canOperate = false;
      return located;
    }
    const fields = objectId
      ? await session
          .send<StepPreview['formFields']>('Runtime.callFunctionOn', {
            objectId,
            functionDeclaration: FORM_FIELDS_FN,
            returnByValue: true,
          })
          .catch(() => null)
      : null;
    details.preview = {
      action: step.action,
      ...(details.tag ? { tag: details.tag } : {}),
      ...(details.role ? { role: details.role } : {}),
      ...(details.accessibleNameGuess
        ? { name: details.accessibleNameGuess }
        : {}),
      ...(typeof details.text === 'string' ? { text: details.text } : {}),
      bounds: details.bbox ?? null,
      formFields: fields?.result?.value ?? [],
    };
    details.operation = 'previewed';
    details.done = 'previewed';
    return located;
  }

  async function run(cdp: OperationSession) {
    const release: (() => Promise<void> | void)[] = [];
    try {
      return await runSteps(cdp, release);
    } finally {
      for (const free of release.reverse()) await free();
    }
  }

  async function runSteps(
    cdp: OperationSession,
    release: (() => Promise<void> | void)[]
  ) {
    deferredNoEffect = undefined;
    await cdp.send('Runtime.enable');
    await cdp.send('DOM.enable');
    await cdp.send('Accessibility.enable');
    await cdp.send('Page.enable');

    if (STEPS.some(step => !['inspect', 'wait'].includes(step.action)))
      await (cdp.foreground ? cdp.foreground() : cdp.send('Page.bringToFront'));
    const ready = await waitForPageReady(cdp);
    if (!ready)
      emit(
        "[FINDING] PAGE_NOT_FULLY_LOADED document did not reach an interactive state — a not-found/blocked result below may reflect a page that hasn't rendered yet, not a real absence"
      );

    // Effects the action may cause outside the element.
    const effects: DomEffects = {
      navigatedTo: null,
      dialog: null,
      popup: null,
    };
    let navigatedAny = false;
    const onNav = ({ frame }: { frame: NavigatedFrame }) => {
      if (!frame.parentId) {
        effects.navigatedTo = frame.url;
        navigatedAny = true;
      }
    };
    const dialogResponses = new Set<Promise<void>>();
    // The running step's own policy wins over the run-wide one.
    let answer: DialogAnswer = cfg.dialog;
    const onDialog = ({ type, message }: DialogEvent) => {
      const { accept, promptText } = answer;
      const dialog: NonNullable<DomEffects['dialog']> = {
        type,
        message,
        accepted: null,
        ...(promptText !== undefined ? { promptText } : {}),
      };
      effects.dialog = dialog;
      const response = cdp
        .send('Page.handleJavaScriptDialog', {
          accept,
          ...(promptText !== undefined ? { promptText } : {}),
        })
        .then(() => {
          dialog.accepted = accept;
        })
        .catch(error => {
          dialog.error = errorMessage(error);
        });
      dialogResponses.add(response);
      void response.finally(() => dialogResponses.delete(response));
    };
    let popupAnnounced = false;
    const announcePopup = (targetId: string, url: string) => {
      effects.popup = { url, targetId };
      if (popupAnnounced) return;
      popupAnnounced = true;
      emit(`[WARNING] POPUP_OPENED targetId=${targetId} url=${url}`);
    };
    const onPopup = ({ url }: { url: string }) => {
      effects.popup = { ...effects.popup, url };
    };
    // A window the page opened: its target id lets a later step attach to it.
    const onTargetCreated = ({ targetInfo }: TargetCreated) => {
      if (
        targetInfo.type === 'page' &&
        targetInfo.openerId === cdp.targetInfo?.id
      )
        announcePopup(
          targetInfo.targetId,
          targetInfo.url || effects.popup?.url || ''
        );
    };
    cdp.on('Page.frameNavigated', onNav);
    cdp.on('Page.javascriptDialogOpening', onDialog);
    cdp.on('Page.windowOpen', onPopup);
    cdp.on('Target.targetCreated', onTargetCreated);
    const frameScopes = new Map<string, FrameScope>();
    release.push(async () => {
      cdp.off('Page.frameNavigated', onNav);
      cdp.off('Page.javascriptDialogOpening', onDialog);
      cdp.off('Page.windowOpen', onPopup);
      cdp.off('Target.targetCreated', onTargetCreated);
      for (const { scope, sessionId } of frameScopes.values()) {
        scope.dispose();
        await cdp
          .send('Target.detachFromTarget', { sessionId })
          .catch(() => {});
      }
    });
    if (STEPS.some(s => !['inspect', 'wait'].includes(s.action)))
      await cdp
        .send('Target.setDiscoverTargets', { discover: true })
        .catch(() => {});

    /** The session a step runs in: an isolated iframe's own session when its ref lives there. */
    async function stepSession(step: DomStep) {
      const own: { session: OperationSession; step: DomStep } = {
        session: cdp,
        step,
      };
      if (!step.ref) return own;
      let entry: SnapshotRef;
      try {
        entry = resolveRefEntry(cdp, step.ref);
      } catch {
        return own; // the locator reports the unknown ref
      }
      const frameId = entry.frameTargetId;
      if (!frameId || frameId === cdp.targetInfo?.id) return own;
      let held = frameScopes.get(frameId);
      if (!held) {
        const { sessionId } = await cdp.send('Target.attachToTarget', {
          targetId: frameId,
          flatten: true,
        });
        const scope = scopedSession(
          cdp as PlanScope,
          { targetId: frameId, type: 'iframe' },
          sessionId
        );
        held = { scope, sessionId };
        frameScopes.set(frameId, held);
        for (const method of [
          'Runtime.enable',
          'DOM.enable',
          'Accessibility.enable',
          'Page.enable',
        ])
          await scope.send(method).catch(() => {});
      }
      return {
        session: held.scope as OperationSession,
        step: { ...step, resolved: { ...entry, frame: undefined } },
      };
    }

    /** The target id of a window the step opened, when its event had no id yet. */
    async function settlePopup(known: Set<string>) {
      if (!effects.popup || effects.popup.targetId) return;
      for (let tries = 0; tries < 10 && !effects.popup.targetId; tries++) {
        const listed = await cdp
          .send<{
            targetInfos: {
              targetId: string;
              type: string;
              url: string;
              openerId?: string;
            }[];
          }>('Target.getTargets')
          .catch(() => null);
        const opened = listed?.targetInfos?.find(
          t =>
            t.type === 'page' &&
            t.openerId === cdp.targetInfo?.id &&
            !known.has(t.targetId)
        );
        if (opened)
          announcePopup(opened.targetId, opened.url || effects.popup.url);
        else await new Promise(r => setTimeout(r, 100));
      }
    }
    const knownPages = async () => {
      const listed = await cdp
        .send<{ targetInfos?: { targetId: string }[] }>('Target.getTargets')
        .catch(() => null);
      return new Set((listed?.targetInfos ?? []).map(t => t.targetId));
    };

    const mutating = STEPS.some(s => !['inspect', 'wait'].includes(s.action));
    const before = DIFF && mutating ? await currentRefs(cdp) : null;
    const results: StepRow[] = [];
    let ok = true;
    for (const step of STEPS) {
      const prefix = STEPS.length > 1 ? `#${step.index} ` : '';
      Object.assign(effects, { navigatedTo: null, dialog: null, popup: null });
      answer = step.dialog ?? cfg.dialog;
      popupAnnounced = false;
      if (step.action === 'wait') {
        // The time this wait took, stated as is: it ends at the caller's deadline when that comes
        // before waitMs, or early when the page shows why the target cannot appear.
        const began = Date.now();
        const scoped = step.waitTarget ? await stepSession(step) : null;
        const waited = scoped
          ? await locateWhenReady(scoped.session, scoped.step, ctx)
          : null;
        const { hit, reason } = waited
          ? {
              hit:
                waited.details.found &&
                waited.details.visible &&
                waited.details.waitTextMatches &&
                !waited.details.ambiguous
                  ? waited.label
                  : null,
              reason: waited.details.error ?? null,
            }
          : await waitForText(cdp, step.value || WAIT_TEXT, ctx);
        const ms = Date.now() - began;
        const timeout = `WAIT_TIMEOUT none of ${waitTargetLabel(step, WAIT_TEXT)} appeared within ${ms}ms${reason ? ` (${reason})` : ''}`;
        emit(
          hit
            ? `[WAIT] ${prefix}found ${JSON.stringify(hit)} after ${ms}ms`
            : `[FINDING] ${prefix}${timeout}`
        );
        const missed: StepDetails = { error: timeout };
        if (!hit && step.waitTarget)
          await flagAuthBlocker(cdp, step, missed, prefix);
        results.push({
          step,
          found: Boolean(hit),
          ms,
          ...(hit ? {} : { details: missed }),
        });
        if (!hit) {
          ok = false;
          break;
        }
        continue;
      }
      const scoped = await stepSession(step);
      if (step.preview) {
        const previewed = await previewStep(scoped.session, scoped.step);
        results.push({ step, ...previewed });
        const { preview } = previewed.details;
        if (!preview) {
          if (!previewed.details.found)
            await flagAuthBlocker(cdp, step, previewed.details, prefix);
          reportStep(step, previewed.label, previewed.details, effects, prefix);
          ok = false;
          break;
        }
        emit(
          `[PREVIEW] ${prefix}${step.action} ${JSON.stringify(preview.name ?? '')} (${preview.role ?? preview.tag}) not dispatched fields=${preview.formFields.length}`
        );
        continue;
      }
      const pagesBefore = await knownPages();
      const { label, details, objectId, remember } = await runStep(
        scoped.session,
        scoped.step,
        effects,
        ctx
      );
      while (dialogResponses.size) await Promise.all(dialogResponses);
      await settlePopup(pagesBefore);
      if (details.effects && effects.popup)
        details.effects = { ...details.effects, popup: effects.popup };
      if (!details.found && !details.ambiguous)
        await flagAuthBlocker(cdp, step, details, prefix);
      results.push({ step, label, details, objectId });
      if (!reportStep(step, label, details, effects, prefix)) {
        ok = false;
        break;
      }
      rememberStep(step, details, remember, prefix);
    }
    if (ok && WAIT_TEXT && STEPS[STEPS.length - 1].action !== 'wait') {
      const { hit, ms, reason } = await waitForText(
        cdp,
        WAIT_TEXT,
        ctx,
        results.at(-1)?.objectId
      );
      const timeout = `WAIT_TIMEOUT none of ${JSON.stringify(WAIT_TEXT)} appeared within ${ms}ms${reason ? ` (${reason})` : ''}`;
      emit(
        hit
          ? `[WAIT] found ${JSON.stringify(hit)} after ${ms}ms`
          : `[FINDING] ${timeout}`
      );
      const last = results.at(-1);
      // The text never came, so the inert click is the likely cause: report it before the timeout.
      // Assigned inside the step callback, which control-flow analysis cannot see.
      const noEffect = deferredNoEffect as string | undefined;
      if (!hit && noEffect) {
        emit(`[FINDING] ${noEffect}`);
        if (last?.details) last.details.error = noEffect.replace(/^#\d+ /, '');
      }
      if (!hit && last?.details)
        last.details.error = [last.details.error, timeout]
          .filter(Boolean)
          .join('; ');
      if (last?.details)
        last.details.postActionWait = {
          text: WAIT_TEXT,
          found: Boolean(hit),
          ms,
        };
      else if (last)
        last.postActionWait = { text: WAIT_TEXT, found: Boolean(hit), ms };
      if (!hit) ok = false;
    }
    const added =
      before && !navigatedAny
        ? reportNewRefs(cdp, before, await currentRefs(cdp))
        : 0;
    const lastRow = results.at(-1);
    const lastHover = lastRow?.step.action === 'hover' ? lastRow.details : null;
    if (lastHover?.noEffect && !added)
      emit(
        '[FINDING] NO_VISIBLE_EFFECT hover changed nothing and revealed no refs; the menu may open on click'
      );
    if (before && navigatedAny)
      emit('[NEXT] page navigated: run page-snapshot for fresh refs');
    if (STEPS.length > 1)
      emit(
        `[METRIC] STEPS done=${results.filter(r => r.found || r.details?.acted || r.step.action === 'inspect').length}/${STEPS.length}${ok ? '' : ' stopped'}`
      );

    const artifactPath = join(
      cdp.outputDir,
      options.artifactName || 'dom-check.json'
    );
    const artifact =
      STEPS.length === 1
        ? (results[0]?.details ?? results[0])
        : results.map(r => ({
            step: r.step,
            ...(r.details ?? { found: r.found, ms: r.ms }),
          }));
    const saved = scrubTyped(artifact, typedValues(STEPS));
    writeFileSync(artifactPath, `${JSON.stringify(saved, null, 2)}\n`, {
      mode: 0o600,
    });
    cdp.upsertResourceMap?.('dom-operation-check', {
      type: 'dom-operation-check',
      target: results[0]?.label ?? null,
      action: STEPS.map(s => s.action).join(','),
      artifactPath,
      targetUrl: cdp.targetInfo.url,
    });
    emit(`[ARTIFACT] DOM_CHECK ${artifactPath}`);
    if (!ok) process.exitCode = 1;
    return {
      ok,
      artifactPath,
      results: results.map(({ objectId, ...result }) => result),
    };
  }
  return { run };
}

export async function run(cdp: OperationSession, options?: DomOptions) {
  return createDomOperations(options).run(cdp);
}
