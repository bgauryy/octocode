// Reduces tool reply rows to a set of evidence items, so two builds can be compared on what they returned and
// not on how they wrapped it (README.md#replay).
import { isRecord } from './lib.mjs';

/** Reply fields that carry no evidence: continuations, advice, paging bookkeeping and values that differ per run. */
export const ENVELOPE_KEYS = ['next', 'hints', 'related', 'rowPart', 'pagination', 'index', 'reused', 'clonedAt', 'expiresAt', 'replayed', 'clientWaits'];

/**
 * A numbered row in either form a build writes: the tab gutter of earlier builds (`12\ttext`) or the `grep -n -C`
 * marks (`12:text` a selected or hit line, `12-text` a context line). The text after the mark is the line's own.
 */
const NUMBERED = /^(\d+)([\t:-])(.*)$/s;
/** An outline head row stating its declaration's span: `12-40\ttext` or `12-40:text` (an outline has no context rows). */
const SPAN = /^(\d+)-(\d+)[\t:](.*)$/s;
/** A declaration string: `<line>:<indent><kind>[ <name>][ (<tags>)]` (tab or `:` gutter). */
const DECLARATION = /^(\d+)[\t:] *(\S+)(?: (.*?))??(?: \(([^()]*)\))?$/s;
/** The marker line that opens a read's lead block (closed by `--`), whose rows are outline or hit rows. */
const LEAD = /^\[(?:outline|outline: top level|hits)\]$/;

/** The tag words a declaration string states, in order (`end N` first). */
const DECLARATION_TAG = /^(?:end|doc|start|col|members|exported|as|parent|path|test|more)\b/;

/**
 * A declaration string in the gutter build's form: the one-grammar build writes a declaration over several lines as
 * `A-B:kind name (tags)` and leaves out an end equal to its line; the gutter build wrote `A:kind name (end B, tags)`.
 * Both read as `A:kind name (end B, tags)` with `end A` dropped. Any other text is returned as it is.
 */
export function canonicalDeclaration(text) {
  if (text.includes('\n')) return text;
  const span = /^(\d+)-(\d+):(.*)$/s.exec(text);
  let [line, body, end] = span && Number(span[2]) > Number(span[1]) ? [span[1], span[3], span[2]] : [];
  if (!span || line === undefined) {
    const plain = /^(\d+)([\t:])(.*)$/s.exec(text);
    if (!plain) return text;
    [, line, , body] = plain;
  }
  const group = / \(([^()]*)\)$/.exec(body);
  let tags = group && group[1].split(', ').every(tag => DECLARATION_TAG.test(tag)) ? group[1].split(', ') : [];
  if (tags.length) body = body.slice(0, group.index);
  if (end !== undefined) tags = [`end ${end}`, ...tags];
  tags = tags.filter(tag => tag !== `end ${line}`);
  return `${line}:${body}${tags.length ? ` (${tags.join(', ')})` : ''}`;
}

/** The tag words a hit string states (localSearch, astSearch, lspSearch). */
const HIT_TAG = /^(?:in|declares|to|col|endcol|count|lines|role|at|through|source|more)\b/;

/** `value` as compact JSON with every object's keys sorted: one spelling for a `more` group whatever order built it. */
const sortedJson = value => JSON.stringify(value, (_, item) => (isRecord(item) ? Object.fromEntries(Object.entries(item).sort(([a], [b]) => (a < b ? -1 : a > b ? 1 : 0))) : item));

/** A tag group's `more {json}` re-spelled with sorted keys; any other tag as it is. */
const sortedMore = tag => {
  if (!tag.startsWith('more {')) return tag;
  try {
    return `more ${sortedJson(JSON.parse(tag.slice(5)))}`;
  } catch {
    return tag;
  }
};

/** A declaration a call site dispatches through, or the parent a call edge hangs from: `NAME at [PATH:]N`. */
const placeText = place =>
  isRecord(place) && typeof place.symbolName === 'string' && Number.isSafeInteger(place.line) && Object.keys(place).every(key => ['symbolName', 'line', 'path'].includes(key))
    ? `${place.symbolName} at ${typeof place.path === 'string' ? `${place.path}:` : ''}${place.line}`
    : undefined;

/** Sites stating only line and column, as `L:C|L`. */
const positionsText = sites =>
  Array.isArray(sites) && sites.length && sites.every(site => isRecord(site) && Number.isSafeInteger(site.line) && Object.keys(site).every(key => key === 'line' || key === 'column'))
    ? sites.map(site => (site.column === undefined ? `${site.line}` : `${site.line}:${site.column}`)).join('|')
    : undefined;

/** The tags of `fields` past what a string states in its gutter and body, in the order the given words list them, `more` last. */
function tagsOf(fields, words) {
  const tags = [];
  const stated = new Set();
  for (const [word, key, spell] of words) {
    if (fields[key] === undefined) continue;
    const text = spell(fields[key], fields);
    if (text === undefined) continue;
    tags.push(text === '' ? word : `${word} ${text}`);
    stated.add(key);
  }
  return { tags, stated };
}

const numbersText = value => (Number.isSafeInteger(value) ? `${value}` : Array.isArray(value) && value.length && value.every(Number.isSafeInteger) ? value.join('|') : undefined);
const wordText = value => (typeof value === 'string' && /^[A-Za-z0-9._-]+$/.test(value) ? value : undefined);

/** The hit-string tag words (native `symbol_outline/hits.rs`), each with its field and spelling. */
const HIT_WORDS = [
  ['in', 'enclosing', numbersText],
  ['declares', 'declaration', numbersText],
  ['to', 'endLine', numbersText],
  ['col', 'column', numbersText],
  ['endcol', 'endColumn', numbersText],
  ['count', 'count', numbersText],
  ['lines', 'matchedLines', numbersText],
  ['role', 'role', wordText],
  ['at', 'sites', positionsText],
  ['through', 'through', placeText],
  ['source', 'source', wordText],
];

/** A call row's sites (one shared `through` or none) as `at` and `through` tags. */
const callSites = sites => {
  if (!Array.isArray(sites) || !sites.length || !sites.every(isRecord)) return undefined;
  const through = JSON.stringify(sites[0].through);
  if (!sites.every(site => JSON.stringify(site.through) === through)) return undefined;
  const positions = positionsText(sites.map(({ through: _, ...site }) => site));
  const shared = sites[0].through === undefined ? '' : placeText(sites[0].through);
  if (positions === undefined || shared === undefined) return undefined;
  return shared ? `${positions}, through ${shared}` : positions;
};

/** The outline tag words a declaration string states past its gutter, kind and name (native `symbol_outline/lines.rs`). */
const OUTLINE_WORDS = [
  ['doc', 'docStartLine', numbersText],
  ['start', 'startLine', numbersText],
  ['col', 'column', numbersText],
  ['members', 'membersUnlisted', numbersText],
  ['exported', 'exported', value => (value === true ? '' : undefined)],
  ['as', 'exportedAs', value => (Array.isArray(value) && value.length && value.every(name => typeof name === 'string') ? value.join('|') : undefined)],
  ['path', 'path', value => (typeof value === 'string' ? value : undefined)],
  ['at', 'sites', callSites],
  ['via', 'via', placeText],
  ['source', 'source', wordText],
];

/**
 * A declaration object as its line-first string (`<line>[-<end>]:<kind> <name>[ (<tags>)]`); `span` states the span
 * even on one line, as a call or symbol row in a hit list does. Fields no tag states ride `more` with sorted keys.
 */
