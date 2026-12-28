import { readFileSync, realpathSync, statSync } from 'node:fs';
import { isAbsolute, relative, resolve, sep } from 'node:path';
import { fileURLToPath } from 'node:url';
import type { Session } from './cdp-connection.mjs';
import { endedByBound } from './error-message.mjs';

/** Hard byte ceiling for any single source map loaded from network, data: URI, or workspace file://. */
export const MAX_SOURCEMAP_BYTES = 32 * 1024 * 1024;

/** Regular source map fields; indexed maps recursively contain complete maps. */
type SourceMapJson = {
  mappings: string;
  sources?: (string | null)[];
  sourceRoot?: string | null;
  names?: string[];
  sourcesContent?: unknown;
};
/** One mapping: generated line/column to source index, line, column and name index (-1: none). */
type Segment = {
  gl: number;
  gc: number;
  si: number;
  sl: number;
  sc: number;
  ni: number;
};
/** `Debugger.scriptParsed` event params the resolver reads. */
type ScriptParsed = {
  scriptId: string;
  url: string;
  sourceMapURL?: string;
  executionContextId?: number;
  executionContextAuxData?: { frameId?: string };
};
export type ParsedMap = {
  segments: Segment[];
  sources: (string | null)[];
  sourceUrls: (string | null)[];
  sourcesContent: (string | null)[];
  names: string[];
};
type PositionMap = Pick<ParsedMap, 'segments' | 'sources' | 'names'>;

const B64 = 'ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/';
const B64_MAP = new Uint8Array(256).fill(255);
for (let i = 0; i < B64.length; i++) B64_MAP[B64.charCodeAt(i)] = i;

function decodeVLQList(str: string) {
  const result: number[] = [];
  let i = 0;
  while (i < str.length) {
    let value = 0,
      shift = 0,
      digit;
    do {
      digit = B64_MAP[str.charCodeAt(i++)];
      if (digit === undefined || digit === 255)
        throw new Error('Malformed source map: invalid VLQ character');
      const payload = digit & 31;
      if (payload) value += payload * 2 ** shift;
      if (value >= 2 ** 32)
        throw new Error('Malformed source map: VLQ exceeds 32 bits');
      shift += 5;
    } while (digit & 32);
    const magnitude = Math.floor(value / 2);
    result.push(value === 1 ? -(2 ** 31) : value % 2 ? -magnitude : magnitude);
  }
  return result;
}

function parseMap(mapJson: SourceMapJson, baseUrl?: string): ParsedMap {
  const root = mapJson.sourceRoot;
  const prefix = root ? `${root}${root.endsWith('/') ? '' : '/'}` : '';
  const sources = (mapJson.sources ?? []).map(source =>
    source === null ? null : `${prefix}${source}`
  );
  const sourceUrls = sources.map(source => {
    if (source === null) return null;
    try {
      return new URL(source, baseUrl).href;
    } catch {
      return null;
    }
  });
  const names = mapJson.names ?? [];
  const contents = Array.isArray(mapJson.sourcesContent)
    ? mapJson.sourcesContent
    : [];
  const sourcesContent = sources.map((_, index) =>
    typeof contents[index] === 'string' ? contents[index] : null
  );
  const segments: Segment[] = [];

  let genLine = 0;
  let srcIdx = 0,
    srcLine = 0,
    srcCol = 0,
    nameIdx = 0;

  for (const lineStr of mapJson.mappings.split(';')) {
    let genCol = 0;
    if (lineStr) {
      for (const segStr of lineStr.split(',')) {
        if (!segStr) continue;
        const fields = decodeVLQList(segStr);
        if (![1, 4, 5].includes(fields.length))
          throw new Error(
            'Malformed source map: a segment needs 1, 4 or 5 fields'
          );
        genCol += fields[0];
        if (!Number.isSafeInteger(genCol) || genCol < 0)
          throw new Error('Malformed source map: invalid generated column');
        if (fields.length === 1) {
          segments.push({
            gl: genLine,
            gc: genCol,
            si: -1,
            sl: 0,
            sc: 0,
            ni: -1,
          });
        }
        if (fields.length >= 4) {
          srcIdx += fields[1];
          srcLine += fields[2];
          srcCol += fields[3];
          const ni = fields.length >= 5 ? nameIdx + fields[4] : -1;
          if (fields.length >= 5) nameIdx += fields[4];
          if (
            !Number.isSafeInteger(srcIdx) ||
            srcIdx < 0 ||
            srcIdx >= sources.length ||
            !Number.isSafeInteger(srcLine) ||
            srcLine < 0 ||
            !Number.isSafeInteger(srcCol) ||
            srcCol < 0 ||
            (fields.length === 5 &&
              (!Number.isSafeInteger(ni) || ni < 0 || ni >= names.length))
          )
            throw new Error(
              'Malformed source map: invalid original position or name index'
            );
          segments.push({
            gl: genLine,
            gc: genCol,
            si: srcIdx,
            sl: srcLine,
            sc: srcCol,
            ni,
          });
        }
      }
    }
    genLine++;
  }

  segments.sort((a, b) => (a.gl !== b.gl ? a.gl - b.gl : a.gc - b.gc));

  return { segments, sources, sourceUrls, sourcesContent, names };
}

