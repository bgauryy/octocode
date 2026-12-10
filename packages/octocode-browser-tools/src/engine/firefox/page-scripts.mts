// Page-side scripts run through script.callFunction. Each is a function declaration taking one JSON string
// of parameters (and elements as BiDi shared references) so values never get spliced into code.
import { CHOOSE_SELECTOR_SOURCE } from '../action-cache.mjs';

/** Shared helpers: implicit ARIA role, accessible name, visibility. Prepended to every script that needs them. */
const LIB = `
const collapse = s => String(s ?? '').replace(/\\s+/g, ' ').trim();
const IMPLICIT = { a: el => el.hasAttribute('href') ? 'link' : null, button: () => 'button', summary: () => 'button',
  textarea: () => 'textbox', select: el => el.multiple || el.size > 1 ? 'listbox' : 'combobox', option: () => 'option',
  h1: () => 'heading', h2: () => 'heading', h3: () => 'heading', h4: () => 'heading', h5: () => 'heading', h6: () => 'heading',
  img: el => el.getAttribute('alt') === '' ? 'presentation' : 'img', nav: () => 'navigation', main: () => 'main',
  header: () => 'banner', footer: () => 'contentinfo', aside: () => 'complementary', ul: () => 'list', ol: () => 'list',
  li: () => 'listitem', table: () => 'table', form: el => el.getAttribute('aria-label') || el.getAttribute('aria-labelledby') ? 'form' : null,
  dialog: () => 'dialog', progress: () => 'progressbar', details: () => 'group', article: () => 'article',
  section: el => el.getAttribute('aria-label') || el.getAttribute('aria-labelledby') ? 'region' : null,
  input: el => ({ button: 'button', submit: 'button', reset: 'button', image: 'button', checkbox: 'checkbox', radio: 'radio',
    range: 'slider', number: 'spinbutton', search: 'searchbox', hidden: null }[(el.getAttribute('type') || 'text').toLowerCase()] ?? 'textbox') };
const roleOf = el => {
  const explicit = collapse(el.getAttribute('role')).split(' ')[0];
  if (explicit) return explicit;
  const implicit = IMPLICIT[el.localName]?.(el);
  if (implicit) return implicit;
  return el.isContentEditable && el.getAttribute('contenteditable') !== null ? 'textbox' : '';
};
const textOf = el => collapse(el.innerText ?? el.textContent);
const nameOf = el => {
  const by = el.getAttribute('aria-labelledby');
  if (by) {
    const text = by.split(/\\s+/).map(id => document.getElementById(id)).filter(Boolean).map(textOf).join(' ');
    if (collapse(text)) return collapse(text);
  }
  const label = collapse(el.getAttribute('aria-label'));
  if (label) return label;
  if (el.labels && el.labels.length) {
    const text = [...el.labels].map(textOf).join(' ');
    if (collapse(text)) return collapse(text);
  }
  const type = (el.getAttribute('type') || '').toLowerCase();
  if (el.localName === 'input' && ['button', 'submit', 'reset'].includes(type))
    return collapse(el.value) || (type === 'submit' ? 'Submit' : type === 'reset' ? 'Reset' : '');
  if (el.localName === 'img' || (el.localName === 'input' && type === 'image')) return collapse(el.getAttribute('alt'));
  if (el.localName === 'fieldset') return collapse(el.querySelector('legend')?.textContent);
  if (el.localName === 'table') return collapse(el.querySelector('caption')?.textContent);
  const role = roleOf(el);
  if (['button', 'link', 'heading', 'option', 'tab', 'menuitem', 'checkbox', 'radio', 'switch', 'listitem', 'cell', 'row'].includes(role)) {
    const text = textOf(el);
    if (text) return text;
  }
  return collapse(el.getAttribute('title')) || collapse(el.getAttribute('placeholder'));
};
const visible = el => {
  if (!el.isConnected) return false;
  const style = getComputedStyle(el);
  if (style.display === 'none' || style.visibility === 'hidden') return false;
  const box = el.getBoundingClientRect();
  return box.width > 0 && box.height > 0;
};
const walk = (root, out) => {
  for (const el of root.querySelectorAll('*')) {
    out.push(el);
    if (el.shadowRoot) walk(el.shadowRoot, out);
  }
  return out;
};
const allElements = () => walk(document, []);
`;