export function declarationString(fields, { span = false } = {}) {
  const { tags, stated } = tagsOf(fields, OUTLINE_WORDS);
  const own = new Set(['symbolName', 'kind', 'line', 'endLine', 'members', ...stated]);
  const more = Object.fromEntries(Object.entries(fields).filter(([key]) => !own.has(key)));
  if (Object.keys(more).length) tags.push(`more ${sortedJson(more)}`);
  const end = Number.isSafeInteger(fields.endLine) && (fields.endLine > fields.line || (span && fields.endLine === fields.line)) ? `-${fields.endLine}` : '';
  const name = typeof fields.symbolName === 'string' && fields.symbolName ? ` ${fields.symbolName}` : '';
  return `${fields.line}${end}:${fields.kind ?? '-'}${name}${tags.length ? ` (${tags.join(', ')})` : ''}`;
}

/**
 * A hit object as the hit string a build that states hits as strings writes for it (native `hit_text`), so either
 * form reduces alike: a call or symbol row (symbolName, no value) as a span declaration string; a diagnostic (a row
 * with its own `message`) or a row without a line stays an object (undefined).
 */
export function hitString(fields) {
  if (!isRecord(fields) || !Number.isSafeInteger(fields.line) || fields.message !== undefined) return undefined;
  if (fields.value === undefined && typeof fields.symbolName === 'string') return Number.isSafeInteger(fields.endLine) ? declarationString(fields, { span: true }) : undefined;
  if (fields.value !== undefined && typeof fields.value !== 'string') return undefined;
  const { tags, stated } = tagsOf(fields, HIT_WORDS);
  const more = Object.fromEntries(Object.entries(fields).filter(([key]) => key !== 'line' && key !== 'value' && !stated.has(key)));
  if (Object.keys(more).length) tags.push(`more ${sortedJson(more)}`);
  const group = tags.length ? ` (${tags.join(', ')})` : '';
  const value = fields.value;
  const rows = typeof value === 'string' && value.includes('\n') ? value.split('\n') : undefined;
  const hitRow = rows && rows.every(row => /^\d+[:-]/.test(row)) ? rows.findIndex(row => row.startsWith(`${fields.line}:`)) : -1;
  if (hitRow >= 0) return rows.map((row, at) => (at === hitRow ? `${row}${group}` : row)).join('\n');
  if (value === undefined) return `${fields.line}:${tags.length ? `(${tags.join(', ')})` : ''}`;
  return `${fields.line}:${value}${group}`;
}

/** The fields a count or files view's row states in its entry string (native `groups::summary_fields`). */
const SUMMARY_FIELDS = ['matchCount', 'matchedLineCount', 'termCounts', 'matchedLines'];

/**
 * A count or files view's row (`{path|name, …counts}`) as its entry string `"<path> (<count>[, terms A|B][, lines
 * A|B])"`; undefined for a row with any other field, or with both counts.
 */
function summaryString(row, key) {
  if (!isRecord(row) || typeof row[key] !== 'string') return undefined;
  const others = Object.keys(row).filter(field => field !== key);
  if (others.some(field => !SUMMARY_FIELDS.includes(field)) || (row.matchCount !== undefined && row.matchedLineCount !== undefined)) return undefined;
  const list = value => (Array.isArray(value) && value.length && value.every(Number.isSafeInteger) ? value.join('|') : undefined);
  const fields = [];
  for (const count of ['matchCount', 'matchedLineCount']) if (row[count] !== undefined) fields.push(String(row[count]));
  if (row.termCounts !== undefined) fields.push(`terms ${list(row.termCounts)}`);
  if (row.matchedLines !== undefined) fields.push(`lines ${list(row.matchedLines)}`);
  return fields.length ? `${row[key]} (${fields.join(', ')})` : row[key];
}

/** A row's hit and declaration objects in their string form (either build reduces alike); strings and other items as they are. */
function stringHits(value) {
  const out = { ...value };
  // A files or count view's rows as entry strings, flat and in groups.
  if (Array.isArray(value.files) && value.files.some(isRecord) && !value.files.some(file => isRecord(file) && (file.matches !== undefined || file.content !== undefined)))
    out.files = value.files.map(file => {
      if (isRecord(file) && typeof file.dir === 'string' && Array.isArray(file.files)) return { ...file, files: file.files.map(entry => summaryString(entry, 'name') ?? entry) };
      const folded = folderGroup(file);
      if (folded) return { [`${folded.folder}/`]: folded.entries.map(entry => summaryString(entry, 'name') ?? entry) };
      return summaryString(file, 'path') ?? file;
    });
  if (Array.isArray(value.matchKeys) && value.matchKeys.every(entry => isRecord(entry) && Number.isSafeInteger(entry.line) && typeof entry.keyPath === 'string'))
    out.matchKeys = Object.fromEntries(value.matchKeys.map(entry => [String(entry.line), entry.keyPath]));
  if (Array.isArray(value.declarations) && value.declarations.some(isRecord))
    out.declarations = value.declarations.map(entry => (isRecord(entry) && typeof entry.symbolName === 'string' && Number.isSafeInteger(entry.line) ? declarationString(entry) : entry));
  if (Array.isArray(value.matches) && value.matches.some(isRecord)) out.matches = value.matches.map(match => hitString(match) ?? match);
  return out;
}

/** The default coverage sentence an empty ghSearchCode row stated before its coverage note said it once. */
const INDEX_REASON = "complete over GitHub's default-branch code index; a file it does not index was not searched";
/** The warning a read stated for list entries that matched nothing, before `matchNotFound` listed them. */
const UNMATCHED = /^\d+ of \d+ matchString entries matched nothing(?: in the requested ranges)?: (.*?)(?:; [^"]*)?\.$/s;
/** GitHub's file status words as inventory letters (the `change` value a patch row states). */
const STATUS_LETTERS = { added: 'A', removed: 'D', modified: 'M', renamed: 'R', copied: 'C', changed: 'T', unchanged: 'U' };
const FULL_SHA = /^(?:[0-9a-f]{40}|[0-9a-f]{64})$/i;
const isCve = id => typeof id === 'string' && /^CVE-\d{4}-\d{4,}$/.test(id);

/** The JSON strings of a prose list (`"a", "b"`), in order. */
function quotedList(text) {
  const out = [];
  for (const match of text.matchAll(/"((?:[^"\\]|\\.)*)"/g)) {
    try {
      out.push(JSON.parse(`"${match[1]}"`));
    } catch {
      return undefined;
    }
  }
  return out;
}

/** A line of `<id>[ <field>=<value>...][: <text>]` (ghSearchRepo, securityCheck lines) as its object. */
function tokenLine(line, idKey, textKey, typed = {}) {
  const at = line.indexOf(': ');
  const head = at < 0 ? line : line.slice(0, at);
  const [id, ...tokens] = head.split(' ');
  const row = { [idKey]: id };
  for (const token of tokens) {
    const eq = token.indexOf('=');
    if (eq < 0) continue;
    const key = token.slice(0, eq);
    const text = token.slice(eq + 1);
    row[key] = typed[key] === 'list' ? text.split(',').filter(Boolean) : /^\d+$/.test(text) ? Number(text) : text === 'true' ? true : text === 'false' ? false : text;
  }
  if (at >= 0) row[textKey] = line.slice(at + 2);
  return row;
}

/**
 * A commit person stated as one line (native `gh_get_history_item::commit::who`): `login (Name <email>)`, any part of
 * the parenthesis absent, or `Name <email>` without a login; a bare value is the login (else the name).
 */
function personLine(text) {
  const gitPart = git => {
    const at = /^(.*?) ?<([^<>]*)>$/.exec(git);
    return at ? { name: at[1] || undefined, email: at[2] } : { name: git };
  };
  const withLogin = /^(\S+) \((.+)\)$/.exec(text);
  if (withLogin) return { login: withLogin[1], ...gitPart(withLogin[2]) };
  if (/<[^<>]*>$/.test(text)) return gitPart(text);
  return { login: text };
}

