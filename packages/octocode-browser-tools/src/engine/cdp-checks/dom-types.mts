// Types shared by the DOM operation checks and the accessibility-tree ref collection (ax-snapshot).
// Type-only module: ax-snapshot is staged standalone, so it may import nothing at runtime.

/** How a JS dialog is answered: a verdict, or a verdict with the text a prompt receives. */
export type DialogPolicy =
  'accept' | 'dismiss' | { accept: boolean; promptText?: string };
/** A resolved dialog answer. */
export type DialogAnswer = { accept: boolean; promptText?: string };

/** One DOM step as a caller or DOM_STEPS gives it, before normalization. */
export type RawStep = {
  ref?: string;
  role?: string;
  name?: string;
  selector?: string;
  nth?: number;
  exact?: boolean;
  action?: string;
  value?: string | number | boolean | null;
  key?: string;
  holdMs?: number;
  toRef?: string;
  toSelector?: string;
  /** Label under which the element's locator is remembered (see action-cache). */
  cache?: string;
  /** Per-step dialog policy; wins over the run-wide one. */
  dialog?: DialogPolicy;
  /** Locate and check the target, report it, and dispatch nothing. */
  preview?: boolean;
};

/** Run options; each one wins over its DOM_* environment variable. */
export type DomOptions = {
  input?: string;
  stabilityMs?: number | string;
  settleMs?: number | string;
  waitMs?: number | string;
  /** Epoch ms after which no read may start (the caller's own step deadline); waits end at it, not past it. */
  deadlineAt?: number;
  waitText?: string;
  /** The caller waits for a page condition (selector, URL) after the last step and fails the step when it never holds. */
  afterAwaited?: boolean;
  dialog?: DialogPolicy;
  diff?: boolean;
  traceEvents?: boolean;
  literalWaitText?: boolean;
  steps?: RawStep[];
  artifactName?: string;
};

/** Run-wide settings resolved from the options and the environment. */
export type DomConfig = {
  mode: 'js' | 'trusted';
  stabilityMs: number;
  settleMs: number;
  waitMs: number;
  deadlineAt: number;
  waitText: string;
  dialog: DialogAnswer;
  diff: boolean;
  traceEvents: boolean;
  literalWaitText: boolean | undefined;
};

/** A validated step; every text field is a string (empty when unset). */
export type DomStep = {
  ref: string;
  role: string;
  name: string;
  waitTarget: boolean;
  selector: string;
  nth?: number;
  exact?: boolean;
  action: string;
  value: string;
  key: string;
  holdMs?: number;
  toRef: string;
  toSelector: string;
  cache?: string;
  dialog?: DialogAnswer;
  preview?: boolean;
  /** The snapshot entry of `ref`, resolved by the caller (an isolated iframe's refs belong to its own process). */
  resolved?: SnapshotRef;
  index: number;
};

export type DomContext = { cfg: DomConfig; log: (line: string) => void };

/**
 * The element check the page returns by value (found, visible, operation, bbox, before, ...),
 * then extended here with the action's effects and verification.
 */
