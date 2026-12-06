// Advanced input uses native CDP commands and caller-observed viewport coordinates.
// Option selection is the one DOM mutation here: CDP has no select-options command.
import type { FlowDefinition, ParamDefinition } from './flow-types.mjs';
import { ACTIONABILITY_HELPERS_JS } from '../dom-actionability.mjs';
import { ref } from './fragment.mjs';

const coordinateParams: Record<string, ParamDefinition> = {
  x: {
    type: 'number',
    required: true,
    min: 0,
    description:
      'Observed horizontal coordinate in CSS pixels from the main-frame viewport origin',
  },
  y: {
    type: 'number',
    required: true,
    min: 0,
    description:
      'Observed vertical coordinate in CSS pixels from the main-frame viewport origin',
  },
};
const modifiers: ParamDefinition = {
  type: 'number',
  default: 0,
  min: 0,
  max: 15,
  description:
    'CDP integer modifier mask: Alt=1, Control=2, Meta=4, Shift=8; combine by addition',
};
const point = { x: '{{x}}', y: '{{y}}' };
const COORDINATES =
  'Coordinates must come from the current page screenshot or native DOM geometry. These raw input commands do not resolve a selector or perform act actionability checks; observe the intended target before dispatch.';
const POSTCONDITION =
  'A native command acknowledgment confirms Chrome accepted the command, not the application outcome. Pass successText to wait for an application marker, or append a specific assert/wait to plan.steps returned by flow show.';
const cdp = (method: string, params: Record<string, unknown>) => ({
  op: 'cdp',
  method,
  params,
  acknowledge: '{{acknowledge}}',
});
function inputFlow(
  name: string,
  description: string,
  params: Record<string, ParamDefinition>,
  steps: Record<string, unknown>[],
  expects: string[]
): FlowDefinition {
  // Observed page labels can transform or clip a secret, beyond exact-value
  // redaction. Do not automatically collect the page after secret-bearing input.
  const hasSecrets = Object.values(params).some(param => param.secret);
  return {
    name,
    area: 'input',
    sensitive: true,
    description,
    params: {
      ...params,
      acknowledge: {
        type: 'boolean',
        required: true,
        description: 'Must be true: confirms this input is intended',
      },
      successText: {
        type: 'string',
        description:
          'Application text to wait for after input (optional); use a unique outcome marker',
      },
    },
    plan: {
      steps: [
        ...steps,
        { op: 'wait', value: '{{successText}}' },
        ...(hasSecrets ? [] : [{ op: 'snapshot' }]),
      ],
    },
    expects: [
      ...expects,
      POSTCONDITION,
      hasSecrets
        ? 'No automatic snapshot follows secret input: page labels can transform the secret beyond exact-value redaction. Append a deliberate observation after checking what the application exposes.'
        : 'A final page snapshot returns accessible controls and refs from the target root. Inline frame scope applies to cdp/act/wait steps, not snapshot; inspect a frame through its returned selection evidence or explicit Accessibility.getFullAXTree. When composing several flows, keep one final snapshot.',
    ],
  };
}

const pointerClick = inputFlow(
  'pointer-click',
  'Native left, right, middle, back or forward click with modifiers at an observed viewport point.',
  {
    ...coordinateParams,
    button: {
      type: 'string',
      default: 'left',
      enum: ['left', 'right', 'middle', 'back', 'forward'],
      description: 'Mouse button to press and release',
    },
    modifiers,
  },
  [
    cdp('Input.dispatchMouseEvent', {
      type: 'mouseMoved',
      ...point,
      button: 'none',
      buttons: 0,
      modifiers: '{{modifiers}}',
    }),
    // Chrome derives the pressed-button flag from button. Do not require the caller
    // to supply a second, potentially contradictory buttons bitmask.
    cdp('Input.dispatchMouseEvent', {
      type: 'mousePressed',
      ...point,
      button: '{{button}}',
      clickCount: 1,
      modifiers: '{{modifiers}}',
    }),
    cdp('Input.dispatchMouseEvent', {
      type: 'mouseReleased',
      ...point,
      button: '{{button}}',
      buttons: 0,
      clickCount: 1,
      modifiers: '{{modifiers}}',
    }),
  ],
  [
    COORDINATES,
    'The selected mouse button is pressed and released once. Right/middle clicks may open browser UI or a new target; inspect the resulting targets and state.',
  ]
);