/** A history line (`<id> <date> <author>[ <fact>...][: <title>]`, native `gh_search_history::lines`) as its object. */
function historyLine(line, collection) {
  const at = line.indexOf(': ');
  const head = at < 0 ? line : line.slice(0, at);
  const [id, date, author, ...facts] = head.split(' ');
  const row = {};
  const slot = (key, text) => {
    if (text !== undefined && text !== '-') row[key] = text;
  };
  if (collection === 'commits') {
    row.commitSha = id;
    slot('committedAt', date);
    slot('author', author);
    const files = [];
    for (const fact of facts) {
      if (fact === 'merge') row.merge = true;
      else if (fact.startsWith('committer=')) row.committer = fact.slice('committer='.length);
      else files.push(fact);
    }
    if (files.length) row.files = files;
    if (at >= 0) row.messageHeadline = line.slice(at + 2);
    return row;
  }
  const hash = id.indexOf('#');
  if (hash >= 0) {
    const [owner, repo] = id.slice(0, hash).split('/');
    Object.assign(row, { owner, repo, number: Number(id.slice(hash + 1)) });
  } else row.number = Number(id);
  slot('createdAt', date);
  slot('author', author);
  const named = { base: 'baseRef', comments: 'commentsCount', totalComments: 'totalCommentsCount', reactions: 'reactionCount' };
  for (const fact of facts) {
    if (fact.startsWith('merged@')) Object.assign(row, { state: 'merged', mergedAt: fact.slice('merged@'.length) });
    else if (fact.startsWith('updated@')) row.updatedAt = fact.slice('updated@'.length);
    else if (fact.includes('=')) {
      const [key, text] = [fact.slice(0, fact.indexOf('=')), fact.slice(fact.indexOf('=') + 1)];
      row[named[key] ?? key] = /^\d+$/.test(text) ? Number(text) : text;
    } else row.state = fact;
  }
  if (at >= 0) row.title = line.slice(at + 2);
  return row;
}

/** A history object row as its line's object: a merged row's state is what its `mergedAt` says. */
function historyObject(row) {
  if (!isRecord(row)) return row;
  const out = { ...row };
  if (out.mergedAt !== undefined) out.state = 'merged';
  return out;
}

/** A block object of a `block:true` read as the outline string the response states (kind `-`). */
const blockString = block =>
  isRecord(block) && typeof block.symbolName === 'string' && Number.isSafeInteger(block.line)
    ? `${block.line}${Number.isSafeInteger(block.endLine) && block.endLine > block.line ? `-${block.endLine}` : ''}:- ${block.symbolName}${Number.isSafeInteger(block.docStartLine) ? ` (doc ${block.docStartLine})` : ''}`
    : block;

/** The distinct `"<line>:"` rows of a read's content, outside a lead block. */
function selectedRows(content) {
  const rows = new Set();
  let lead = false;
  for (const line of content.split('\n')) {
    if (LEAD.test(line.trim())) lead = true;
    else if (line.trim() === '--') lead = false;
    else if (!lead && NUMBERED.exec(line)?.[2] === ':') rows.add(NUMBERED.exec(line)[1]);
  }
  return rows.size;
}

/**
 * A GitHub or package row in the form both builds reduce alike (the K-gh shape round): each fact a reader derives
 * (a request echo, a default, a count equal to its list, a status a date implies, a bot mark the login states) is
 * left out on both sides, and each fact both builds state is spelled one way (lines read back as their objects, a
 * patch row's status and counts as its `change`, an inline comment's span as `line` + `endLine`, a scorecard's
 * checks by name, a commit as `commitSha`, the read day as `observedAt`). A fact the new form drops outright stays,
 * so a replay reports it unless declared.
 */