const comparePositions = (
  a: Pick<Segment, 'gl' | 'gc'>,
  b: Pick<Segment, 'gl' | 'gc'>
) => a.gl - b.gl || a.gc - b.gc;

function isObject(value: unknown): value is Record<string, unknown> {
  return value !== null && typeof value === 'object' && !Array.isArray(value);
}

/** ECMA-426 section offsets apply their column only to the section's first line. */
function parseIndex(
  sections: unknown,
  baseUrl?: string,
  sectionBaseUrls?: WeakMap<object, string | undefined>
): ParsedMap {
  if (!Array.isArray(sections))
    throw new Error('Malformed source map: sections must be an array');
  const parsed: ParsedMap = {
    segments: [],
    sources: [],
    sourceUrls: [],
    sourcesContent: [],
    names: [],
  };
  let previousOffset: Pick<Segment, 'gl' | 'gc'> | undefined;
  let previousLast: Segment | undefined;
  for (const section of sections) {
    if (!isObject(section) || !isObject(section.offset))
      throw new Error('Malformed source map: section needs an offset object');
    if (section.url !== undefined)
      throw new Error(
        'Source map URL sections are not supported in synchronous parseSourceMap; use resolveAndParseSourceMap'
      );
    const { line, column } = section.offset;
    if (
      typeof line !== 'number' ||
      !Number.isSafeInteger(line) ||
      line < 0 ||
      typeof column !== 'number' ||
      !Number.isSafeInteger(column) ||
      column < 0
    )
      throw new Error(
        'Malformed source map: section offset must contain nonnegative safe integers'
      );
    const offset = { gl: line, gc: column };
    if (previousOffset && comparePositions(offset, previousOffset) < 0)
      throw new Error('Malformed source map: section offsets are not ordered');
    if (previousLast && comparePositions(offset, previousLast) < 0)
      throw new Error('Malformed source map: sections overlap');

    // Embedded maps inherit only the containing map URL; URL-referenced sections use their own resolved URL.
    const childBase = sectionBaseUrls?.get(section) ?? baseUrl;
    const child = decodeMap(section.map, childBase, sectionBaseUrls);
    const sourceOffset = parsed.sources.length;
    const nameOffset = parsed.names.length;
    for (let i = 0; i < child.sources.length; i++) {
      parsed.sources.push(child.sources[i]);
      parsed.sourceUrls.push(child.sourceUrls[i]);
      parsed.sourcesContent.push(child.sourcesContent[i]);
    }
    for (const name of child.names) parsed.names.push(name);
    // A lookup belongs to its section even before that section's first mapping.
    // This also prevents a preceding mapping leaking into an empty section.
    parsed.segments.push({ ...offset, si: -1, sl: 0, sc: 0, ni: -1 });
    for (const segment of child.segments) {
      const gl = segment.gl + line;
      const gc = segment.gc + (segment.gl === 0 ? column : 0);
      if (!Number.isSafeInteger(gl) || !Number.isSafeInteger(gc))
        throw new Error(
          'Malformed source map: section offset exceeds safe position range'
        );
      parsed.segments.push({
        ...segment,
        gl,
        gc,
        si: segment.si < 0 ? -1 : segment.si + sourceOffset,
        ni: segment.ni < 0 ? -1 : segment.ni + nameOffset,
      });
    }
    previousOffset = offset;
    previousLast = parsed.segments.at(-1);
  }
  return parsed;
}