const wheel = inputFlow(
  'wheel',
  'Native horizontal and vertical wheel input at an observed viewport point.',
  {
    ...coordinateParams,
    deltaX: {
      type: 'number',
      default: 0,
      description:
        'Horizontal wheel delta in CSS pixels; positive scrolls right',
    },
    deltaY: {
      type: 'number',
      default: 0,
      description: 'Vertical wheel delta in CSS pixels; positive scrolls down',
    },
    modifiers,
  },
  [
    cdp('Input.dispatchMouseEvent', {
      type: 'mouseWheel',
      ...point,
      button: 'none',
      buttons: 0,
      deltaX: '{{deltaX}}',
      deltaY: '{{deltaY}}',
      modifiers: '{{modifiers}}',
    }),
  ],
  [
    COORDINATES,
    'Chrome receives both signed deltas unchanged. A page may cancel wheel events or be at its scroll boundary; inspect the resulting scroll position.',
  ]
);

const touchTap = inputFlow(
  'touch-tap',
  'Native touch tap at an observed viewport point.',
  {
    ...coordinateParams,
    duration: {
      type: 'number',
      min: 0,
      description:
        'Tap duration in milliseconds (optional; Chrome supplies its default)',
    },
  },
  [
    cdp('Input.synthesizeTapGesture', {
      ...point,
      duration: '{{duration}}',
      tapCount: 1,
      gestureSourceType: 'touch',
    }),
  ],
  [
    COORDINATES,
    'Chrome completes a single touch tap; the page decides its resulting behavior.',
  ]
);

const touchScroll = inputFlow(
  'touch-scroll',
  'Native touch scrolling along either axis from an observed viewport point.',
  {
    ...coordinateParams,
    xDistance: {
      type: 'number',
      default: 0,
      description:
        'Native gesture horizontal distance in CSS pixels; positive scrolls left',
    },
    yDistance: {
      type: 'number',
      default: 0,
      description:
        'Native gesture vertical distance in CSS pixels; positive scrolls up',
    },
    speed: {
      type: 'number',
      min: 0,
      description:
        'Gesture speed in CSS pixels per second (optional; Chrome validates the supported value)',
    },
  },
  [
    cdp('Input.synthesizeScrollGesture', {
      ...point,
      xDistance: '{{xDistance}}',
      yDistance: '{{yDistance}}',
      speed: '{{speed}}',
      gestureSourceType: 'touch',
    }),
  ],
  [
    COORDINATES,
    'Chrome completes the requested touch scroll gesture. Native gesture distance signs differ from wheel delta signs.',
  ]
);

const touchPinch = inputFlow(
  'touch-pinch',
  'Native touch pinch around an observed viewport point.',
  {
    ...coordinateParams,
    scaleFactor: {
      type: 'number',
      required: true,
      min: 0,
      description:
        'Scale factor: greater than 1 zooms in, less than 1 zooms out; Chrome requires a positive value',
    },
    relativeSpeed: {
      type: 'number',
      min: 0,
      description:
        'Relative pointer speed in CSS pixels per second (optional; Chrome validates the supported value)',
    },
  },
  [
    cdp('Input.synthesizePinchGesture', {
      ...point,
      scaleFactor: '{{scaleFactor}}',
      relativeSpeed: '{{relativeSpeed}}',
      gestureSourceType: 'touch',
    }),
  ],
  [
    COORDINATES,
    'Chrome completes the pinch gesture; page viewport settings may restrict zoom. Inspect visualViewport scale or the application state.',
  ]
);

const imeInput = inputFlow(
  'ime-input',
  'Focus one editable target through act, then compose and commit text through native IME input.',
  {
    selector: {
      type: 'string',
      required: true,
      description:
        'Exact CSS selector of the editable target; act refuses ambiguous, disabled or unfocusable targets',
    },
    text: {
      type: 'string',
      required: true,
      secret: true,
      description:
        'Text to compose and commit; passed as data and redacted from flow output',
    },
    selectionStart: {
      type: 'number',
      default: 0,
      min: 0,
      description:
        'Selection start within the composition in UTF-16 code units; Chrome validates the range',
    },
    selectionEnd: {
      type: 'number',
      default: 0,
      min: 0,
      description:
        'Selection end within the composition in UTF-16 code units; Chrome validates the range',
    },
  },
  [
    { op: 'act', action: 'focus', selector: '{{selector}}' },
    cdp('Input.imeSetComposition', {
      text: '{{text}}',
      selectionStart: '{{selectionStart}}',
      selectionEnd: '{{selectionEnd}}',
    }),
    cdp('Input.insertText', { text: '{{text}}' }),
  ],
  [
    'Focus is verified before IME input. Chrome composes and commits the supplied text in the focused editable element; inspect its final value because application handlers can alter or reject it.',
  ]
);