function replyForms(value, query) {
  const out = { ...value };
  // ghGetFileContent: a total miss is its empty status alone; a partial miss lists its entries; blocks as outline
  // strings; a count its `:` rows state.
  if (out.matchNotFound === true) {
    delete out.matchNotFound;
    if (out.content === '') delete out.content;
  }
  if (Array.isArray(out.warnings)) {
    const unmatched = out.warnings.map(warning => (typeof warning === 'string' ? UNMATCHED.exec(warning) : null)).find(Boolean);
    const listed = unmatched && quotedList(unmatched[1]);
    if (listed?.length) {
      out.warnings = out.warnings.filter(warning => !(typeof warning === 'string' && UNMATCHED.test(warning)));
      if (!out.warnings.length) delete out.warnings;
      if (!Array.isArray(out.matchNotFound)) out.matchNotFound = listed;
    }
  }
  if (Array.isArray(out.blocks)) out.blocks = out.blocks.map(blockString);
  if (Number.isSafeInteger(out.selectedMatchCount) && typeof out.content === 'string' && out.pagination?.hasMore !== true && selectedRows(out.content) === out.selectedMatchCount) delete out.selectedMatchCount;
  // ghSearchCode: a hit count is its listed and unlisted hit lines; the empty row's index sentence is the note's.
  if (Array.isArray(out.matches) && Number.isSafeInteger(out.matchCount) && out.matchCount > 0) delete out.matchCount;
  if (isRecord(out.coverage) && out.coverage.reason === INDEX_REASON) {
    const { reason: _, ...coverage } = out.coverage;
    out.coverage = coverage;
  }
  // ghSearchRepo: each row its object, with the values its page states once; the provider cap a declared reason. A
  // page value equal to the request's (an `owner` the query names) is the request echo: a build that states it once
  // on the page and one that leaves it to the request (its lines then name `<repo>` alone) state the same rows.
  if (Array.isArray(out.repositories)) {
    const echo = key => isRecord(query) && query[key] !== undefined && query[key] === out[key];
    const shared = Object.fromEntries(['owner', 'defaultBranch', 'language', 'archived', 'fork', 'visibility'].filter(key => out[key] !== undefined && !echo(key)).map(key => [key, out[key]]));
    out.repositories = out.repositories.map(row => {
      const object = typeof row === 'string' ? tokenLine(row, 'repo', 'description', { topics: 'list' }) : isRecord(row) ? { ...row } : row;
      if (!isRecord(object)) return object;
      if (typeof object.repo === 'string' && object.repo.includes('/') && object.owner === undefined) [object.owner, object.repo] = object.repo.split('/');
      return { ...shared, ...object };
    });
    for (const key of Object.keys(shared)) delete out[key];
    if (out.isPartial === true) delete out.isPartial;
    if (Array.isArray(out.partialReasons)) {
      out.partialReasons = out.partialReasons.filter(reason => reason !== 'providerResultCap');
      if (!out.partialReasons.length) delete out.partialReasons;
    }
  }
  // ghSearchHistory (and a comparison's or pull request's commit lines): each row its object.
  for (const collection of ['pullRequests', 'issues', 'commits']) {
    if (!Array.isArray(out[collection])) continue;
    out[collection] = out[collection].map(row => (typeof row === 'string' ? historyLine(row, collection) : historyObject(row)));
  }
  // ghGetHistoryItem: a patch row's status and counts as its `change`; an inline comment's span as line + endLine;
  // a bot mark the login states, a state `mergedAt` states and a count of a list it lists, left out; a commit's
  // people (an object, or one `login (Name <email>)` line) as logins beside their dates, the git name and email under
  // their own keys.
  if (Array.isArray(out.files))
    out.files = out.files.map(file => {
      if (!isRecord(file) || typeof file.status !== 'string' || typeof file.path !== 'string' || file.matches !== undefined) return file;
      const { status, additions, deletions, isPartial: _, ...rest } = file;
      const letter = STATUS_LETTERS[status] ?? status;
      const change = rest.patchUnavailable === 'omitted' || (additions === undefined && deletions === undefined) ? letter : `${letter} +${additions ?? 0} -${deletions ?? 0}`;
      return { path: rest.path, change, ...rest };
    });
  for (const section of ['comments', 'reviewComments', 'reviews'])
    if (Array.isArray(out[section]))
      out[section] = out[section].map(entry => {
        if (!isRecord(entry)) return entry;
        const own = { ...entry };
        if (own.bot === true && typeof own.author === 'string' && own.author.endsWith('[bot]')) delete own.bot;
        if (Number.isSafeInteger(own.startLine)) {
          own.endLine = own.line;
          own.line = own.startLine;
          delete own.startLine;
        }
        return own;
      });
  if (out.state === 'merged' && out.mergedAt !== undefined) delete out.state;
  for (const [list, count] of [['comments', 'commentsCount'], ['reviewComments', 'reviewCommentsCount']])
    if (Array.isArray(out[list]) && out[count] === out[list].length) delete out[count];
  for (const [person, at] of [['author', 'authoredAt'], ['committer', 'committedAt']]) {
    let parts;
    if (isRecord(out[person])) {
      const { name, email, login, [at]: when } = out[person];
      if (when !== undefined) out[at] = when;
      parts = { login, name, email };
    } else if (typeof out[person] === 'string' && typeof out.commitSha === 'string') parts = personLine(out[person]);
    if (!parts) continue;
    const { login, name, email } = parts;
    out[person] = login ?? name ?? (email ? `<${email}>` : undefined);
    if (out[person] === undefined) delete out[person];
    if (name && login !== undefined && name !== login) out[`${person}Name`] = name;
    if (email) out[`${person}Email`] = email;
  }
  // ghCloneRepo: flat, its file count named fileCount; a policy that refuses LSP and a scope that echoes the request
  // left out.
  if (isRecord(out.location) && typeof out.location.commitSha === 'string' && out.bytes !== undefined) {
    const { location, files, ...rest } = out;
    Object.assign(out, { ...rest, ...location });
    delete out.location;
    if (Number.isSafeInteger(files)) out.fileCount = files;
    delete out.files;
  }
  if (out.lspTrustFetchedCode === false) delete out.lspTrustFetchedCode;
  if (Array.isArray(out.paths) && Array.isArray(query?.paths) && JSON.stringify(out.paths) === JSON.stringify(query.paths)) delete out.paths;
  // securityCheck: checks by name, the scored commit as commitSha, the scored repository only when not the row's,
  // the read day as observedAt (once), advisories as objects with CVE ids under cves and a derivable link left out,
  // and a twin record's references trimmed to those its text holder lacks.
  if (isRecord(out.scorecard)) {
    const card = { ...out.scorecard };
    if (Array.isArray(card.checks))
      card.checks = Object.fromEntries(card.checks.filter(check => isRecord(check) && typeof check.name === 'string').map(({ name, ...check }) => [name, Object.keys(check).length === 1 && 'score' in check ? check.score : check]));
    if (card.commit !== undefined) {
      card.commitSha = card.commit;
      delete card.commit;
    }
    for (const key of ['owner', 'repo']) if (isRecord(out.repository) && card[key] === out.repository[key]) delete card[key];
    out.scorecard = card;
  }
  if (isRecord(out.repository) && out.repository.readOn !== undefined) {
    const { readOn, ...repository } = out.repository;
    out.repository = { ...repository, observedAt: readOn };
  }
  if (Array.isArray(out.sources) && out.sources.every(isRecord) && out.sources.some(source => typeof source.source === 'string'))
    out.sources = out.sources.map(source => {
      const own = { ...source };
      if (own.readOn !== undefined) {
        own.observedAt = own.readOn;
        delete own.readOn;
      }
      if (isRecord(out.repository) && own.observedAt === out.repository.observedAt) delete own.observedAt;
      return own;
    });
  const advisoryLists = [out.advisories, out.moduleOnly?.advisories].filter(Array.isArray);
  if (advisoryLists.length && advisoryLists.flat().some(row => typeof row === 'string' || (isRecord(row) && typeof row.id === 'string'))) {
    const canonical = rows => {
      const objects = rows.map(row => (typeof row === 'string' ? tokenLine(row, 'id', 'summary', { aliases: 'list', cves: 'list', fixedIn: 'list', disputedBy: 'list', alsoAffects: 'list', related: 'list', cwes: 'list' }) : isRecord(row) ? { ...row } : row));
      const holders = [];
      for (const row of objects) {
        if (!isRecord(row)) continue;
        if (Array.isArray(row.aliases) && row.aliases.some(isCve)) {
          const cves = [...(Array.isArray(row.cves) ? row.cves : [])];
          for (const alias of row.aliases) if (isCve(alias) && alias !== row.id && !cves.includes(alias)) cves.push(alias);
          row.aliases = row.aliases.filter(alias => !isCve(alias));
          if (!row.aliases.length) delete row.aliases;
          if (cves.length) row.cves = cves;
        }
        const derived = `https://osv.dev/vulnerability/${row.id}`;
        const link = row.link ?? derived;
        if (row.link === derived) delete row.link;
        if (typeof row.textSameAs === 'string' && Array.isArray(row.references)) {
          const holder = holders.find(held => held.id === row.id && held.link === row.textSameAs);
          const held = holder?.references ?? [];
          const key = reference => JSON.stringify(reference);
          if (held.length && held.every(reference => row.references.some(own => key(own) === key(reference)))) {
            row.references = row.references.filter(own => !held.some(reference => key(reference) === key(own)));
            if (!row.references.length) delete row.references;
          }
        } else holders.push({ id: row.id, link, references: Array.isArray(row.references) ? row.references : [] });
      }
      return objects;
    };
    if (Array.isArray(out.advisories)) out.advisories = canonical(out.advisories);
    if (isRecord(out.moduleOnly) && Array.isArray(out.moduleOnly.advisories)) out.moduleOnly = { ...out.moduleOnly, advisories: canonical(out.moduleOnly.advisories) };
  }
  // artifactSearch: a release read at a commit names it commitSha.
  if (Array.isArray(out.artifacts))
    out.artifacts = out.artifacts.map(row => {
      if (!isRecord(row) || typeof row.ref !== 'string' || !FULL_SHA.test(row.ref)) return row;
      const { ref, ...rest } = row;
      return { ...rest, commitSha: ref };
    });
  return out;
}

/** The row values a graphQuery page states once on data when every listed row shares them. */
const GRAPH_SHARED = ['kind', 'edge', 'depth', 'confidence', 'language'];

/** hubs' default rankings and map's one ranking: the output description states them, no reply restates them. */
const DEFAULT_RANKING = rank => rank === 'fanIn of imports' || rank === 'fanIn of calls (confidence high)' || (typeof rank === 'string' && rank.startsWith('pageRank of production imports, calls, uses and inherits between files'));

/** A graph node without the `path` and `symbolName` its id (`path#name`, a member `path#Parent.name`) names. */
function namedById(node) {
  if (!isRecord(node) || typeof node.id !== 'string' || !node.id.includes('#')) return node;
  const at = node.id.indexOf('#');
  const last = node.id.slice(at + 1).split('.').pop();
  const out = { ...node };
  if (out.path === node.id.slice(0, at)) delete out.path;
  if (out.symbolName === last) delete out.symbolName;
  return out;
}

/**
 * One graphQuery row in one form, whichever build wrote it: named by its id; a count of sites as `siteCount`; an
 * impact row's edge kind in `edge` and its detail in `via` (a changed file's or a config-reached row's states none);
 * a witness's detail in `via`; a site's place by its line alone (one build states its UTF-8 span, the other its
 * UTF-16 column; the reducer reads neither file); a cycle's members without the ring one build cites.
 */
