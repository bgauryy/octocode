/**
 * Translate ECMAScript `/u` JSON Schema patterns emitted by `cargo-typify`
 * (`::regress::Regex`) into linear-time Rust `::regex::Regex` validators,
 * splitting `allOf` top-level `(?=A)(?=B)` conjunctions into `[::regex::Regex; N]`.
 */

/**
 * ECMA-262 §22.2.2.9 `WhiteSpace` union `LineTerminator` ranges inside `[...]`:
 * includes U+FEFF (BOM) and excludes U+0085 (NEL), matching JS `/\s/u`.
 */
const ECMA_SPACE_RANGES =
  '\\t-\\r \\u{a0}\\u{1680}\\u{2000}-\\u{200a}\\u{2028}\\u{2029}\\u{202f}\\u{205f}\\u{3000}\\u{feff}';

const HEX4 = /^[0-9A-Fa-f]{4}/;

/** Decode a Rust string or raw-string literal into its characters. */
export function parseRustStringLiteral(literal: string): string {
  const raw = /^r(#*)"([\s\S]*)"\1$/.exec(literal);
  if (raw?.[2] !== undefined) return raw[2];
  if (!literal.startsWith('"') || !literal.endsWith('"')) {
    throw new Error(`Unsupported Rust string literal: ${literal}`);
  }
  const inner = literal.slice(1, -1);
  let out = '';
  for (let i = 0; i < inner.length; i += 1) {
    const ch = inner[i]!;
    if (ch !== '\\') {
      out += ch;
      continue;
    }
    i += 1;
    const esc = inner[i];
    if (esc === undefined) break;
    switch (esc) {
      case '\\':
      case '"':
      case "'":
        out += esc;
        break;
      case 'n':
        out += '\n';
        break;
      case 'r':
        out += '\r';
        break;
      case 't':
        out += '\t';
        break;
      case '0':
        out += '\0';
        break;
      case 'x': {
        const hex = inner.slice(i + 1, i + 3);
        out += String.fromCharCode(Number.parseInt(hex, 16));
        i += 2;
        break;
      }
      case 'u': {
        const close = inner.indexOf('}', i + 2);
        const hex = inner.slice(i + 2, close);
        out += String.fromCodePoint(Number.parseInt(hex, 16));
        i = close;
        break;
      }
      default:
        out += esc;
        break;
    }
  }
  return out;
}

/** Encode a string as an ASCII-clean Rust string literal. */
export function encodeRustStringLiteral(value: string): string {
  let out = '"';
  for (const ch of value) {
    const cp = ch.codePointAt(0)!;
    if (ch === '\\') out += '\\\\';
    else if (ch === '"') out += '\\"';
    else if (ch === '\n') out += '\\n';
    else if (ch === '\r') out += '\\r';
    else if (ch === '\t') out += '\\t';
    else if (cp < 0x20 || cp === 0x7f)
      out += `\\x${cp.toString(16).padStart(2, '0')}`;
    else if (cp > 0x7f) out += `\\u{${cp.toString(16)}}`;
    else out += ch;
  }
  return `${out}"`;
}

/**
 * Split a pure top-level lookahead conjunction `(?=A)(?=B)...` (emitted by
 * `cargo-typify` when merging `allOf` string patterns) into `[A, B, ...]`.
 */
export function splitLookaheadConjunction(pattern: string): string[] {
  if (!pattern.startsWith('(?=')) return [pattern];
  const parts: string[] = [];
  let pos = 0;
  while (pos < pattern.length) {
    if (!pattern.startsWith('(?=', pos)) return [pattern];
    pos += 3;
    const start = pos;
    let depth = 1;
    let inClass = false;
    while (pos < pattern.length && depth > 0) {
      const ch = pattern[pos]!;
      if (ch === '\\') {
        pos += 2;
        continue;
      }
      if (inClass) {
        if (ch === ']') inClass = false;
        pos += 1;
        continue;
      }
      if (ch === '[') {
        inClass = true;
        pos += 1;
        continue;
      }
      if (ch === '(') depth += 1;
      else if (ch === ')') {
        depth -= 1;
        if (depth === 0) break;
      }
      pos += 1;
    }
    if (depth !== 0) return [pattern];
    parts.push(pattern.slice(start, pos));
    pos += 1;
  }
  return parts.length > 0 ? parts : [pattern];
}

/**
 * Translate an ECMAScript `/u` pattern (without lookaround) to an equivalent
 * Rust `regex` pattern:
 * - ECMA `\w`/`\W`, `\d`/`\D`, `\b`/`\B` stay ASCII;
 * - ECMA `\s`/`\S` match ECMA `WhiteSpace | LineTerminator` (BOM yes, NEL no);
 * - ECMA `.` excludes `\n`, `\r`, U+2028, U+2029;
 * - `\/` unescapes to `/`, `\uHHHH` normalizes to `\u{HHHH}`;
 * - inside `[...]`, literal `[`, `&`, `~` and non-range `-` are escaped so
 *   `regex-syntax` nested-class and set-operator rules never misfire.
 */
export function ecmaToRustRegex(pattern: string): string {
  let out = '';
  let i = 0;
  while (i < pattern.length) {
    const ch = pattern[i]!;
    if (ch === '.') {
      out += '[^\\n\\r\\u{2028}\\u{2029}]';
      i += 1;
      continue;
    }
    if (ch === '[') {
      const translated = translateCharacterClass(pattern, i);
      out += translated.text;
      i = translated.next;
      continue;
    }
    if (ch === '\\') {
      const escaped = translateOutsideEscape(pattern, i + 1);
      out += escaped.text;
      i = escaped.next;
      continue;
    }
    out += ch;
    i += 1;
  }
  return out;
}

function translateOutsideEscape(
  pattern: string,
  at: number
): { text: string; next: number } {
  const esc = pattern[at];
  if (esc === undefined) return { text: '\\', next: at };
  switch (esc) {
    case 'w':
      return { text: '[A-Za-z0-9_]', next: at + 1 };
    case 'W':
      return { text: '[^A-Za-z0-9_]', next: at + 1 };
    case 'd':
      return { text: '[0-9]', next: at + 1 };
    case 'D':
      return { text: '[^0-9]', next: at + 1 };
    case 's':
      return { text: `[${ECMA_SPACE_RANGES}]`, next: at + 1 };
    case 'S':
      return { text: `[^${ECMA_SPACE_RANGES}]`, next: at + 1 };
    case 'b':
      return { text: '(?-u:\\b)', next: at + 1 };
    case 'B':
      return { text: '(?-u:\\B)', next: at + 1 };
    case '/':
      return { text: '/', next: at + 1 };
    case '0':
      return { text: '\\x00', next: at + 1 };
    case 'u':
      return translateUnicodeEscape(pattern, at);
    default: {
      const cp = pattern.codePointAt(at)!;
      const step = cp > 0xffff ? 2 : 1;
      return { text: `\\${String.fromCodePoint(cp)}`, next: at + step };
    }
  }
}

function translateUnicodeEscape(
  pattern: string,
  at: number
): { text: string; next: number } {
  if (pattern[at + 1] === '{') {
    const close = pattern.indexOf('}', at + 2);
    if (close !== -1) {
      return { text: pattern.slice(at - 1, close + 1), next: close + 1 };
    }
  }
  const four = pattern.slice(at + 1, at + 5);
  if (HEX4.test(four)) {
    return { text: `\\u{${four}}`, next: at + 5 };
  }
  return { text: '\\u', next: at + 1 };
}

function translateCharacterClass(
  pattern: string,
  openIndex: number
): { text: string; next: number } {
  let i = openIndex + 1;
  let negated = false;
  if (pattern[i] === '^') {
    negated = true;
    i += 1;
  }
  if (pattern[i] === ']') {
    return {
      text: negated ? '[\\x00-\\u{10ffff}]' : '[a&&b]',
      next: i + 1,
    };
  }
  let out = negated ? '[^' : '[';
  let canStartRange = false;
  let inRange = false;
  while (i < pattern.length) {
    const ch = pattern[i]!;
    if (ch === ']') {
      out += ']';
      return { text: out, next: i + 1 };
    }
    if (ch === '-') {
      if (canStartRange && !inRange && pattern[i + 1] !== ']') {
        out += '-';
        inRange = true;
        canStartRange = false;
      } else {
        out += '\\-';
        canStartRange = !inRange;
        inRange = false;
      }
      i += 1;
      continue;
    }
    if (ch === '[' || ch === '&' || ch === '~') {
      out += `\\${ch}`;
      canStartRange = !inRange;
      inRange = false;
      i += 1;
      continue;
    }
    if (ch === '\\') {
      const escaped = translateClassEscape(pattern, i + 1);
      out += escaped.text;
      if (escaped.isClassSet) {
        canStartRange = false;
        inRange = false;
      } else {
        canStartRange = !inRange;
        inRange = false;
      }
      i = escaped.next;
      continue;
    }
    const cp = pattern.codePointAt(i)!;
    const step = cp > 0xffff ? 2 : 1;
    out += String.fromCodePoint(cp);
    canStartRange = !inRange;
    inRange = false;
    i += step;
  }
  return { text: out, next: i };
}

function translateClassEscape(
  pattern: string,
  at: number
): { text: string; next: number; isClassSet: boolean } {
  const esc = pattern[at];
  if (esc === undefined) return { text: '\\', next: at, isClassSet: false };
  switch (esc) {
    case 'w':
      return { text: 'A-Za-z0-9_', next: at + 1, isClassSet: true };
    case 'W':
      return { text: '[^A-Za-z0-9_]', next: at + 1, isClassSet: true };
    case 'd':
      return { text: '0-9', next: at + 1, isClassSet: true };
    case 'D':
      return { text: '[^0-9]', next: at + 1, isClassSet: true };
    case 's':
      return { text: ECMA_SPACE_RANGES, next: at + 1, isClassSet: true };
    case 'S':
      return { text: `[^${ECMA_SPACE_RANGES}]`, next: at + 1, isClassSet: true };
    case 'p':
    case 'P': {
      if (pattern[at + 1] === '{') {
        const close = pattern.indexOf('}', at + 2);
        if (close !== -1) {
          return {
            text: pattern.slice(at - 1, close + 1),
            next: close + 1,
            isClassSet: true,
          };
        }
      }
      return { text: `\\${esc}`, next: at + 1, isClassSet: true };
    }
    case 'b':
      return { text: '\\x08', next: at + 1, isClassSet: false };
    case '/':
      return { text: '/', next: at + 1, isClassSet: false };
    case '0':
      return { text: '\\x00', next: at + 1, isClassSet: false };
    case 'x':
      return {
        text: pattern.slice(at - 1, at + 3),
        next: Math.min(at + 3, pattern.length),
        isClassSet: false,
      };
    case 'u': {
      const uni = translateUnicodeEscape(pattern, at);
      return { ...uni, isClassSet: false };
    }
    default: {
      const cp = pattern.codePointAt(at)!;
      const step = cp > 0xffff ? 2 : 1;
      return {
        text: `\\${String.fromCodePoint(cp)}`,
        next: at + step,
        isClassSet: false,
      };
    }
  }
}

const STATIC_PATTERN_IN_FN =
  /static\s+PATTERN\s*:\s*::\s*std\s*::\s*sync\s*::\s*LazyLock\s*<\s*::\s*regress\s*::\s*Regex\s*>\s*=\s*::\s*std\s*::\s*sync\s*::\s*LazyLock\s*::\s*new\s*\(\s*\|\|\s*\{?\s*::\s*regress\s*::\s*Regex\s*::\s*new\s*\(\s*("(?:\\.|[^"\\])*"|r(#*)"[\s\S]*?"\2)\s*,?\s*\)\s*\.\s*unwrap\s*\(\s*\)\s*\}?\s*,?\s*\)\s*;([\s\S]*?)(?=\n\s*\})/g;

const BARE_REGRESS_NEW =
  /::\s*regress\s*::\s*Regex\s*::\s*new\s*\(\s*("(?:\\.|[^"\\])*"|r(#*)"[\s\S]*?"\2)\s*,?\s*\)/g;

const PATTERN_FIND_IS_NONE =
  /PATTERN\s*\.\s*find\s*\(([^)]+)\)\s*\.\s*is_none\s*\(\s*\)/g;

/**
 * Rewrite `cargo-typify`'s `::regress::Regex` validators into `::regex::Regex`
 * (or `[::regex::Regex; N]` for `allOf` lookahead conjunctions) with ECMA `/u`
 * pattern semantics preserved.
 */
export function unicodePatterns(generated: string): string {
  const withStatics = generated.replace(
    STATIC_PATTERN_IN_FN,
    (_full, literal: string, _hashes: string, tail: string) => {
      const parts = splitLookaheadConjunction(
        parseRustStringLiteral(literal)
      ).map(part => encodeRustStringLiteral(ecmaToRustRegex(part)));
      if (parts.length === 1) {
        const rewrittenTail = tail.replace(
          PATTERN_FIND_IS_NONE,
          '!PATTERN.is_match($1)'
        );
        return `static PATTERN: ::std::sync::LazyLock<::regex::Regex> =\n            ::std::sync::LazyLock::new(|| ::regex::Regex::new(${parts[0]}).unwrap());${rewrittenTail}`;
      }
      const items = parts
        .map(part => `::regex::Regex::new(${part}).unwrap()`)
        .join(', ');
      const rewrittenTail = tail.replace(
        PATTERN_FIND_IS_NONE,
        '!PATTERN.iter().all(|pattern| pattern.is_match($1))'
      );
      return `static PATTERN: ::std::sync::LazyLock<[::regex::Regex; ${parts.length}]> =\n            ::std::sync::LazyLock::new(|| [${items}]);${rewrittenTail}`;
    }
  );
  const withBare = withStatics
    .replace(BARE_REGRESS_NEW, (_full, literal: string) => {
      const parts = splitLookaheadConjunction(
        parseRustStringLiteral(literal)
      ).map(part => encodeRustStringLiteral(ecmaToRustRegex(part)));
      return parts.length === 1
        ? `::regex::Regex::new(${parts[0]})`
        : `[${parts.map(part => `::regex::Regex::new(${part}).unwrap()`).join(', ')}]`;
    })
    .replace(PATTERN_FIND_IS_NONE, '!PATTERN.is_match($1)');
  if (/::\s*regress\b/.test(withBare)) {
    throw new Error('Unrewritten ::regress reference in generated Rust');
  }
  return withBare;
}
