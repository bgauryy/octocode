// Whole-plan validation for browser-execute: every step is checked before any browser call.
import {
  chromePlanOperations,
  chromeExtractionFields,
} from '../chrome-contract.mjs';
import { CAPTURE_RECIPES, recipeEnv } from './recipe-options.mjs';
import { validateHistory } from './plan-history-validate.mjs';
import { DOM_ACTIONS, readDomConfig, readSteps } from './dom-config.mjs';
import { isCacheLabel } from '../action-cache.mjs';
import type { RawStep } from './dom-types.mjs';
import type { Plan } from './plan-types.mjs';
import {
  navigationParamRefusal,
  policyRefusal,
  urlSchemeRefusal,
  wrappedCallRefusal,
} from '../cdp-policy.mjs';
import { originViolation } from '../session-meta.mjs';

type Json = Record<string, unknown>;
/** A record whose op is a supported plan operation. */
type StepRecord = Json & { op: PlanOperation };
type PlanOperation = keyof typeof chromePlanOperations;
type ReferenceScope = {
  index: number;
  steps: unknown[];
  listeners: Set<unknown>;
};

const protocolMember = /^[A-Za-z_][A-Za-z0-9_]*\.[A-Za-z_][A-Za-z0-9_]*$/;
const PLAN_FIELDS = [
  'steps',
  'waitMs',
  'settleMs',
  'traceEvents',
  'dialog',
  'enable',
  'observe',
  'routeFromHar',
  'commandMs',
];
const OBSERVE_FIELDS = ['network', 'downloads', 'afterMs'];
const ROUTE_HAR_FIELDS = ['file', 'urlPattern', 'notFound', 'acknowledge'];
const AFTER_FIELDS = ['text', 'selector', 'url'];
const FRAME_FIELDS = ['id', 'url', 'selector'];
// Every field any operation accepts; opFields narrows it per operation.
const STEP_FIELDS: readonly string[] = [
  'op',
  'after',
  'timeoutMs',
  'optional',
  'frame',
  'session',
  'options',
  ...Object.values(chromePlanOperations).flat(),
];
const AFTER_OPS = [
  'goto',
  'history',
  'reload',
  'act',
  'wait',
  'extract',
  'evaluate',
  'cdp',
  'webmcp',
];
const FRAME_OPS = ['act', 'wait', 'extract', 'evaluate', 'cdp', 'listen'];
const SESSION_OPS = [
  ...AFTER_OPS,
  'listen',
  'readStream',
  'snapshot',
  'screenshot',
  'pdf',
];
const TEXT_FIELDS = [
  'ref',
  'selector',
  'role',
  'name',
  'key',
  'toRef',
  'toSelector',
];
const SCALARS = ['string', 'number', 'boolean'];
const isScalar = (value: unknown): value is string | number | boolean =>
  SCALARS.includes(typeof value);

function integer(
  value: unknown,
  name: string,
  min = 0
): asserts value is number {
  if (typeof value !== 'number' || !Number.isSafeInteger(value) || value < min)
    throw new Error(`Invalid ${name}`);
}
const isRecord = (value: unknown): value is Json =>
  Boolean(value) && typeof value === 'object' && !Array.isArray(value);
/** Objects and arrays: anything whose own keys a JSON pointer can step through. */
const indexable = (value: unknown): value is Json =>
  value !== null && typeof value === 'object';
const isPlanOperation = (op: unknown): op is PlanOperation =>
  typeof op === 'string' && Object.hasOwn(chromePlanOperations, op);
function object(value: unknown, label: string): asserts value is Json {
  if (!isRecord(value)) throw new Error(`${label} must be an object`);
}
function fields(
  value: unknown,
  allowed: readonly string[],
  label: string
): asserts value is Json {
  object(value, label);
  for (const key of Object.keys(value))
    if (!allowed.includes(key))
      throw new Error(`Unknown ${label} field: ${key}`);
}
const nonemptyText = (value: unknown): value is string =>
  typeof value === 'string' && Boolean(value);