const dropFile = inputFlow(
  'drop-file',
  'Drop one local file through the native drag lifecycle at an observed viewport point.',
  {
    ...coordinateParams,
    file: {
      type: 'string',
      required: true,
      description:
        'Path to one existing file on the machine running Chrome; use upload for a native file input',
    },
  },
  ['dragEnter', 'dragOver', 'drop'].map(type =>
    cdp('Input.dispatchDragEvent', {
      type,
      ...point,
      data: { items: [], files: ['{{file}}'], dragOperationsMask: 1 },
    })
  ),
  [
    COORDINATES,
    'Chrome dispatches dragEnter, dragOver and drop with one file and copy semantics. The page must accept the drop; verify its uploaded-file or completion state.',
    'A drop the page does not handle makes Chrome open the file in a tab: run tabs afterwards and select the intended tab with connection.target',
  ]
);

// There is no native CDP select-options setter. Resolve the select through DOM
// identity, then perform one shared actionability-checked DOM mutation. Strings
// remain call arguments, never interpolated executable source.
const SELECT_OPTIONS = `function(nodeIds, optionSelector) {
  ${ACTIONABILITY_HELPERS_JS}
  if (!Array.isArray(nodeIds) || nodeIds.length !== 1) throw new Error('Selector is ambiguous: expected exactly one select');
  if (!this.isConnected || this.localName !== 'select') throw new Error('Target is not a connected select');
  if (isDisabled(this)) throw new Error('Select is disabled or inert');
  if (!isVisible(this)) throw new Error('Select is not visible');
  const wanted = [...this.querySelectorAll(optionSelector)];
  if (!wanted.length) throw new Error('Option selector matched no options');
  if (wanted.some(option => option.localName !== 'option' || option.closest('select') !== this)) throw new Error('Option selector must match only options of this select');
  if (!this.multiple && wanted.length > 1) throw new Error('Select does not support multiple options');
  if (wanted.some(option => isDisabled(option))) throw new Error('Option selection contains a disabled or inert option');
  const chosen = new Set(wanted);
  const options = [...this.options];
  const changed = options.some(option => option.selected !== chosen.has(option));
  if (changed) {
    for (const option of options) option.selected = chosen.has(option);
    this.dispatchEvent(new Event('input', { bubbles: true }));
    this.dispatchEvent(new Event('change', { bubbles: true }));
  }
  const actual = [...this.selectedOptions];
  const describe = option => ({ value: option.value, label: option.label.trim() });
  if (!this.isConnected || actual.length !== wanted.length || actual.some(option => !chosen.has(option)))
    throw new Error('VERIFY_MISMATCH: inspect expected and actual selection ' + JSON.stringify({ expected: wanted.map(describe), actual: actual.map(describe) }));
  return { verified: true, changed, trusted: false, selectedOptions: actual.map(describe) };
}`;

const selectOptions = inputFlow(
  'select-options',
  'Select one or more native options using a CSS option selector, with exact post-event verification. Events are synthetic.',
  {
    selector: {
      type: 'string',
      required: true,
      description:
        'CSS selector matching exactly one visible native select in the current document',
    },
    optionSelector: {
      type: 'string',
      required: true,
      description:
        'CSS selector matching at least one enabled option inside the select, e.g. option[value="a"], option[value="b"]',
    },
  },
  [
    { op: 'cdp', method: 'DOM.getDocument', params: { depth: 0 } },
    {
      op: 'cdp',
      method: 'DOM.querySelectorAll',
      params: { nodeId: ref(1, '/root/nodeId'), selector: '{{selector}}' },
    },
    {
      op: 'cdp',
      method: 'DOM.resolveNode',
      params: { nodeId: ref(2, '/nodeIds/0') },
    },
    cdp('Runtime.callFunctionOn', {
      objectId: ref(3, '/object/objectId'),
      functionDeclaration: SELECT_OPTIONS,
      arguments: [
        { value: ref(2, '/nodeIds') },
        { value: '{{optionSelector}}' },
      ],
      returnByValue: true,
    }),
    {
      op: 'cdp',
      method: 'Runtime.releaseObject',
      params: { objectId: ref(3, '/object/objectId') },
    },
  ],
  [
    'The full desired option set is validated before changing state. Exact selected option identities are checked after synthetic input/change handlers return; a mismatch fails with expected and actual selection.',
    'Native DOM lookup is scoped to the selected document, including an explicit frame or target session. Shadow-root selectors remain unsupported; use act with an observed ref for those controls.',
  ]
);

export const inputFlows = [
  pointerClick,
  wheel,
  touchTap,
  touchScroll,
  touchPinch,
  imeInput,
  dropFile,
  selectOptions,
];