const wrap = (params: string, body: string) =>
  `function(${params}) { const P = JSON.parse(arguments[arguments.length - 1]); ${LIB} ${body} }`;

/** Elements whose role and accessible name match P.role / P.name (P.exact: exact name only). Arguments: params. */
export const FIND_BY_ROLE_NAME = wrap(
  'params',
  `const want = P.name == null ? null : collapse(P.name);
   const lower = want == null ? null : want.toLowerCase();
   const all = allElements().filter(el => (!P.role || roleOf(el) === P.role) && visible(el));
   const exact = want == null ? all : all.filter(el => nameOf(el) === want);
   if (exact.length || P.exact || want == null) return { matches: exact, how: 'exact' };
   return { matches: all.filter(el => nameOf(el).toLowerCase().includes(lower)), how: 'substring' };`
);

/** Whether the referenced element is attached and visible. Arguments: element, params. */
export const ELEMENT_STATE = wrap(
  'el, params',
  `return { connected: el.isConnected, visible: visible(el), disabled: !!el.disabled, tag: el.localName,
    role: roleOf(el), name: nameOf(el), checked: 'checked' in el ? !!el.checked : null, inputType: String(el.type ?? '') };`
);

/** Scrolls the element to the viewport center. Arguments: element, params. */
export const SCROLL_INTO_VIEW = wrap(
  'el, params',
  `el.scrollIntoView({ block: 'center', inline: 'center' }); return true;`
);

export const FOCUS = wrap(
  'el, params',
  `el.scrollIntoView({ block: 'center', inline: 'center' }); el.focus(); return document.activeElement === el || el.contains(document.activeElement);`
);

/** Sets a field's value the way typing would: native setter plus input and change events. */
export const FILL = wrap(
  'el, params',
  `el.scrollIntoView({ block: 'center', inline: 'center' });
   el.focus();
   const text = String(P.value ?? '');
   if (el.isContentEditable && !('value' in el)) { el.textContent = text; }
   else if ('value' in el) {
     const proto = el.localName === 'textarea' ? HTMLTextAreaElement.prototype : el.localName === 'select' ? HTMLSelectElement.prototype : HTMLInputElement.prototype;
     const setter = Object.getOwnPropertyDescriptor(proto, 'value')?.set;
     if (setter) setter.call(el, text); else el.value = text;
   } else throw new Error('Element is not fillable: <' + el.localName + '>');
   el.dispatchEvent(new Event('input', { bubbles: true }));
   el.dispatchEvent(new Event('change', { bubbles: true }));
   return el.value ?? el.textContent;`
);

export const SELECT_OPTION = wrap(
  'el, params',
  `if (el.localName !== 'select') throw new Error('select needs a <select>, got <' + el.localName + '>');
   const want = String(P.value);
   const options = [...el.options];
   const hit = options.find(o => o.value === want) ?? options.find(o => collapse(o.textContent) === collapse(want));
   if (!hit) throw new Error('No option matches ' + JSON.stringify(want) + '; options: ' + options.map(o => JSON.stringify(o.value || collapse(o.textContent))).join(', '));
   el.value = hit.value;
   el.dispatchEvent(new Event('input', { bubbles: true }));
   el.dispatchEvent(new Event('change', { bubbles: true }));
   return hit.value;`
);

export const SCROLL_PAGE = wrap(
  'params',
  `const v = P.value;
   if (v === 'top') window.scrollTo(0, 0);
   else if (v === 'bottom') window.scrollTo(0, document.documentElement.scrollHeight);
   else if (v === 'up') window.scrollBy(0, -window.innerHeight);
   else window.scrollBy(0, typeof v === 'number' ? v : v === undefined || v === 'down' ? window.innerHeight : Number(v));
   return { scrollY: window.scrollY };`
);