const allNonemptyText = (value: Json) =>
  Object.keys(value).length > 0 &&
  Object.values(value).every(v => nonemptyText(v));

const pointerKeys = (path: string) =>
  path
    ? path
        .slice(1)
        .split('/')
        .map(k => k.replace(/~1/g, '/').replace(/~0/g, '~'))
    : [];

/** The value at a JSON pointer, or undefined when a key is missing. */
export function jsonPointer(value: unknown, path: unknown = ''): unknown {
  if (
    typeof path !== 'string' ||
    (path && !path.startsWith('/')) ||
    /~(?![01])/u.test(path)
  )
    throw new Error('Invalid result JSON pointer');
  let current = value;
  for (const key of pointerKeys(path))
    current =
      indexable(current) && Object.hasOwn(current, key)
        ? current[key]
        : undefined;
  return current;
}

/** True when ref is the 1-based number of an earlier `cdp` or `webmcp` step. */
const earlierCdpStep = (ref: unknown, index: number, steps: unknown[]) =>
  typeof ref === 'number' &&
  Number.isSafeInteger(ref) &&
  ref >= 1 &&
  ref <= index &&
  ['cdp', 'webmcp'].includes(String(jsonPointer(steps[ref - 1], '/op')));

function validateReference(
  value: unknown,
  { index, steps, listeners }: ReferenceScope
) {
  fields(value, ['$step', '$event', 'pointer'], 'reference');
  jsonPointer({}, value.pointer ?? '');
  if (value.$step !== undefined && !earlierCdpStep(value.$step, index, steps))
    throw new Error('$step must reference an earlier CDP result');
  if (value.$event !== undefined && !listeners.has(value.$event))
    throw new Error('$event must reference an earlier listener');
  if (value.$step !== undefined && value.$event !== undefined)
    throw new Error('Use one reference source');
}

/** Checks every { $step | $event, pointer } reference nested in value. */
function validateReferences(value: unknown, scope: ReferenceScope) {
  if (!value || typeof value !== 'object') return;
  if (Object.hasOwn(value, '$step') || Object.hasOwn(value, '$event'))
    validateReference(value, scope);
  else for (const v of Object.values(value)) validateReferences(v, scope);
}

const DOMAIN_NAME = /^[A-Za-z_][A-Za-z0-9_]*$/;
/** A list of CDP domain names to enable; the names are checked against the live Chrome when they run. */
function validateEnable(value: unknown, label: string) {
  if (
    !Array.isArray(value) ||
    value.some(name => typeof name !== 'string' || !DOMAIN_NAME.test(name))
  )
    throw new Error(`${label} must be a list of CDP domain names`);
}

function validatePlanFields(
  plan: unknown
): asserts plan is Json & { steps: unknown[] } {
  if (!isRecord(plan)) throw new Error('Plan must be an object');
  fields(plan, PLAN_FIELDS, 'plan');
  if (!Array.isArray(plan.steps) || !plan.steps.length)
    throw new Error('Plan needs non-empty steps');
}

function validateDialogPolicy(value: unknown) {
  if (typeof value === 'string') {
    if (!['accept', 'dismiss'].includes(value))
      throw new Error('dialog must be accept or dismiss');
    return;
  }
  if (!isRecord(value) || typeof value.accept !== 'boolean')
    throw new Error(
      'dialog must be accept, dismiss or {accept: boolean, promptText?: string}'
    );
  fields(value, ['accept', 'promptText'], 'dialog');
  if (value.promptText !== undefined && typeof value.promptText !== 'string')
    throw new Error('dialog promptText must be text');
}