function decodeMap(
  json: unknown,
  baseUrl?: string,
  sectionBaseUrls?: WeakMap<object, string | undefined>
): ParsedMap {
  if (!isObject(json)) throw new Error('Malformed source map: not an object');
  if (json.sections !== undefined)
    return parseIndex(json.sections, baseUrl, sectionBaseUrls);
  const map = json as SourceMapJson;
  if (typeof map.mappings !== 'string' || !Array.isArray(map.sources))
    throw new Error('Malformed source map: mappings or sources missing');
  if (
    map.sources.some(source => source !== null && typeof source !== 'string') ||
    (map.sourceRoot !== undefined &&
      map.sourceRoot !== null &&
      typeof map.sourceRoot !== 'string') ||
    (map.names !== undefined &&
      (!Array.isArray(map.names) ||
        map.names.some(name => typeof name !== 'string')))
  )
    throw new Error(
      'Malformed source map: invalid sources, sourceRoot or names'
    );
  return parseMap(map, baseUrl);
}

/** Original position for a 0-based generated line and column: source, 1-based line, 0-based column, name. */
export function originalPositionFor(
  parsed: PositionMap,
  genLine: number,
  genCol: number
) {
  const { segments, sources, names } = parsed;
  if (!segments.length) return null;

  let lo = 0,
    hi = segments.length - 1,
    best = -1;

  while (lo <= hi) {
    const mid = (lo + hi) >>> 1;
    const s = segments[mid];
    if (s.gl < genLine || (s.gl === genLine && s.gc <= genCol)) {
      if (s.gl === genLine) best = mid;
      lo = mid + 1;
    } else {
      hi = mid - 1;
    }
  }

  if (best === -1) return null;
  const seg = segments[best];
  if (seg.si < 0) return null;

  return {
    sourceIndex: seg.si,
    source: sources[seg.si] ?? null,
    line: seg.sl + 1,
    col: seg.sc,
    name: seg.ni >= 0 ? (names[seg.ni] ?? null) : null,
  };
}

const MAP_BYTES_PER_READ = 1 << 20;

/** The frame a map load is made for: the given one, else the page's main frame. */
async function frameIdOf(cdp: Session, frameId?: string) {
  if (frameId) return frameId;
  const tree = await cdp.send('Page.getFrameTree');
  const id = tree?.frameTree?.frame?.id;
  if (typeof id !== 'string')
    throw new Error('Source map load needs a page frame');
  return id;
}

/** Loads a URL with Chrome's own network stack (cookies, cache, proxy) and reads the whole body. */
async function loadNetworkText(cdp: Session, url: string, frameId?: string) {
  let loaded;
  try {
    loaded = await cdp.send('Network.loadNetworkResource', {
      frameId: await frameIdOf(cdp, frameId),
      url,
      options: { disableCache: false, includeCredentials: true },
    });
  } catch (error) {
    const message = error instanceof Error ? error.message : String(error);
    if (/wasn.t found|not found|not supported/i.test(message))
      throw new Error(
        `Network.loadNetworkResource is unavailable in this Chrome (${message}); source maps cannot be loaded`,
        { cause: error }
      );
    throw error;
  }
  const resource = loaded?.resource;
  if (!resource?.success || !resource.stream) {
    const why = [
      resource?.netError !== undefined
        ? `netError ${resource.netError}${resource.netErrorName ? ` ${resource.netErrorName}` : ''}`
        : null,
      resource?.httpStatusCode !== undefined
        ? `HTTP ${resource.httpStatusCode}`
        : null,
    ].filter(Boolean);
    throw new Error(`Source map load failed: ${why.join(', ') || 'no stream'}`);
  }
  const chunks: Buffer[] = [];
  let totalBytes = 0;
  try {
    for (;;) {
      const part = await cdp.send('IO.read', {
        handle: resource.stream,
        size: MAP_BYTES_PER_READ,
      });
      const chunk = Buffer.from(
        part.data ?? '',
        part.base64Encoded ? 'base64' : 'utf8'
      );
      totalBytes += chunk.length;
      if (totalBytes > MAX_SOURCEMAP_BYTES) {
        throw new Error(
          `Source map exceeds maximum size (${MAX_SOURCEMAP_BYTES} bytes)`
        );
      }
      chunks.push(chunk);
      if (part.eof) break;
    }
  } finally {
    // Cleanup: a bounded capture's session still writes it after its bound, without waiting.
    await cdp
      .send('IO.close', { handle: resource.stream }, undefined, {
        cleanup: true,
      })
      .catch(() => {});
  }
  return Buffer.concat(chunks).toString('utf8');
}