function graphRow(row) {
  if (!isRecord(row)) return row;
  const out = namedById(row);
  if (Number.isSafeInteger(out.sites)) {
    out.siteCount = out.sites;
    delete out.sites;
  }
  if (typeof out.risk === 'string' && out.edge === undefined && typeof out.via === 'string') {
    const via = out.via;
    delete out.via;
    if (via !== 'changed' && via !== 'config') {
      const at = via.indexOf(':');
      out.edge = at < 0 ? via : via.slice(0, at);
      if (at >= 0) out.via = via.slice(at + 1);
    }
  }
  if (typeof out.to === 'string' && typeof out.detail === 'string' && out.via === undefined) {
    out.via = out.detail;
    delete out.detail;
  }
  if (out.id === undefined && (typeof out.to === 'string' || typeof out.targetName === 'string')) for (const key of ['sourceRange', 'column', 'endColumn', 'endLine']) delete out[key];
  if (Array.isArray(out.nodes) && Number.isSafeInteger(out.size)) delete out.witness;
  return out;
}

/**
 * A graphBuild or graphQuery row's data in one form, whichever build wrote it: the request's own path not restated as
 * the build's `root`; a snapshot's partial reason without a flag repeating it; the path walk's hop list as `hops`
 * without its length; what witnesses rest on stated once by `coverage.basis`; a default ranking not restated; each
 * node row in [`graphRow`]'s form; a value the page states once for every row (`kind`, `edge`, `depth`, `confidence`,
 * `language`) on each row that states none.
 */
function graphForms(value, query) {
  if (!isRecord(value) || value.graph === undefined || !(isRecord(value.graph) || typeof value.graph === 'string')) return value;
  const out = { ...value };
  if (typeof out.graph === 'string' && typeof out.root === 'string' && out.root === query?.path) delete out.root;
  if (isRecord(out.graph) && Array.isArray(out.graph.partialReasons) && out.graph.partialReasons.length) {
    out.graph = { ...out.graph };
    delete out.graph.isPartial;
  }
  if (Array.isArray(out.path) && out.hops === undefined) {
    out.hops = out.path;
    delete out.path;
  }
  if (Array.isArray(out.hops)) delete out.length;
  if (out.evidence === 'syntax') delete out.evidence;
  if (DEFAULT_RANKING(out.rankBy)) delete out.rankBy;
  for (const key of ['target', 'node']) if (isRecord(out[key])) out[key] = namedById(out[key]);
  for (const key of ['rows', 'candidates', 'hops']) if (Array.isArray(out[key])) out[key] = out[key].map(graphRow);
  if (Array.isArray(out.rows) && out.rows.length && out.rows.every(isRecord))
    for (const key of GRAPH_SHARED) {
      if (out[key] === undefined) continue;
      if (!out.rows.some(row => Object.hasOwn(row, key))) out.rows = out.rows.map(row => ({ ...row, [key]: out[key] }));
      delete out[key];
    }
  return out;
}

/** lspSearch operations: the reducer's lsp forms apply to their replies alone. */
const LSP_OPERATIONS = new Set(['definition', 'typeDefinition', 'implementation', 'references', 'callers', 'callees', 'supertypes', 'subtypes', 'hover', 'documentSymbols', 'diagnostic', 'workspaceSymbol']);

/** A declaration's kind as every tool names it: LSP's `typeAlias` and `field`, and rust-analyzer's names in a Rust file. */
function syntaxKind(kind, path) {
  if (kind === 'typeAlias') return 'type';
  if (kind === 'field') return 'property';
  if (typeof path === 'string' && path.endsWith('.rs')) return { interface: 'trait', typeParameter: 'type', object: 'impl' }[kind] ?? kind;
  return kind;
}

/** A line-first declaration or symbol string with its kind as [`syntaxKind`] names it. */
const syntaxKindText = (text, path) => (typeof text === 'string' ? text.replace(/^(\d+(?:-\d+)?:\s*)(\w+)(?= |$)/, (_, at, kind) => `${at}${syntaxKind(kind, path)}`) : text);

/**
 * A declaration window's marks as a `ranges` + `block` read states them: the location's own lines (`line` to
 * `endLine`) `:`, the lines the declaration adds `-`. One build marks every line of the window `:`.
 */
function windowMarks(match) {
  if (!isRecord(match) || typeof match.value !== 'string' || !match.value.includes('\n') || !Number.isSafeInteger(match.line)) return match;
  const end = Number.isSafeInteger(match.endLine) ? match.endLine : match.line;
  const rows = match.value.split('\n').map(row => /^(\d+)([:-])(.*)$/s.exec(row));
  if (!rows.every(Boolean)) return match;
  const value = rows.map(([, line, , text]) => `${line}${Number(line) >= match.line && Number(line) <= end ? ':' : '-'}${text}`).join('\n');
  return { ...match, value };
}

/**
 * A call or symbol row of a hit list as one span: its name line twice. One build states no end where a server named a
 * caller by its name range, the other the end its file's outline gives; the reducer reads neither outline.
 */
function callRow(match, path) {
  if (isRecord(match)) {
    if (match.value !== undefined || typeof match.symbolName !== 'string' || !Number.isSafeInteger(match.line)) return match;
    return { ...match, endLine: match.line, kind: syntaxKind(match.kind, match.path ?? path) };
  }
  if (typeof match !== 'string' || match.includes('\n')) return match;
  const span = /^(\d+)-(\d+):(\w+)( .*)?$/.exec(match);
  return span ? `${span[1]}-${span[1]}:${syntaxKind(span[3], path)}${span[4] ?? ''}` : match;
}

/**
 * An lspSearch row's data in one form, whichever build wrote it: a receipt that states only what its level and
 * operation do not (no provider, no `serverAvailable`, no `server` level); the anchor's column as `foundAtColumn`; a
 * hover without the path its row states; workspace symbols filed under their files; a declaration window marked by
 * [`windowMarks`]; call and symbol rows by [`callRow`]; kinds as every tool names them.
 */
function lspForms(value, query) {
  if (!isRecord(value) || !LSP_OPERATIONS.has(query?.operation)) return value;
  const out = { ...value };
  const path = typeof out.path === 'string' ? out.path : query?.path;
  if (isRecord(out.lsp)) {
    const lsp = { ...out.lsp };
    delete lsp.provider;
    delete lsp.serverAvailable;
    if (lsp.level === 'server') delete lsp.level;
    if (Object.keys(lsp).length) out.lsp = lsp;
    else delete out.lsp;
  }
  const column = place => {
    if (!isRecord(place) || place.foundAtCharacter === undefined) return place;
    const renamed = { ...place, foundAtColumn: place.foundAtCharacter };
    delete renamed.foundAtCharacter;
    return renamed;
  };
  if (isRecord(out.resolvedSymbol)) {
    out.resolvedSymbol = column(out.resolvedSymbol);
    if (Array.isArray(out.resolvedSymbol.alternatives)) out.resolvedSymbol = { ...out.resolvedSymbol, alternatives: out.resolvedSymbol.alternatives.map(column) };
  }
  if (isRecord(out.hover) && typeof out.hover.path === 'string' && (out.hover.path === out.path || out.hover.path === query?.path)) {
    out.hover = { ...out.hover };
    delete out.hover.path;
  }
  if (out.files === undefined && Array.isArray(out.matches) && out.matches.length && out.matches.every(match => isRecord(match) && typeof match.path === 'string' && typeof match.symbolName === 'string' && match.value === undefined && match.sites === undefined)) {
    const files = [];
    for (const match of out.matches) {
      const { path: file, ...rest } = match;
      const entry = files.find(group => group.path === file);
      if (entry) entry.matches.push(rest);
      else files.push({ path: file, matches: [rest] });
    }
    out.files = files;
    delete out.matches;
  }
  if (Array.isArray(out.matches)) out.matches = out.matches.map(match => callRow(windowMarks(match), path));
  for (const key of ['symbols', 'declarations']) if (Array.isArray(out[key])) out[key] = out[key].map(entry => (isRecord(entry) ? { ...entry, kind: syntaxKind(entry.kind, path) } : syntaxKindText(entry, path)));
  if (typeof out.kind === 'string') out.kind = syntaxKind(out.kind, path);
  return out;
}