function validatePlanOptions(
  plan: unknown
): asserts plan is Json & { steps: unknown[] } {
  validatePlanFields(plan);
  integer(plan.commandMs ?? plan.waitMs ?? 8000, 'commandMs', 1);
  integer(plan.waitMs ?? 8000, 'waitMs', 1);
  integer(plan.settleMs ?? 0, 'settleMs');
  if (plan.traceEvents !== undefined && typeof plan.traceEvents !== 'boolean')
    throw new Error('traceEvents must be boolean');
  if (plan.dialog !== undefined) validateDialogPolicy(plan.dialog);
  if (plan.enable !== undefined) validateEnable(plan.enable, 'plan enable');
  if (plan.observe !== undefined) {
    fields(plan.observe, OBSERVE_FIELDS, 'observe');
    if (
      plan.observe.network !== undefined &&
      typeof plan.observe.network !== 'boolean'
    )
      throw new Error('Invalid observe.network');
    if (
      plan.observe.downloads !== undefined &&
      typeof plan.observe.downloads !== 'boolean'
    )
      throw new Error('Invalid observe.downloads');
    integer(plan.observe.afterMs ?? 0, 'afterMs');
  }
  if (plan.routeFromHar !== undefined) {
    fields(plan.routeFromHar, ROUTE_HAR_FIELDS, 'routeFromHar');
    if (!nonemptyText(plan.routeFromHar.file))
      throw new Error('routeFromHar.file needs a non-empty HAR path');
    if (
      plan.routeFromHar.urlPattern !== undefined &&
      !nonemptyText(plan.routeFromHar.urlPattern)
    )
      throw new Error('Invalid routeFromHar.urlPattern');
    if (
      plan.routeFromHar.notFound !== undefined &&
      (typeof plan.routeFromHar.notFound !== 'string' ||
        !['abort', 'continue'].includes(plan.routeFromHar.notFound))
    )
      throw new Error('routeFromHar.notFound must be abort or continue');
    if (plan.routeFromHar.acknowledge !== true)
      throw new Error(
        'routeFromHar needs acknowledge: true (replaying HAR responses modifies traffic)'
      );
  }
}

const opFields = (op: PlanOperation) => [
  'op',
  'timeoutMs',
  'optional',
  ...(AFTER_OPS.includes(op) ? ['after'] : []),
  ...(FRAME_OPS.includes(op) ? ['frame'] : []),
  ...(SESSION_OPS.includes(op) ? ['session'] : []),
  ...(op in CAPTURE_RECIPES ? ['options'] : []),
  ...chromePlanOperations[op],
];

function validateStepFields(
  step: unknown,
  index: number,
  deferred: (value: unknown) => boolean = () => false
): asserts step is Json {
  if (!isRecord(step)) throw new Error(`Invalid step ${index + 1}`);
  fields(step, STEP_FIELDS, 'step');
  if (isPlanOperation(step.op)) fields(step, opFields(step.op), step.op);
  else if (!deferred(step.op))
    throw new Error(`Unsupported op: ${String(step.op)}`);
}

type DeferredType = (
  value: unknown
) => 'string' | 'number' | 'boolean' | undefined;