/** Decodes regular or embedded indexed maps; malformed and external URL sections fail explicitly. */
export function parseSourceMap(text: string, baseUrl?: string): ParsedMap {
  if (Buffer.byteLength(text, 'utf8') > MAX_SOURCEMAP_BYTES) {
    throw new Error(
      `Source map exceeds maximum size (${MAX_SOURCEMAP_BYTES} bytes)`
    );
  }
  let json: unknown;
  try {
    json = JSON.parse(text);
  } catch {
    throw new Error('Malformed source map: not valid JSON');
  }
  return decodeMap(json, baseUrl);
}

/** Relative originals use the map's URL; an embedded map uses its containing script. */
export function sourceMapBaseUrl(sourceMapURL: string, scriptUrl: string) {
  if (sourceMapURL.startsWith('data:')) return scriptUrl || undefined;
  return new URL(sourceMapURL, scriptUrl).href;
}

/** The origin a URL is judged by: scheme and host with port. */
function originOf(url: string) {
  const u = new URL(url);
  return `${u.protocol}//${u.host}`;
}

/**
 * Resolves a `file://` source map path and enforces canonical confinement inside `workspace`.
 */
export function resolveWorkspaceFileSourceMap(
  mapFileUrl: string,
  workspace = process.cwd()
): string {
  let rawPath: string;
  try {
    rawPath = fileURLToPath(mapFileUrl);
  } catch {
    throw new Error(`Refused: invalid file:// source map URL ${mapFileUrl}`);
  }
  let realRoot: string;
  try {
    realRoot = realpathSync(workspace);
  } catch {
    realRoot = resolve(workspace);
  }
  let realMap: string;
  try {
    realMap = realpathSync(rawPath);
  } catch {
    const resolvedCandidate = resolve(rawPath);
    const relCandidate = relative(realRoot, resolvedCandidate);
    if (
      relCandidate === '' ||
      relCandidate.startsWith(`..${sep}`) ||
      relCandidate === '..' ||
      isAbsolute(relCandidate)
    ) {
      throw new Error(
        `Refused: file:// source map escapes workspace root (${mapFileUrl})`
      );
    }
    throw new Error(`Source map load failed: file not found (${mapFileUrl})`);
  }
  const rel = relative(realRoot, realMap);
  if (
    rel === '' ||
    rel.startsWith(`..${sep}`) ||
    rel === '..' ||
    isAbsolute(rel)
  ) {
    throw new Error(
      `Refused: file:// source map escapes workspace root (${mapFileUrl})`
    );
  }
  const info = statSync(realMap);
  if (!info.isFile()) {
    throw new Error(`Refused: file:// source map is not a regular file`);
  }
  if (info.size > MAX_SOURCEMAP_BYTES) {
    throw new Error(
      `Source map exceeds maximum size (${MAX_SOURCEMAP_BYTES} bytes)`
    );
  }
  return readFileSync(realMap, 'utf8');
}

/**
 * A script's map text: a data: URI decodes locally; an http(s) map loads through the page's Chrome
 * (Network.loadNetworkResource) only when it shares the script's origin; a file: map is allowed
 * only when the script itself is a workspace-confined file: URL and the map stays inside workspace root.
 */