/**
 * A search hit string in the gutter build's form, `lines` tag left out: the one-grammar build writes a hit that
 * carries a window as the window alone, its tags after its own `:` row (`117-a\n118:hit (in 0)\n119-b`), and
 * states a merged window's `matchedLines` by its `:` rows; the gutter build wrote `118:117-a\n118:hit\n119-b (in 0,
 * lines …)`. Both read as `118:117-a\n118:hit\n119-b (in 0)`.
 */
export function canonicalHit(text) {
  // The last ` (` whose group, up to the `)` ending the text, reads as tags opens them (native `split_tags`).
  const tagsOf = rest => {
    if (rest.endsWith(')'))
      for (let at = rest.lastIndexOf(' ('); at >= 0; at = at > 0 ? rest.lastIndexOf(' (', at - 1) : -1) {
        const split = rest.slice(at + 2, -1).split(/, (?=(?:in|declares|to|col|endcol|count|lines|role|at|through|source|more) )/);
        if (split.every(tag => HIT_TAG.test(tag))) return { own: rest.slice(0, at), tags: split.map(sortedMore) };
      }
    return { own: rest, tags: [] };
  };
  const join = (line, value, tags) => {
    const kept = tags.filter(tag => !tag.startsWith('lines '));
    return `${line}:${value}${kept.length ? ` (${kept.join(', ')})` : ''}`;
  };
  const rows = text.split('\n');
  const numbered = rows.map(row => /^(\d+)([:-])(.*)$/s.exec(row));
  // The one-grammar window: every row one gutter, no row opening with two.
  if (rows.length > 1 && numbered.every(Boolean) && !/^\d+:\d+[:-]/.test(text) && numbered.some(row => row[2] === ':')) {
    let hit = numbered.findIndex(row => row[2] === ':' && tagsOf(row[3]).tags.length);
    if (hit < 0) hit = numbered.findIndex(row => row[2] === ':');
    const { own, tags } = tagsOf(numbered[hit][3]);
    const value = rows.map((row, at) => (at === hit ? `${numbered[at][1]}:${own}` : row)).join('\n');
    return join(numbered[hit][1], value, tags);
  }
  const plain = /^(\d+)([\t:])(.*)$/s.exec(text);
  if (!plain) return text;
  const { own, tags } = tagsOf(plain[3]);
  return plain[2] === ':' ? join(plain[1], own, tags) : text;
}

/**
 * A hit's `in N` and `declares N` tags name declarations by their index in the page's file entry, which a page cut
 * decides; `declared` (the entry's declarations, in order) resolves each index to the declaration's line and kind.
 */
export function resolvedTags(text, declared) {
  if (!declared.length) return text;
  const line = /^(\d+)[\t:]/.exec(text)?.[1];
  return text.replace(/ \(((?:in|declares) [^()]*)\)$/, (group, tags) => {
    const named = tags.split(', ').flatMap(tag => {
      const [word, numbers] = tag.split(' ');
      if ((word !== 'in' && word !== 'declares') || !/^\d+(\|\d+)*$/.test(numbers ?? '')) return [tag];
      const resolved = numbers.split('|').map(index => declared[Number(index)] ?? `#${index}`);
      // A hit on the line its declaration opens on declares what the declaration row states: a build may leave it out.
      if (word === 'declares' && resolved.length === 1 && line !== undefined && resolved[0].startsWith(`@${line}:`)) return [];
      return [`${word} ${resolved.join('|')}`];
    });
    return named.length ? ` (${named.join(', ')})` : '';
  });
}

/** Text with every numbered row's gutter in one form, so a value holding numbered lines compares across builds. */
export function canonicalRows(text) {
  const declared = canonicalDeclaration(text);
  return /^\d+[\t:-]/.test(declared) ? declared.replace(/^(\d+)[\t:-]/gm, '$1\t') : declared;
}

/** One row of a `[hits]` lead, either build's form: its span and name (none outside a declaration) and its hits. */
function leadHits(row) {
  const old = /^(\d+)-(\d+) (.*): ([\d, ]+)$/.exec(row) ?? /^()()()([\d, ]+)$/.exec(row);
  const span = /^(\d+)-(\d+):(.*) \(hits ([\d, ]+)\)$/.exec(row) ?? /^(\d+)():\(hits ([\d, ]+)\)$/.exec(row);
  if (old) return { at: old[1] ? `${old[1]}-${old[2]} ${old[3]}` : '', hits: old[4].split(', ') };
  if (!span) return undefined;
  const hits = (span[4] ?? span[3]).split(', ');
  return { at: span[2] ? `${span[1]}-${span[2]} ${span[3]}` : '', hits };
}

/** A published folder group `{"<folder>/": [entries]}` (entry path = folder + name): its folder and entries. */
const folderGroup = item => {
  if (!isRecord(item)) return undefined;
  const members = Object.entries(item);
  return members.length === 1 && members[0][0].endsWith('/') && Array.isArray(members[0][1]) ? { folder: members[0][0].slice(0, -1), entries: members[0][1] } : undefined;
};

/** Whether `items` are a listing's entries: names, `{dir, files}` groups of them, or folder groups. */
const isListing = items => items.length > 0 && items.every(item => typeof item === 'string' || (isRecord(item) && typeof item.dir === 'string' && Array.isArray(item.files)) || folderGroup(item));

/**
 * `full` (a workspace path) relative to the listed directory the request names, found as the longest run of the
 * request path's last segments that leads `full`; `full` itself when none does. Either build names its entries from
 * the workspace or from the row path; both read as the same entry below what was listed.
 */
function belowListed(listed, full) {
  const segments = String(listed ?? '').split('/').filter(part => part && part !== '.');
  for (let at = 0; at < segments.length; at += 1) {
    const prefix = segments.slice(at).join('/');
    if (full === prefix) return '.';
    if (full.startsWith(`${prefix}/`)) return full.slice(prefix.length + 1);
  }
  return full;
}

/**
 * A folder a listing row at `base` names, as a full path: earlier builds name a group's `dir` (and a skipped path)
 * from the row's path, the one-path-rule build from the workspace; either reads as the same folder.
 */
function underRow(base, dir) {
  const root = base === '.' ? '' : base.replace(/\/$/, '');
  if (dir === '.' || dir === '') return root;
  if (!root || dir === root || dir.startsWith(`${root}/`)) return dir;
  return `${root}/${dir}`;
}

/** An entry's name without its trailing fields or directory mark. */
const entryName = entry => (typeof entry === 'string' ? entry.replace(/ \([^()]*\)$/, '').replace(/\/$/, '') : String(entry?.name ?? ''));

/** Shared facts fill only the fields a row lacks. */
function withShared(shared, own) {
  if (own === undefined) return shared;
  if (!isRecord(shared) || !isRecord(own)) return own;
  const out = { ...own };
  for (const [key, value] of Object.entries(shared)) out[key] = withShared(value, Object.hasOwn(own, key) ? own[key] : undefined);
  return out;
}

/** The rows of one reply with the reply's shared facts filled in. */
export function rowsOf(reply) {
  if (!Array.isArray(reply?.results)) return [];
  return reply.results.map(row => (isRecord(reply.shared?.data) && isRecord(row?.data) ? { ...row, data: withShared(reply.shared.data, row.data) } : row));
}