/** Primitive/container types are shared by templates and executable plans; bounds and relationships remain concrete checks. */
function validatePlanTypes(
  plan: Json & { steps: unknown[] },
  deferred: DeferredType
) {
  const type = (value: unknown) =>
    deferred(value) ??
    (Array.isArray(value) ? 'array' : value === null ? 'null' : typeof value);
  const accepts = (
    value: unknown,
    allowed: readonly string[],
    name: string
  ) => {
    if (value !== undefined && !allowed.includes(type(value)))
      throw new Error(`Invalid ${name}: needs ${allowed.join(' or ')}`);
  };
  const properties = (
    value: Json,
    keys: readonly string[],
    allowed: readonly string[]
  ) => {
    for (const key of keys) accepts(value[key], allowed, key);
  };
  const textList = (value: unknown, name: string) => {
    accepts(value, ['array'], name);
    if (Array.isArray(value))
      for (const item of value) accepts(item, ['string'], `${name} item`);
  };
  const references = (value: unknown) => {
    if (!indexable(value)) return;
    if (Object.hasOwn(value, '$step') || Object.hasOwn(value, '$event')) {
      accepts(value.$step, ['number'], '$step');
      accepts(value.$event, ['string'], '$event');
      accepts(value.pointer, ['string'], 'pointer');
    } else for (const item of Object.values(value)) references(item);
  };

  properties(plan, ['waitMs', 'settleMs', 'commandMs'], ['number']);
  properties(plan, ['traceEvents'], ['boolean']);
  properties(plan, ['dialog'], ['string', 'object']);
  textList(plan.enable, 'enable');
  accepts(plan.observe, ['object'], 'observe');
  if (isRecord(plan.observe)) {
    properties(plan.observe, ['network', 'downloads'], ['boolean']);
    properties(plan.observe, ['afterMs'], ['number']);
  }
  accepts(plan.routeFromHar, ['object'], 'routeFromHar');
  if (isRecord(plan.routeFromHar)) {
    properties(
      plan.routeFromHar,
      ['file', 'urlPattern', 'notFound'],
      ['string']
    );
    properties(plan.routeFromHar, ['acknowledge'], ['boolean']);
  }
  for (const raw of plan.steps) {
    if (!isRecord(raw)) continue; // Structural validation reports invalid steps.
    properties(
      raw,
      ['timeoutMs', 'count', 'size', 'waitMs', 'ms', 'holdMs', 'idleMs'],
      ['number']
    );
    if (raw.optional !== undefined && raw.optional !== 'break')
      accepts(raw.optional, ['boolean'], 'optional');
    properties(
      raw,
      [
        'ignoreCache',
        'allowEmpty',
        'awaitPromise',
        'acknowledge',
        'close',
        'preview',
      ],
      ['boolean']
    );
    properties(raw, ['dialog'], ['string', 'object']);
    properties(
      raw,
      [
        'op',
        'url',
        'text',
        'loadState',
        'direction',
        'action',
        ...TEXT_FIELDS,
        'save',
        'expression',
        'method',
        'domain',
        'member',
        'id',
        'event',
        'listener',
        'scope',
        'frameId',
      ],
      ['string']
    );
    properties(raw, ['value'], SCALARS);
    properties(
      raw,
      ['params', 'input', 'where', 'options', 'after', 'frame'],
      ['object']
    );
    properties(raw, ['session', 'handle'], ['string', 'object']);
    textList(raw.enable, 'enable');
    textList(raw.fields, 'fields');
    if (isRecord(raw.after)) properties(raw.after, AFTER_FIELDS, ['string']);
    if (isRecord(raw.frame)) properties(raw.frame, FRAME_FIELDS, ['string']);
    references(raw.params);
    references(raw.input);
    references(raw.session);
    references(raw.handle);
  }
}

/** Structural template validation uses the same owner field and type checks; deferred values never establish execution readiness. */
export function validatePlanStructure(
  plan: unknown,
  declaredType: DeferredType = () => undefined
) {
  validatePlanFields(plan);
  validatePlanTypes(plan, declaredType);
  const deferred = (value: unknown) => declaredType(value) !== undefined;
  if (plan.observe !== undefined && !deferred(plan.observe))
    fields(plan.observe, OBSERVE_FIELDS, 'observe');
  if (plan.routeFromHar !== undefined && !deferred(plan.routeFromHar))
    fields(plan.routeFromHar, ROUTE_HAR_FIELDS, 'routeFromHar');
  for (const [index, step] of plan.steps.entries()) {
    validateStepFields(step, index, deferred);
    if (step.after !== undefined && !deferred(step.after))
      fields(step.after, AFTER_FIELDS, 'after');
    if (step.frame !== undefined && !deferred(step.frame))
      fields(step.frame, FRAME_FIELDS, 'frame');
  }
}