/** Extraction: rows of fields for every element matching the CSS selector. */
export const EXTRACT = wrap(
  'params',
  `const rows = [...document.querySelectorAll(P.selector)].map(el => Object.fromEntries(P.fields.map(field => [field,
     field === 'text' ? (el.innerText || el.textContent || '')
     : field === 'html' ? el.innerHTML
     : field === 'href' ? (el.href || el.getAttribute('href') || null)
     : field === 'src' ? (el.src || el.getAttribute('src') || null)
     : field === 'value' ? (el.value ?? el.getAttribute('value') ?? null)
     : field === 'role' ? (roleOf(el) || null)
     : field === 'name' ? (nameOf(el) || null)
     : el.getAttribute(field)])));
   return { rows, url: location.href, title: document.title };`
);

/** The page state a wait condition reads. */
export const PAGE_STATE = wrap(
  'params',
  `const text = document.body ? document.body.innerText : '';
   const out = { url: location.href, path: location.pathname, ready: document.readyState, textHit: P.text == null ? null : text.includes(P.text) };
   if (P.selector) { const el = document.querySelector(P.selector); out.selector = !!el && visible(el); }
   return out;`
);

/** Snapshot: interactive and named elements in document order with role, name and state. */
export const SNAPSHOT = wrap(
  'params',
  `const INTERACTIVE = new Set(['link','button','textbox','searchbox','checkbox','radio','combobox','listbox','slider','spinbutton','option','tab','menuitem','switch']);
   const NAMED = new Set(['heading','img','navigation','main','banner','contentinfo','complementary','form','region','dialog','table','list','article','progressbar','group']);
   const rows = [];
   for (const el of allElements()) {
     const role = roleOf(el);
     if (!role || role === 'presentation' || !visible(el)) continue;
     const name = nameOf(el);
     if (!INTERACTIVE.has(role) && !(NAMED.has(role) && name)) continue;
     const state = [];
     if (el.disabled) state.push('disabled');
     if ('checked' in el && (role === 'checkbox' || role === 'radio' || role === 'switch') && el.checked) state.push('checked');
     if (role === 'heading') state.push('level=' + (el.localName.match(/^h(\\d)$/)?.[1] ?? el.getAttribute('aria-level') ?? ''));
     rows.push({ el, role, name: name.slice(0, 160), tag: el.localName, href: P.urls && el.localName === 'a' ? el.href : null, state });
   }
   return { rows, title: document.title, url: location.href, viewport: { w: window.innerWidth, h: window.innerHeight } };`
);

/** What an act would touch: the element, its text and the fields of its form (password values masked). Arguments: element, params. */
export const PREVIEW = wrap(
  'el, params',
  `const form = el.form ?? el.closest('form');
   const fields = form ? [...form.elements].filter(f => f.name || f.id).slice(0, 50).map(f => {
     const type = (f.getAttribute('type') || f.localName).toLowerCase();
     const value = type === 'password' ? '[REDACTED]' : f.type === 'checkbox' || f.type === 'radio' ? String(!!f.checked) : String(f.value ?? '').slice(0, 200);
     return { name: f.name || f.id, type, value };
   }) : [];
   return { tag: el.localName, role: roleOf(el), name: nameOf(el), text: textOf(el).slice(0, 200), formFields: fields };`
);

/** The element's tag and a stable unique selector ('' when none is unique or it lives in a shadow tree). Arguments: element, params. */
export const DESCRIBE_FOR_CACHE = wrap(
  'el, params',
  `const choose = ${CHOOSE_SELECTOR_SOURCE};
   const doc = el.ownerDocument;
   const selector = el.getRootNode() === doc && !doc.defaultView.frameElement
     ? choose(el, s => { try { return doc.querySelectorAll(s).length; } catch { return 0; } }, CSS.escape) : '';
   return { selector, tag: el.localName, role: roleOf(el), name: nameOf(el), origin: location.origin };`
);