export async function readScriptMapText(
  cdp: Session,
  sourceMapURL: string,
  scriptUrl: string,
  frameId?: string,
  workspace = process.cwd()
): Promise<string> {
  if (sourceMapURL.startsWith('data:')) {
    const text = decodeDataUri(sourceMapURL);
    if (text === null) throw new Error('Malformed source map: bad data: URI');
    return text;
  }
  if (sourceMapURL.startsWith('file:')) {
    if (!scriptUrl || !scriptUrl.startsWith('file:')) {
      throw new Error(
        `Refused: file:// source map not allowed for non-file script ${scriptUrl || '(none)'}`
      );
    }
    resolveWorkspaceFileSourceMap(scriptUrl, workspace);
    return resolveWorkspaceFileSourceMap(sourceMapURL, workspace);
  }
  if (!scriptUrl)
    throw new Error('Refused: a relative source map needs a script URL');
  const mapUrl = new URL(sourceMapURL, scriptUrl).href;
  if (mapUrl.startsWith('file:')) {
    if (!scriptUrl.startsWith('file:')) {
      throw new Error(
        `Refused: file:// source map not allowed for non-file script ${scriptUrl}`
      );
    }
    resolveWorkspaceFileSourceMap(scriptUrl, workspace);
    return resolveWorkspaceFileSourceMap(mapUrl, workspace);
  }
  if (!/^https?:/.test(mapUrl))
    throw new Error(`Refused: unsupported source map scheme ${mapUrl}`);
  if (originOf(mapUrl) !== originOf(scriptUrl))
    throw new Error(
      `Refused: source map origin ${originOf(mapUrl)} differs from script origin ${originOf(scriptUrl)}`
    );
  return loadNetworkText(cdp, mapUrl, frameId);
}

/** The text of a data: URI (base64 or percent-encoded); null when malformed. */
function decodeDataUri(sourceMapURL: string): string | null {
  const b64start = sourceMapURL.indexOf('base64,');
  if (b64start !== -1) {
    const encoded = sourceMapURL.slice(b64start + 7);
    if (Math.floor((encoded.length * 3) / 4) > MAX_SOURCEMAP_BYTES) {
      throw new Error(
        `Source map exceeds maximum size (${MAX_SOURCEMAP_BYTES} bytes)`
      );
    }
    const buf = Buffer.from(encoded, 'base64');
    if (buf.length > MAX_SOURCEMAP_BYTES) {
      throw new Error(
        `Source map exceeds maximum size (${MAX_SOURCEMAP_BYTES} bytes)`
      );
    }
    return buf.toString('utf8');
  }
  const comma = sourceMapURL.indexOf(',');
  if (comma === -1) return null;
  try {
    const decoded = decodeURIComponent(sourceMapURL.slice(comma + 1));
    if (Buffer.byteLength(decoded, 'utf8') > MAX_SOURCEMAP_BYTES) {
      throw new Error(
        `Source map exceeds maximum size (${MAX_SOURCEMAP_BYTES} bytes)`
      );
    }
    return decoded;
  } catch (err) {
    if (err instanceof Error && /exceeds maximum size/.test(err.message)) {
      throw err;
    }
    return null;
  }
}

const MAX_SECTION_DEPTH = 4;
const MAX_SECTION_LOADS = 128;

function parseMapJson(text: string): unknown {
  try {
    return JSON.parse(text);
  } catch {
    throw new Error('Malformed source map: not valid JSON');
  }
}

/**
 * Loads a script's source map and resolves any ECMA-426 `sections[].url` entries through Chrome's
 * network stack under the same origin boundary as the root script.
 */