function validateStepShape(
  plan: Json,
  step: unknown,
  index: number
): asserts step is StepRecord {
  validateStepFields(step, index);
  integer(step.timeoutMs ?? plan.waitMs ?? 8000, 'timeoutMs', 1);
  if (
    step.optional !== undefined &&
    typeof step.optional !== 'boolean' &&
    step.optional !== 'break'
  )
    throw new Error("optional must be boolean or 'break'");
}

const SAVE_NAME = /^[A-Za-z0-9][A-Za-z0-9._-]{0,80}$/;
function validateSave(step: StepRecord, saves: Set<string>) {
  if (step.save === undefined) return;
  if (typeof step.save !== 'string' || !SAVE_NAME.test(step.save))
    throw new Error('save needs a file name only: letters, digits, . _ -');
  if (saves.has(step.save))
    throw new Error(`save "${step.save}" repeats; names are unique per plan`);
  saves.add(step.save);
}

function validateSession(step: StepRecord, scope: ReferenceScope) {
  if (step.frame !== undefined) throw new Error('Use one of frame or session');
  const reference =
    isRecord(step.session) &&
    (Object.hasOwn(step.session, '$step') ||
      Object.hasOwn(step.session, '$event'));
  if (typeof step.session !== 'string' && !reference)
    throw new Error('session needs an id or result reference');
  if (step.session === '') throw new Error('session id must be nonempty');
  validateReferences(step.session, scope);
}

function validateListen(step: StepRecord, listeners: Set<unknown>) {
  if (
    typeof step.id !== 'string' ||
    !/^[a-zA-Z][a-zA-Z0-9_-]*$/.test(step.id) ||
    listeners.has(step.id)
  )
    throw new Error('listen needs a unique safe id');
  if (typeof step.event !== 'string' || !protocolMember.test(step.event))
    throw new Error('listen needs Domain.event');
  if (step.where !== undefined) object(step.where, 'where');
  for (const [path, value] of Object.entries(step.where || {})) {
    jsonPointer({}, path);
    if (value !== null && !SCALARS.includes(typeof value))
      throw new Error('where needs scalar values');
  }
  listeners.add(step.id);
}

function validateReadStream(step: StepRecord) {
  const reference =
    isRecord(step.handle) &&
    (step.handle.$step !== undefined || step.handle.$event !== undefined);
  if (typeof step.handle !== 'string' && !reference)
    throw new Error('readStream needs a handle or result reference');
  const size = step.size ?? 65536;
  integer(size, 'size', 1);
  if (size > 1048576) throw new Error('Stream size must be <= 1048576');
  if (step.close !== undefined && typeof step.close !== 'boolean')
    throw new Error('close must be boolean');
}

/** A `wait` with no element target waits on its condition, timer (`ms`), `loadState`, or `expression`. */
export const waitsOnCondition = (step: StepRecord) =>
  step.value !== undefined ||
  step.ms !== undefined ||
  nonemptyText(step.text) ||
  nonemptyText(step.url) ||
  nonemptyText(step.expression) ||
  nonemptyText(step.loadState) ||
  (isRecord(step.after) && Object.keys(step.after).length > 0);