/**
 * The evidence in `rows` as Map(item → texts[]). An item is one of
 *   q<i> line <path>:<n>\t<text>     a numbered line of file content (`<n>-<m>` for an outline row's span)
 *   q<i> hit <path>:<n>              a line a read or listing states is a hit, apart from its context lines: by its
 *                                    `matchedLines`, or by its `:` mark beside `-` context rows
 *   q<i> match <path>:<n>            a search hit (its texts are the hit's text in each form it was given)
 *   q<i> decl <path>:<n> <kind> (<tags>)  a listing's declaration (where a read around a listed hit ends); its
 *                                    text is its name, or the listed line that holds it
 *   q<i> patch <path> <text>#<k>     the k-th occurrence of a patch line
 *   q<i> text <path> <text>#<k>      a content line that carries no number
 *   q<i> field <pattern> = <json>    any other value, by its path with array steps as `*`
 * `queries` is the request's queries (a row without a path of its own takes the query's, and a row field that only
 * repeats the query's value of it is the request, not evidence); strings equal to a key of `replace` are rewritten
 * first (a session home differs between runs). A number a raw read's window skips is an empty line left out
 * (docs/TOOL_DATA_CONTRACT.md#read-content): it counts as that empty line. A listing without `matchCount` lists every
 * hit line of its file, so its hit-line count is stated by the lines it lists.
 */
export function evidenceOf(rows, { queries = [], replace = {}, ignore = ENVELOPE_KEYS } = {}) {
  const items = new Map();
  const ignored = new Set(ignore);
  const swaps = Object.entries(replace).filter(([from]) => from);
  const clean = text => swaps.reduce((out, [from, to]) => out.replaceAll(from, to), text);
  const add = (item, text) => {
    const texts = items.get(item) ?? [];
    if (text !== undefined) texts.push(text);
    items.set(item, texts);
  };
  const counted = new Map();
  // A fact a page cut decides, settled after every row: each file's hit lines.
  const fileHits = new Map();
  const statedCounts = new Set();
  const nth = key => {
    const count = (counted.get(key) ?? 0) + 1;
    counted.set(key, count);
    return `${key}#${count}`;
  };
  const visit = (value, q, file, at, query) => {
    if (Array.isArray(value)) {
      for (const item of value) visit(item, q, file, `${at}/*`, query);
      return;
    }
    if (!isRecord(value)) {
      add(`${q} field ${at} = ${typeof value === 'string' ? JSON.stringify(clean(canonicalRows(value))) : JSON.stringify(value)}`);
      return;
    }
    value = stringHits(replyForms(lspForms(graphForms(value, query), query), query));
    const here = typeof value.path === 'string' ? clean(value.path) : file;
    // A row's hit lines stated apart from its listed lines are hits, whichever way a build states them.
    const states = typeof value.content === 'string' || Array.isArray(value.matches);
    for (const [key, item] of Object.entries(value)) {
      if (ignored.has(key)) continue;
      const pointer = `${at}/${key}`;
      // A row field that repeats the request (a first page drops it, a later page restates it) is not evidence.
      if (at === '' && isRecord(query) && (query[key] === item || (key === 'commitSha' && query.ref === item))) continue;
      // A listing's stated count is its file's, wherever a page cut puts it.
      if (key === 'matchCount' && states && Number.isSafeInteger(item)) {
        add(`${q} field ${at}/matchCount ${here} = ${item}`);
        continue;
      }
      // A listing's own path is the folder the request listed, however a build spells it: the request, not evidence
      // (each entry states where it is).
      if (key === 'path' && at === '' && Array.isArray(value.files) && isListing(value.files)) continue;
      // Scan progress is how far a page's scan got, which its cut decides; the walk's totals are evidence.
      if (key === 'filesScanned' && Number.isSafeInteger(item)) continue;
      // Which next key holds a cut listing's read is layout; the read itself is walked.
      if (key === 'readHits' && typeof item === 'string' && /^readHits\d*$/.test(item)) continue;
      // A listing row that states no path names every entry and skipped path in full (a folder group by its key).
      const listingBase = typeof value.path === 'string' ? value.path : '';
      if (key === 'files' && Array.isArray(item) && !states && isListing(item)) {
        // A listing: each entry by its path below what was listed, its text the entry as stated.
        for (const group of item) {
          const folded = folderGroup(group);
          const folder = folded ? folded.folder : typeof group === 'string' ? underRow(listingBase, '') : underRow(listingBase, group.dir);
          for (const entry of folded ? folded.entries : typeof group === 'string' ? [group] : group.files) {
            // A name the one-path-rule build states whole (a lone entry) is already under its folder; a folder group
            // of the root (`./`) names its entries as the root's `{dir: "."}` group did.
            const full = folded ? (folder === '.' ? entryName(entry) : `${folder}/${entryName(entry)}`) : underRow(folder, entryName(entry));
            // Its text is what it states beside its name (the name is the item), the shared time it leaves out
            // to its row, and its line count as either build spells it.
            let fields = typeof entry === 'string' ? (/ \(([^()]*)\)$/.exec(entry)?.[1] ?? '') : JSON.stringify({ ...entry, name: undefined });
            if (typeof entry === 'string') fields = fields.replace(/, (\d+) lines?(?=,|$)/, ', $1');
            if (typeof entry === 'string' && typeof value.modifiedAt === 'string' && fields && !/\d{4}-\d\d-\d\dT/.test(fields)) fields = `${fields}, ${value.modifiedAt}`;
            add(`${q} entry ${clean(belowListed(query?.path ?? value.path, full))}`, clean(fields));
          }
        }
      } else if (key === 'modifiedAt' && at === '' && Array.isArray(value.files) && isListing(value.files)) {
        // A listing's shared time is its entries' (above).
        continue;
      } else if (key === 'skippedPaths' && isRecord(item) && Array.isArray(item.entries)) {
        const entries = item.entries.map(entry => (isRecord(entry) && typeof entry.path === 'string' ? { ...entry, path: belowListed(query?.path ?? value.path, underRow(listingBase, entry.path)) } : entry));
        visit({ ...item, entries }, q, here, pointer, query);
      } else if (key === 'matchedLines' && states && Array.isArray(item) && item.every(Number.isSafeInteger)) {
        for (const line of item) add(`${q} hit ${here}:${line}`);
      } else if (key === 'declarations' && Array.isArray(item) && item.every(entry => typeof entry === 'string')) {
        // A declaration is its line, kind and tags; its name is its text. One on a listed line is stated without its
        // name (the line holds it), so that line's text stands for the name.
        const listedText = new Map(
          (Array.isArray(value.matches) ? value.matches : []).filter(match => typeof match === 'string').map(match => NUMBERED.exec(match)).filter(Boolean).map(numbered => [numbered[1], numbered[3]]),
        );
        for (const entry of item) {
          const declared = DECLARATION.exec(canonicalDeclaration(entry));
          if (!declared) {
            add(`${q} decl ${here} ${clean(canonicalRows(entry))}`);
            continue;
          }
          const [, line, kind, name = '', tags = ''] = declared;
          add(`${q} decl ${here}:${line} ${kind} (${tags})`, clean(name || listedText.get(line) || ''));
        }
      } else if (key === 'content' && typeof item === 'string') {
        // Each line, and the lead block it sits in (outline or hit rows, ended by `--`).
        let open = false;
        let hitsLead = false;
        const lines = item.split('\n').map(line => {
          if (LEAD.test(line.trim())) {
            open = true;
            hitsLead = line.trim() === '[hits]';
            return { line, lead: true, marker: true };
          }
          if (line.trim() === '--') open = false;
          return { line, lead: open, hits: open && hitsLead };
        });
        // A `:` row of a match read is a hit (beside its `-` context rows); a read of selected lines marks every row `:`.
        const outline = query?.view === 'symbols';
        const matching = !outline && (query?.matchString !== undefined || lines.some(({ line, lead }) => !lead && NUMBERED.exec(line)?.[2] === '-'));
        // A raw read's window states an empty line it leaves out by the number it skips; a view's gutter skips code.
        const raw = !outline && query?.view !== 'compact' && value.minified !== true;
        let previous;
        for (const { line, lead, hits, marker } of lines) {
          // A `[hits]` row lists hit lines under their declaration: each hit is an item, in either build's form.
          const listed = hits && leadHits(line);
          if (listed) {
            for (const hit of listed.hits) add(`${q} lead ${here}:${hit}`, listed.at);
            previous = undefined;
            continue;
          }
          if (marker) {
            add(nth(`${q} text ${here} ${clean(line)}`));
            previous = undefined;
            continue;
          }
          const span = (lead || outline) && SPAN.exec(line);
          const numbered = !span && NUMBERED.exec(line);
          if (span) add(`${q} line ${here}:${span[1]}-${span[2]}\t${clean(span[3])}`);
          else if (numbered) {
            const number = Number(numbered[1]);
            if (raw && !lead && previous !== undefined && number > previous + 1) for (let empty = previous + 1; empty < number; empty += 1) add(`${q} line ${here}:${empty}\t`);
            add(`${q} line ${here}:${numbered[1]}\t${clean(numbered[3])}`);
            if (matching && !lead && numbered[2] === ':') add(`${q} hit ${here}:${numbered[1]}`);
          }
          // `--` separates two windows of one file: layout, not evidence (docs/TOOL_DATA_CONTRACT.md: pages count
          // source rows, not the -- rows between windows), and where it falls moves with the page size.
          else if (line.trim() && line.trim() !== '--') add(nth(`${q} text ${here} ${clean(line)}`));
          previous = numbered && !lead ? Number(numbered[1]) : undefined;
        }
      } else if (key === 'patch' && typeof item === 'string') {
        for (const line of item.split('\n')) add(nth(`${q} patch ${here} ${clean(line)}`));
      } else if (key === 'matches' && Array.isArray(item)) {
        // A listing's hit lines: its `:` entries (beside `-` context entries); in the tab form, its matchedLines, else
        // every entry; an object hit is its line.
        const declared = (Array.isArray(value.declarations) ? value.declarations : []).map(entry => {
          const parsed = typeof entry === 'string' ? DECLARATION.exec(canonicalDeclaration(entry)) : undefined;
          return parsed ? `@${parsed[1]}:${parsed[2]}:${parsed[3] ?? ''}` : '@?';
        });
        const hitString = match => resolvedTags(canonicalHit(match), declared);
        const strings = item.filter(match => typeof match === 'string').map(match => NUMBERED.exec(hitString(match))).filter(Boolean);
        const marked = strings.some(numbered => numbered[2] !== '\t');
        const stringHits = marked ? strings.filter(numbered => numbered[2] === ':') : Array.isArray(value.matchedLines) ? [] : strings;
        const hitLines = new Set([
          ...stringHits.map(numbered => numbered[1]),
          // A listing's hit lines are its `:` rows and the hits it states apart (matchedLines), in either build.
          ...(Array.isArray(value.matchedLines) ? value.matchedLines.map(String) : []),
          ...item.filter(match => isRecord(match) && Number.isFinite(match.line)).map(match => String(match.line)),
        ]);
        for (const line of hitLines) add(`${q} hit ${here}:${line}`);
        // A listing without matchCount states its file's hit count by the lines it lists, over every page.
        const countKey = `${q} field ${at}/matchCount ${here}`;
        // A cut piece states its file's hit-line count in its pagination total.
        const pieceTotal = Number.isSafeInteger(value.pagination?.total) ? value.pagination.total : undefined;
        if (value.matchCount !== undefined) statedCounts.add(countKey);
        else if (pieceTotal !== undefined) {
          add(`${countKey} = ${pieceTotal}`);
          statedCounts.add(countKey);
        } else fileHits.set(countKey, new Set([...(fileHits.get(countKey) ?? []), ...hitLines]));
        for (const match of item) {
          const numbered = typeof match === 'string' ? NUMBERED.exec(hitString(match)) : undefined;
          if (numbered) add(`${q} match ${here}:${numbered[1]}`, clean(canonicalRows(numbered[3])));
          else if (isRecord(match) && Number.isFinite(match.line)) {
            add(`${q} match ${here}:${match.line}`, typeof match.value === 'string' ? clean(canonicalRows(match.value)) : '');
            // What a hit states beside its line and text stays evidence, tied to the hit.
            for (const [name, extra] of Object.entries(match)) if (name !== 'line' && name !== 'value' && !ignored.has(name)) visit(extra, `${q} match ${here}:${match.line}`, here, `/${name}`, query);
          } else visit(match, q, here, `${pointer}/*`, query);
        }
      } else visit(item, q, here, pointer, query);
    }
  };
  for (const row of rows) {
    if (!isRecord(row)) continue;
    const index = Number.isSafeInteger(row.index) ? row.index : 0;
    const data = row.data;
    if (isRecord(data) && (data.errorCode !== undefined || data.error !== undefined)) continue; // an error row states no evidence
    const query = queries[index];
    visit(data, `q${index}`, isRecord(query) && typeof query.path === 'string' ? clean(query.path) : '', '', isRecord(query) ? query : undefined);
  }
  for (const [item, lines] of fileHits) if (!statedCounts.has(item)) add(`${item} = ${lines.size}`);
  return items;
}

