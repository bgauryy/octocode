// DOM operation inputs: run options (from the caller or DOM_* env) and validated steps.
import { chromeDomActions } from '../chrome-contract.mjs';
import { errorMessage } from '../error-message.mjs';
import { isCacheLabel } from '../action-cache.mjs';
import { buildKeyPressEvents } from '../human-input.mjs';
import type {
  DialogAnswer,
  DomConfig,
  DomOptions,
  DomStep,
  RawStep,
} from './dom-types.mjs';

/** Every DOM step action, in documented order. */
export const DOM_ACTIONS: readonly string[] = chromeDomActions;

/** The operation an acting step reports once it succeeded. */
export const DONE: Record<string, string> = {
  click: 'clicked',
  dblclick: 'double-clicked',
  rightclick: 'right-clicked',
  fill: 'filled',
  type: 'typed',
  press: 'pressed',
  hover: 'hovered',
  select: 'selected',
  check: 'checked',
  uncheck: 'unchecked',
  focus: 'focused',
  scroll: 'scrolled',
  upload: 'uploaded',
  drag: 'dragged',
  wait: 'waited',
};

const DEFAULT_SELECTOR =
  'button, [role="button"], input, textarea, select, a[href]';

function integerOption(value: unknown, min: number, name: string) {
  const parsed = Number(value);
  if (!Number.isSafeInteger(parsed) || parsed < min)
    throw new Error(`Invalid ${name}`);
  return parsed;
}

function timing(options: DomOptions) {
  const env = process.env;
  return {
    stabilityMs: integerOption(
      options.stabilityMs ?? env.DOM_STABILITY_MS ?? '150',
      0,
      'stabilityMs'
    ),
    settleMs: integerOption(
      options.settleMs ?? env.DOM_SETTLE_MS ?? '500',
      0,
      'settleMs'
    ),
    waitMs: integerOption(
      options.waitMs ?? env.DOM_WAIT_MS ?? '8000',
      1,
      'waitMs'
    ),
  };
}

/** When a wait that began at `start` gives up: its own length, or the caller's deadline if that comes first. */
export const waitEndsAt = (cfg: DomConfig, start: number) =>
  Math.min(start + cfg.waitMs, cfg.deadlineAt);

/** A dialog policy as an answer: 'accept' or an object accepts per its flag; anything else dismisses. */
export function dialogAnswer(policy: unknown): DialogAnswer {
  if (policy && typeof policy === 'object') {
    const { accept, promptText } = policy as {
      accept?: unknown;
      promptText?: unknown;
    };
    return {
      accept: accept === true,
      ...(typeof promptText === 'string' ? { promptText } : {}),
    };
  }
  return { accept: policy === 'accept' };
}

/** Run-wide settings; an option wins over its DOM_* environment variable. */
export function readDomConfig(options: DomOptions): DomConfig {
  const env = process.env;
  const mode = (options.input ?? env.DOM_INPUT) === 'js' ? 'js' : 'trusted';
  return {
    mode,
    ...timing(options),
    deadlineAt: options.deadlineAt ?? Infinity,
    waitText: options.waitText ?? env.DOM_WAIT_TEXT ?? '',
    dialog: dialogAnswer(options.dialog ?? env.DOM_DIALOG),
    diff: options.diff ?? env.DOM_DIFF !== '0',
    traceEvents: options.traceEvents ?? env.DOM_TRACE_EVENTS === '1',
    literalWaitText: options.literalWaitText,
  };
}

function parseEnvSteps(text: string): RawStep[] {
  let steps: unknown;
  try {
    steps = JSON.parse(text);
  } catch (error) {
    throw new Error(`DOM_STEPS is not valid JSON: ${errorMessage(error)}`, {
      cause: error,
    });
  }
  if (!Array.isArray(steps) || !steps.length)
    throw new Error('DOM_STEPS must be a non-empty JSON array of steps');
  return steps;
}