function validateDomTarget(step: StepRecord) {
  if (
    step.op === 'act' &&
    (typeof step.action !== 'string' || !DOM_ACTIONS.includes(step.action))
  )
    throw new Error('act needs a supported action');
  if (step.holdMs !== undefined) integer(step.holdMs, 'holdMs', 1);
  if (step.ms !== undefined) integer(step.ms, 'ms', 1);
  if (step.idleMs !== undefined) integer(step.idleMs, 'idleMs', 0);
  if (
    step.loadState !== undefined &&
    (typeof step.loadState !== 'string' ||
      !['load', 'networkIdle'].includes(step.loadState))
  )
    throw new Error('loadState must be load or networkIdle');
  if (step.text !== undefined && !nonemptyText(step.text))
    throw new Error('text needs nonempty text');
  if (step.op === 'wait' && step.url !== undefined && !nonemptyText(step.url))
    throw new Error('url needs nonempty text');
  if (
    step.op === 'wait' &&
    step.expression !== undefined &&
    !nonemptyText(step.expression)
  )
    throw new Error('expression needs nonempty text');
  const target = step.ref || step.selector || step.role || step.name;
  if (!target && step.op === 'wait' && !waitsOnCondition(step))
    throw new Error(
      'wait needs a target (selector, role+name, ref), condition (text, url, expression, loadState, after, value) or timer (ms)'
    );
  if (step.cache !== undefined && !isCacheLabel(step.cache))
    throw new Error(
      'cache must be a label of 1-64 letters, digits, dots, dashes or underscores'
    );
  if (
    !target &&
    step.op !== 'wait' &&
    step.cache === undefined &&
    !(step.action === 'press' && nonemptyText(step.key))
  )
    throw new Error('Action needs an explicit target');
  for (const key of TEXT_FIELDS)
    if (step[key] !== undefined && !nonemptyText(step[key]))
      throw new Error(`${key} needs nonempty text`);
  if (step.dialog !== undefined) validateDialogPolicy(step.dialog);
  if (step.preview !== undefined && typeof step.preview !== 'boolean')
    throw new Error('preview must be boolean');
  if (step.preview === true && step.op !== 'act')
    throw new Error('preview applies to act steps only');
  if (step.nth !== undefined) integer(step.nth, 'nth', 0);
  if (step.exact !== undefined && typeof step.exact !== 'boolean')
    throw new Error('exact must be boolean');
}

const textField = (value: unknown) =>
  typeof value === 'string' ? value : undefined;

/** The DOM fields of an act/wait step; validateDomTarget has checked each one. */
function domStep(step: StepRecord): RawStep {
  return {
    ref: textField(step.ref),
    role: textField(step.role),
    name: textField(step.name),
    selector: textField(step.selector),
    nth: typeof step.nth === 'number' ? step.nth : undefined,
    exact: typeof step.exact === 'boolean' ? step.exact : undefined,
    action: step.op === 'wait' ? 'wait' : textField(step.action),
    value: isScalar(step.value) ? step.value : undefined,
    key: textField(step.key),
    holdMs: typeof step.holdMs === 'number' ? step.holdMs : undefined,
    toRef: textField(step.toRef),
    toSelector: textField(step.toSelector),
    cache: textField(step.cache),
    dialog: step.dialog as RawStep['dialog'],
    preview: step.preview === true ? true : undefined,
  };
}

function validateDomValue(plan: Json, step: StepRecord) {
  if (
    step.value !== undefined &&
    (!isScalar(step.value) ||
      (typeof step.value === 'number' && !Number.isFinite(step.value)))
  )
    throw new Error('value needs text, a number or boolean');
  const waitMs = step.timeoutMs ?? plan.waitMs ?? 8000;
  integer(waitMs, 'timeoutMs', 1); // already checked by validateStepShape
  // A wait on `after` alone has no DOM operation: the condition is the whole step.
  if (
    step.op === 'wait' &&
    !(step.ref || step.selector || step.role || step.name) &&
    !step.value
  )
    return;
  const afterText = jsonPointer(step.after, '/text');
  const options = {
    steps: [domStep(step)],
    waitMs,
    waitText: typeof afterText === 'string' ? afterText : '',
    diff: false,
  };
  readSteps(options, readDomConfig(options).waitText);
}

const EXTRACT_ATTR_NAME = /^[A-Za-z_:][A-Za-z0-9_.:-]{0,63}$/;
function validateExtract(step: StepRecord) {
  if (!nonemptyText(step.selector)) throw new Error('extract needs selector');
  if (
    step.fields !== undefined &&
    (!Array.isArray(step.fields) ||
      !step.fields.length ||
      step.fields.some(
        f =>
          typeof f !== 'string' ||
          (!(chromeExtractionFields as readonly string[]).includes(f) &&
            !EXTRACT_ATTR_NAME.test(f))
      ))
  )
    throw new Error(
      `Invalid extraction fields; use ${chromeExtractionFields.join(', ')} or valid HTML attribute names`
    );
}