export async function resolveAndParseSourceMap(
  cdp: Session,
  sourceMapURL: string,
  scriptUrl: string,
  frameId?: string
): Promise<{ mapText: string; parsed: ParsedMap }> {
  const mapText = await readScriptMapText(
    cdp,
    sourceMapURL,
    scriptUrl,
    frameId
  );
  const rootBase = sourceMapBaseUrl(sourceMapURL, scriptUrl);
  const sectionBaseUrls = new WeakMap<object, string | undefined>();
  const cache = new Map<string, string>();
  let loads = 0;

  const expand = async (
    json: unknown,
    baseUrl: string | undefined,
    ancestors: Set<string>,
    depth: number
  ): Promise<unknown> => {
    if (!isObject(json) || !Array.isArray(json.sections)) return json;
    if (depth > MAX_SECTION_DEPTH)
      throw new Error(
        'Malformed source map: nested section depth exceeds limit'
      );
    const expandedSections: unknown[] = [];
    for (const section of json.sections) {
      if (!isObject(section) || section.url === undefined) {
        if (
          isObject(section) &&
          isObject(section.map) &&
          section.map.sections !== undefined
        ) {
          const child = await expand(
            section.map,
            baseUrl,
            ancestors,
            depth + 1
          );
          const copy = { ...section, map: child };
          sectionBaseUrls.set(copy, baseUrl);
          expandedSections.push(copy);
        } else {
          expandedSections.push(section);
        }
        continue;
      }
      if (section.map !== undefined)
        throw new Error(
          'Malformed source map: section cannot specify both url and map'
        );
      if (typeof section.url !== 'string' || !section.url)
        throw new Error(
          'Malformed source map: section url must be a nonempty string'
        );
      if (++loads > MAX_SECTION_LOADS)
        throw new Error(
          'Malformed source map: section url count exceeds limit'
        );
      let sectionText: string;
      let childBase: string | undefined;
      let nextAncestors = ancestors;
      if (section.url.startsWith('data:')) {
        sectionText = await readScriptMapText(
          cdp,
          section.url,
          scriptUrl,
          frameId
        );
        childBase = baseUrl;
      } else {
        if (!baseUrl)
          throw new Error(
            'Refused: a relative source map section needs a base URL'
          );
        let resolvedUrl: string;
        try {
          resolvedUrl = new URL(section.url, baseUrl).href;
        } catch {
          throw new Error('Malformed source map: invalid section url');
        }
        if (ancestors.has(resolvedUrl))
          throw new Error(
            `Malformed source map: cyclic section url ${resolvedUrl}`
          );
        const cached = cache.get(resolvedUrl);
        sectionText =
          cached ??
          (await readScriptMapText(cdp, resolvedUrl, scriptUrl, frameId));
        if (cached === undefined) cache.set(resolvedUrl, sectionText);
        childBase = resolvedUrl;
        nextAncestors = new Set(ancestors);
        nextAncestors.add(resolvedUrl);
      }
      const childJson = await expand(
        parseMapJson(sectionText),
        childBase,
        nextAncestors,
        depth + 1
      );
      const replaced = { offset: section.offset, map: childJson };
      sectionBaseUrls.set(replaced, childBase);
      expandedSections.push(replaced);
    }
    return { ...json, sections: expandedSections };
  };

  const initialAncestors = new Set<string>();
  if (rootBase && !sourceMapURL.startsWith('data:'))
    initialAncestors.add(rootBase);
  const expanded = await expand(
    parseMapJson(mapText),
    rootBase,
    initialAncestors,
    0
  );
  return {
    mapText,
    parsed: decodeMap(expanded, rootBase, sectionBaseUrls),
  };
}

/**
 * Resolves generated positions through each parsed script's source map. `deadline` (epoch ms)
 * bounds the Debugger setup calls: none waits for its answer past it. With `setup` (a capture's
 * setup, which shares its bound), the Debugger calls go through it instead: one unanswered there is
 * named by that setup, and the resolver still returns, without maps for scripts it never saw.
 * On a reused tab Debugger.enable replays the scripts of the document already loaded: once the
 * caller marks where its document begins (`documentStarts`, before it navigates), `loads`,
 * `settle` and `loading` cover only the scripts parsed after that mark.
 */