function envStep(): RawStep {
  const env = process.env;
  return {
    ref: env.DOM_REF,
    role: env.DOM_ROLE,
    name: env.DOM_NAME,
    selector: env.DOM_SELECTOR,
    action: env.DOM_ACTION ?? 'inspect',
    value: env.DOM_VALUE,
    key: env.DOM_KEY,
    holdMs: env.DOM_HOLD_MS ? Number(env.DOM_HOLD_MS) : undefined,
    toRef: env.DOM_TO_REF,
    toSelector: env.DOM_TO_SELECTOR,
  };
}

function stepSource(options: DomOptions) {
  if (options.steps) return options.steps;
  if (process.env.DOM_STEPS) return parseEnvSteps(process.env.DOM_STEPS);
  return [envStep()];
}

function normalizeStep(s: RawStep, i: number): DomStep {
  const targeted = Boolean(s.selector || s.ref || s.role || s.name);
  // A cache-only step is located through its remembered entry, never the default first control.
  const cacheOnly = !targeted && Boolean(s.cache);
  const pageKeyPress =
    !targeted && !cacheOnly && s.action === 'press' && Boolean(s.key);
  return {
    ref: s.ref || '',
    role: s.role || '',
    name: s.name || '',
    waitTarget: targeted || cacheOnly,
    selector:
      s.selector ||
      (targeted || pageKeyPress || cacheOnly ? '' : DEFAULT_SELECTOR),
    ...(typeof s.nth === 'number' ? { nth: s.nth } : {}),
    ...(typeof s.exact === 'boolean' ? { exact: s.exact } : {}),
    action: s.action ?? 'inspect',
    value: s.value == null ? '' : String(s.value),
    key: s.key || 'Enter',
    ...(typeof s.holdMs === 'number' ? { holdMs: s.holdMs } : {}),
    toRef: s.toRef || '',
    toSelector: s.toSelector || '',
    ...(s.cache ? { cache: s.cache } : {}),
    ...(s.dialog !== undefined ? { dialog: dialogAnswer(s.dialog) } : {}),
    ...(s.preview === true ? { preview: true } : {}),
    index: i + 1,
  };
}

function validateStep(step: DomStep, waitText: string) {
  if (!DOM_ACTIONS.includes(step.action))
    throw new Error(
      `Unsupported action "${step.action}" (step ${step.index}). Use ${DOM_ACTIONS.join(', ')}.`
    );
  if (step.cache !== undefined && !isCacheLabel(step.cache))
    throw new Error(
      `cache must be a label of 1-64 letters, digits, dots, dashes or underscores (step ${step.index})`
    );
  if (step.preview && !step.waitTarget)
    throw new Error(`preview needs a target (step ${step.index})`);
  if (step.action === 'press') buildKeyPressEvents(step.key); // fail fast on an unknown key
  if (
    step.holdMs !== undefined &&
    (!Number.isSafeInteger(step.holdMs) || step.holdMs < 1)
  )
    throw new Error('holdMs must be a positive integer');
  if (step.action === 'scroll' && !Number.isFinite(Number(step.value)))
    throw new Error('scroll needs a finite numeric distance');
  if (step.action === 'drag' && !step.toRef && !step.toSelector)
    throw new Error(
      'drag needs DOM_TO_REF or DOM_TO_SELECTOR (toRef/toSelector in DOM_STEPS)'
    );
  if (step.action === 'wait' && !step.value && !waitText && !step.waitTarget)
    throw new Error(
      'wait needs DOM_VALUE (or DOM_WAIT_TEXT): text to wait for, "|" = any of'
    );
}

/** The steps to run, normalized; throws on the first invalid one. */
export function readSteps(options: DomOptions, waitText: string) {
  const steps = stepSource(options);
  if (!Array.isArray(steps) || !steps.length)
    throw new Error('steps must be a non-empty array');
  return steps.map((s, i) => {
    const step = normalizeStep(s, i);
    validateStep(step, waitText);
    return step;
  });
}