function validateStepOps(plan: Json, step: StepRecord, scope: ReferenceScope) {
  if (step.session !== undefined) validateSession(step, scope);
  if (step.op === 'listen') validateListen(step, scope.listeners);
  if (step.op === 'waitEvent') {
    if (!scope.listeners.has(step.listener))
      throw new Error('waitEvent needs an earlier listener');
    integer(step.count ?? 1, 'count', 1);
  }
  if (step.op === 'readStream') validateReadStream(step);
  if (step.options !== undefined)
    recipeEnv(CAPTURE_RECIPES[step.op], step.options);
  validateReferences(step.handle, scope);
  validateReferences(step.params, scope);
  validateReferences(step.input, scope);
  if (step.op === 'webmcp') {
    if (
      step.name !== undefined &&
      (typeof step.name !== 'string' || !step.name.trim())
    )
      throw new Error('webmcp name needs nonempty text');
    if (
      step.frameId !== undefined &&
      (typeof step.frameId !== 'string' || !step.frameId.trim())
    )
      throw new Error('webmcp frameId needs nonempty text');
    if (step.input !== undefined && !isRecord(step.input))
      throw new Error('webmcp input must be an object');
    if (step.waitMs !== undefined) integer(step.waitMs, 'waitMs', 0);
    if (
      step.name === undefined &&
      (step.input !== undefined || step.frameId !== undefined)
    )
      throw new Error('webmcp input and frameId require name');
  }
  if (step.op === 'goto' && !nonemptyText(step.url))
    throw new Error('goto needs url');
  if (step.op === 'goto') {
    // goto cannot carry the user's consent; a cdp Page.navigate with acknowledge can.
    const refusal = urlSchemeRefusal(String(step.url), 'goto', null);
    if (refusal) throw new Error(refusal);
  }
  if (step.op === 'history' || step.op === 'reload') validateHistory(step);
  if (['act', 'wait'].includes(step.op)) {
    validateDomTarget(step);
    validateDomValue(plan, step);
  }
  if (step.op === 'extract') validateExtract(step);
}

function validateEvaluate(step: StepRecord) {
  if (step.op === 'evaluate' && !nonemptyText(step.expression))
    throw new Error('evaluate needs expression');
  if (step.awaitPromise !== undefined && typeof step.awaitPromise !== 'boolean')
    throw new Error('awaitPromise must be boolean');
}

function validateCdpFields(step: StepRecord) {
  validateEvaluate(step);
  if (
    step.op === 'cdp' &&
    (typeof step.method !== 'string' || !protocolMember.test(step.method))
  )
    throw new Error('cdp needs Domain.method');
  if (step.acknowledge !== undefined && typeof step.acknowledge !== 'boolean')
    throw new Error('acknowledge must be boolean');
  if (step.enable !== undefined) validateEnable(step.enable, 'enable');
  if (
    step.scope !== undefined &&
    !(['auto', 'page', 'browser'] as readonly unknown[]).includes(step.scope)
  )
    throw new Error('scope must be auto, page or browser');
  if (step.op === 'cdp') {
    // Literal methods are judged before any browser call; the schema check runs with the live browser.
    const refusal = policyRefusal(
      String(step.method),
      step.acknowledge === true
    );
    if (refusal) throw new Error(refusal);
    const scheme =
      navigationParamRefusal(
        String(step.method),
        step.params,
        step.acknowledge === true
      ) ??
      // A `message` that is a $step reference resolves at run time, where the gate judges it.
      (isRecord(step.params) && typeof step.params.message !== 'string'
        ? undefined
        : wrappedCallRefusal(
            String(step.method),
            step.params,
            step.acknowledge === true
          ));
    if (scheme) throw new Error(scheme);
  }
  if (step.params !== undefined && !isRecord(step.params))
    throw new Error('params must be an object');
  if (step.allowEmpty !== undefined && typeof step.allowEmpty !== 'boolean')
    throw new Error('allowEmpty must be boolean');
  if (
    step.op === 'protocol' &&
    (!step.domain || typeof step.domain !== 'string')
  )
    throw new Error('protocol needs domain');
  if (step.member !== undefined && !nonemptyText(step.member))
    throw new Error('member needs nonempty text');
}