/**
 * The evidence of a `readHits` read's `rows` (a source read of the hit lines a listing left out) as the listing would
 * state it, under query `index` of the call that offered it: each numbered row a `match` with its text, and each hit
 * line a `hit`.
 */
export function readHitsEvidence(rows, index, { replace = {}, queries: asked = [] } = {}) {
  const items = new Map();
  // Each row is a match read's: its `:` rows are hits, and a Markdown `[hits]` span states the section holding them.
  const maxIndex = Math.max(0, ...rows.map(row => (Number.isSafeInteger(row?.index) ? row.index : 0)));
  const queries = Array.from({ length: maxIndex + 1 }, (_, at) => ({
    matchString: [],
    ...(typeof asked[at]?.path === 'string' ? { path: asked[at].path } : {}),
  }));
  const markdown = file => /\.(?:md|mdx|markdown)$/i.test(file);
  for (const [item, texts] of evidenceOf(rows, { queries, replace })) {
    const line = / line (.+:\d+)\t(.*)$/s.exec(item);
    const hit = / hit (.+:\d+)$/.exec(item);
    const lead = / lead (.+):\d+$/.exec(item);
    if (line) items.set(`q${index} match ${line[1]}`, [...(items.get(`q${index} match ${line[1]}`) ?? []), line[2]]);
    else if (hit) items.set(`q${index} hit ${hit[1]}`, texts);
    else if (lead && markdown(lead[1])) {
      for (const text of texts) {
        const span = /^(\d+)-(\d+) (.+)$/s.exec(text);
        if (!span || Number(span[2]) <= Number(span[1])) continue;
        const key = `q${index} decl ${lead[1]}:${span[1]} section (end ${span[2]})`;
        const current = items.get(key) ?? [];
        if (!current.includes(span[3])) items.set(key, [...current, span[3]]);
      }
    }
  }
  return items;
}

/**
 * The items of `base` that `candidate` does not hold. A search hit is the same hit when the candidate has it at
 * the same path and line and its text still contains the base's text (a hit may gain what it states, e.g. where a
 * declaration ends, but may not lose text). A declaration's name matches the listed line that holds it either way.
 */
export function missingFrom(base, candidate) {
  const missing = [];
  for (const [item, texts] of base) {
    const other = candidate.get(item);
    // A declaration's name and the listed line that holds it state one name: either may hold the other.
    const holds = item.includes(' decl ')
      ? text => candidateText => candidateText.includes(text.trim()) || (candidateText.trim() !== '' && text.includes(candidateText.trim()))
      : text => candidateText => candidateText.includes(text.trim());
    if (!other) missing.push(item);
    else if (texts.some(text => !other.some(holds(text)))) missing.push(`${item} (text changed: ${JSON.stringify(texts.find(text => !other.some(holds(text))))})`);
  }
  return missing;
}