export type StepDetails = {
  found?: boolean;
  visible?: boolean;
  disabled?: boolean;
  readOnly?: boolean;
  stable?: boolean;
  covered?: boolean;
  coveredBy?: string;
  canOperate?: boolean;
  acted?: boolean;
  verified?: boolean;
  expected?: unknown;
  reaimed?: boolean;
  noEffect?: boolean;
  role?: string;
  accessibleNameGuess?: string;
  tag?: string;
  text?: string;
  path?: string;
  dragKind?: string;
  options?: unknown[];
  effects?: DomEffects;
  action?: string;
  operation?: string;
  location?: string;
  mutationsBefore?: number;
  bbox?: { x: number; y: number; width: number; height: number } | null;
  style?: {
    display?: string;
    visibility?: string;
    opacity?: string;
    pointerEvents?: string;
    [key: string]: unknown;
  };
  before?: { value?: string; [key: string]: unknown };
  after?: {
    mutations?: number;
    url?: string;
    state?: Record<string, unknown>;
    scrollY?: number;
    focus?: string;
    dialogs?: number;
    connected?: boolean;
    events?: { trusted?: boolean; [key: string]: unknown }[];
    [key: string]: unknown;
  } | null;
  error?: string;
  outcomeUncertain?: boolean;
  events?: { trusted?: boolean; [key: string]: unknown }[];
  chooserFiles?: string;
  /** A cached step found its element through the remembered locator, not its own target. */
  healed?: { cache: string; via: 'selector' | 'role+name' };
  /** 'previewed' when the step only reported its target. */
  done?: string;
  /** A previewed step: the target and its form, nothing dispatched. */
  preview?: StepPreview;
  /** Set when a locator timeout coincides with a login, MFA or CAPTCHA page. */
  authHandoffRequired?: boolean;
  [key: string]: unknown;
};

export type LocatedStep = {
  label: string;
  details: StepDetails;
  objectId: string | null;
  /** The element's locator as it is remembered for a cached step (read before the action). */
  remember?: RememberedLocator;
};

/** What a cached step stores about the element it used, and the origin it was found on. */
export type RememberedLocator = {
  origin: string;
  selector: string;
  role: string;
  name: string;
  tag: string;
};

/** What an action caused outside its element. */
export type DomEffects = {
  navigatedTo: string | null;
  dialog: {
    type: string;
    message: string;
    accepted: boolean | null;
    error?: string;
    promptText?: string;
  } | null;
  popup: { url: string; targetId?: string } | null;
};

/** What a previewed step would act on; nothing was dispatched. */
export type StepPreview = {
  action: string;
  tag?: string;
  role?: string;
  name?: string;
  text?: string;
  bounds?: { x: number; y: number; width: number; height: number } | null;
  formFields: { name: string; label: string; type: string; value: string }[];
};

/** A ref recorded in page-snapshot.json. */
export type SnapshotRef = {
  backendDOMNodeId: number;
  role?: string;
  name?: string;
  frame?: string;
  /** Target id of the out-of-process iframe the element lives in. */
  frameTargetId?: string;
};

/** The Accessibility.AXNode fields read here; child-frame nodes also carry their frame URL. */
export type AxNode = {
  nodeId: string;
  ignored?: boolean;
  ignoredReasons?: { name: string }[];
  role?: { value?: string };
  name?: { value?: string };
  properties?: { name: string; value?: { value?: unknown } }[];
  childIds?: string[];
  backendDOMNodeId?: number;
  frameUrl?: string;
  /** Set on nodes read from an isolated (cross-origin) iframe target. */
  frameTargetId?: string;
};
export type FrameTree = {
  frame: { id: string; url?: string };
  childFrames?: FrameTree[];
};
export type SnapshotDocument = {
  nodes: {
    parentIndex: number[];
    backendNodeId: number[];
    nodeType: number[];
    attributes: number[][];
  };
  layout: { nodeIndex: number[]; styles: number[][]; bounds: number[][] };
};
export type Viewport = {
  pageX: number;
  pageY: number;
  clientWidth: number;
  clientHeight: number;
};
/** One kept node: a control, heading, named image or non-semantic clickable. */
export type RefUnit = {
  role: string;
  name: string;
  fullName: string;
  backendDOMNodeId: number;
  interactive: boolean;
  level?: number;
  frame?: string;
  /** The isolated iframe target the node belongs to; backendDOMNodeId is that process's id. */
  frameTargetId?: string;
};
export type RefRegion = {
  role: string;
  name: string;
  backendDOMNodeId: number;
  start: number;
  end: number;
};

/** collectRefs options; viewport keeps only nodes inside it. */
export type CollectOptions = {
  rootBackendId?: number | null;
  viewport?: Viewport | null;
  clickable?: boolean;
  depth?: number;
};