export async function createSourceMapResolver(
  cdp: Session,
  {
    deadline,
    setup,
  }: {
    deadline?: number;
    setup?: { send(method: string, params?: object): Promise<unknown> };
  } = {}
) {
  const parsedMaps = new Map<string, PositionMap | null>();

  const stats = { withMap: 0, withoutMap: 0, loaded: 0, failed: 0 };

  /** Each map load, by the order its script was parsed in. */
  const loadPromises: { order: number; load: Promise<void> }[] = [];
  /** Script URL and parse order of each source map still loading, by script id. */
  const loading = new Map<string, { url: string; order: number }>();
  let scriptsParsed = 0;
  /** Scripts parsed from this order on belong to the checked document. */
  let documentFrom = 0;
  const current = () =>
    loadPromises
      .filter(entry => entry.order >= documentFrom)
      .map(entry => entry.load);
  const bound = () =>
    deadline === undefined
      ? undefined
      : { timeoutMs: Math.max(1, deadline - Date.now()) };

  const scriptParsed = (event: ScriptParsed) => {
    const { scriptId, url, sourceMapURL } = event;
    if (!sourceMapURL) {
      stats.withoutMap++;
      return;
    }

    stats.withMap++;
    const order = scriptsParsed++;
    loading.set(scriptId, { url: url || `script ${scriptId}`, order });

    const loadMap = async () => {
      try {
        const { parsed } = await resolveAndParseSourceMap(
          cdp,
          sourceMapURL,
          url,
          event.executionContextAuxData?.frameId
        );
        // Stack lookup retains positions only; embedded source bodies belong to saved artifacts.
        parsedMaps.set(scriptId, {
          segments: parsed.segments,
          sources: parsed.sources,
          names: parsed.names,
        });
        stats.loaded++;
        loading.delete(scriptId);
      } catch (error) {
        // A load the capture's bound ended is still unresolved for that reason: listed by loading().
        if (endedByBound(error)) return;
        stats.failed++;
        parsedMaps.set(scriptId, null);
        loading.delete(scriptId);
      }
    };

    loadPromises.push({ order, load: loadMap() });
  };
  // Enabling Debugger replays scripts that already exist in this target.
  cdp.on('Debugger.scriptParsed', scriptParsed);
  try {
    if (setup) {
      await setup.send('Debugger.enable');
      await setup.send('Debugger.setSkipAllPauses', { skip: true });
    } else {
      await cdp.send('Debugger.enable', {}, undefined, bound());
      await cdp.send(
        'Debugger.setSkipAllPauses',
        { skip: true },
        undefined,
        bound()
      );
    }
  } catch (error) {
    cdp.off('Debugger.scriptParsed', scriptParsed);
    throw error;
  }

  return {
    /**
     * Marks where the checked document begins (call it before navigating): scripts parsed so far
     * (Debugger.enable's replay of the document already in the tab) are no longer waited for or
     * listed; their maps still resolve stacks logged before the check.
     */
    documentStarts() {
      documentFrom = scriptsParsed;
    },

    /** Settles once every source map of the checked document seen so far loaded or failed. */
    loads: () => Promise.allSettled(current()),

    /**
     * Waits until every source map of the checked document seen so far loaded or failed, or
     * `timeoutMs` passed; without `timeoutMs`, until each answered. `loading()` names what is
     * still loading after it.
     */
    async settle(timeoutMs?: number) {
      if (timeoutMs === undefined) {
        await Promise.allSettled(current());
        return;
      }
      let timer: NodeJS.Timeout | undefined;
      try {
        await Promise.race([
          Promise.allSettled(current()),
          new Promise(r => {
            timer = setTimeout(r, timeoutMs);
          }),
        ]);
      } finally {
        if (timer) clearTimeout(timer);
      }
    },

    /**
     * Script URLs of the checked document whose source map is still loading, each once: their
     * positions stay generated. A reused tab parses the same script again under a new id when it
     * loads the page again.
     */
    loading() {
      return [
        ...new Set(
          [...loading.values()]
            .filter(entry => entry.order >= documentFrom)
            .map(entry => entry.url)
        ),
      ];
    },

    resolve(scriptId: string, line: number, col: number) {
      const parsed = parsedMaps.get(scriptId);
      if (!parsed) return null;
      return originalPositionFor(parsed, line, col);
    },

    hasMap(scriptId: string) {
      const m = parsedMaps.get(scriptId);
      return m !== null && m !== undefined;
    },

    printSummary() {
      const total = stats.withMap + stats.withoutMap;
      console.log(
        `[SOURCEMAP] ${total} scripts: ` +
          `${stats.loaded} maps loaded, ` +
          `${stats.failed} failed, ` +
          `${stats.withoutMap} had no map`
      );
    },
  };
}
