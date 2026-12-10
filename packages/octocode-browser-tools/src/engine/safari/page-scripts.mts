// Page-side scripts for Safari. The shared ones come from the Firefox engine (function declarations taking an optional
// element and one JSON string of parameters); the extras here follow the same convention.
export {
  ELEMENT_STATE,
  EXTRACT,
  FILL,
  FIND_BY_ROLE_NAME,
  FOCUS,
  PAGE_STATE,
  SCROLL_INTO_VIEW,
  SCROLL_PAGE,
  SELECT_OPTION,
  SNAPSHOT,
} from '../firefox/page-scripts.mjs';
import { SNAPSHOT } from '../firefox/page-scripts.mjs';

/** What a form control sits in, without secrets: role facts, bounds and the form's fields (secret values redacted). Arguments: element, params. */
export const ELEMENT_PREVIEW = `function(el, params) {
  const form = el.form || el.closest('form');
  const label = f => ((f.labels && f.labels[0] && f.labels[0].innerText) || f.getAttribute('aria-label') || f.getAttribute('placeholder') || '').trim().slice(0, 100);
  const skip = ['button', 'submit', 'reset', 'image', 'fieldset', 'object', 'output'];
  const fields = form ? [...form.elements]
    .filter(f => (f.name || f.id) && !skip.includes(f.type || f.localName))
    .slice(0, 20)
    .map(f => {
      const name = f.name || f.id;
      const type = f.type || f.localName;
      const secret = type === 'password' || /pass|secret|token|cvv|cvc/i.test(name);
      const value = type === 'checkbox' || type === 'radio' ? String(f.checked) : String(f.value ?? '');
      return { name, label: label(f), type, value: secret ? '[REDACTED]' : value.slice(0, 200) };
    }) : [];
  const box = el.getBoundingClientRect();
  return { bounds: { x: box.x, y: box.y, width: box.width, height: box.height }, formFields: fields };
}`;

/** The input type of an element ('' when it is no input). Arguments: element, params. */
export const INPUT_KIND = `function(el, params) {
  return el.localName === 'input' ? (el.getAttribute('type') || 'text').toLowerCase() : '';
}`;

/**
 * Snapshot narrowed by P.root (a CSS selector, or the first argument element), P.depth (nesting of listed elements,
 * 1 = top level) and P.text (characters of the region's text to return). Arguments: [root element,] params.
 */
export const SNAPSHOT_VIEW = `function(params) {
  const P = JSON.parse(arguments[arguments.length - 1]);
  const base = (${SNAPSHOT}).apply(this, arguments);
  let root = arguments.length > 1 ? arguments[0] : null;
  if (!root && P.root) {
    root = document.querySelector(P.root);
    if (!root) throw new Error('SNAPSHOT_ROOT selector ' + JSON.stringify(P.root) + ' matched nothing');
  }
  let rows = base.rows;
  if (root) rows = rows.filter(row => root.contains(row.el));
  if (P.depth > 0) {
    const set = new Set(rows.map(row => row.el));
    rows = rows.filter(row => {
      let depth = 1;
      for (let node = row.el.parentElement; node && node !== root; node = node.parentElement) if (set.has(node)) depth++;
      return depth <= P.depth;
    });
  }
  const scope = root || document.body;
  const text = P.text > 0 && scope ? String(scope.innerText || '') : null;
  return { ...base, rows, text };
}`;