function validateFrame(step: StepRecord) {
  fields(step.frame, FRAME_FIELDS, 'frame');
  if (!allNonemptyText(step.frame))
    throw new Error('frame needs nonempty id, URL substring or selector');
  if (step.frame.selector && Object.keys(step.frame).length !== 1)
    throw new Error('frame selector cannot combine with id or url');
  if (step.op === 'listen' && step.frame.selector)
    throw new Error(
      'Selector-frame event listeners are unsupported; use an isolated frame id or URL, or an explicit session with event filters'
    );
  if (step.op === 'goto')
    throw new Error('Use root goto, then scope child-frame steps');
}

/** The urls a step navigates to: goto, a scheme-bearing after.url wait, and raw Page.navigate / Target.createTarget. */
function navigationUrls(step: Json): string[] {
  const params = isRecord(step.params) ? step.params : {};
  const afterUrl = isRecord(step.after) ? step.after.url : undefined;
  const waitUrl = step.op === 'wait' ? step.url : undefined;
  const raw = [
    step.op === 'goto' ? step.url : undefined,
    typeof waitUrl === 'string' &&
    /^([a-zA-Z][a-zA-Z0-9+.-]*:|\/\/)/.test(waitUrl)
      ? waitUrl
      : undefined,
    typeof afterUrl === 'string' &&
    /^([a-zA-Z][a-zA-Z0-9+.-]*:|\/\/)/.test(afterUrl)
      ? afterUrl
      : undefined,
    step.op === 'cdp' &&
    (step.method === 'Page.navigate' || step.method === 'Target.createTarget')
      ? params.url
      : undefined,
  ];
  return raw.filter((url): url is string => typeof url === 'string');
}

/** Throws for the first navigation target whose origin is outside the allowlist (a mistake guard, not a boundary). */
function assertAllowedOrigins(plan: Plan, allowOrigins: readonly string[]) {
  for (const [index, step] of plan.steps.entries())
    for (const url of navigationUrls(step)) {
      const violation = originViolation(url, allowOrigins);
      if (violation) throw new Error(`Step ${index + 1}: ${violation}`);
    }
}

/**
 * Validates the whole plan and returns it; throws the first problem found. With `allowOrigins`
 * (the session's list) a navigation to another origin fails here, before any browser call.
 */
export function validatePlan(
  plan: unknown,
  options: { allowOrigins?: readonly string[] } = {}
): Plan {
  assertPlan(plan);
  if (options.allowOrigins) assertAllowedOrigins(plan, options.allowOrigins);
  return plan;
}

// The checks narrow the input step by step; together they establish every Plan field.
function assertPlan(plan: unknown): asserts plan is Plan {
  validatePlanOptions(plan);
  const listeners = new Set<unknown>(),
    saves = new Set<string>();
  for (const [index, step] of plan.steps.entries()) {
    validateStepShape(plan, step, index);
    validateStepOps(plan, step, { index, steps: plan.steps, listeners });
    validateCdpFields(step);
    validateSave(step, saves);
    if (step.after !== undefined) {
      fields(step.after, AFTER_FIELDS, 'after');
      if (!allNonemptyText(step.after))
        throw new Error('after needs nonempty text, selector or URL');
    }
    if (step.frame !== undefined) validateFrame(step);
  }
  validatePlanTypes(plan, () => undefined);
}
