// Cookies and localStorage of a Firefox browser as Playwright storage-state files, over BiDi storage.* commands.
import {
  existsSync,
  mkdirSync,
  readFileSync,
  realpathSync,
  writeFileSync,
} from 'node:fs';
import { dirname, isAbsolute, resolve } from 'node:path';
import {
  filterCookies,
  filterStorageStateOrigins,
  readStorageStateCookies,
  readStorageStateOrigins,
  toStorageStateCookie,
  type CookieRecord,
  type StorageStateOrigin,
} from '../cookie-jar.mjs';
import type { BidiClient } from './bidi.mjs';

export type CookieSpec = {
  from?: unknown;
  domains?: string[];
  urls?: string[];
  exportStorageState?: string;
  dryRun?: boolean;
};

const CHROME_SOURCE =
  'Firefox reads cookies only from a storage-state file: pass cookies.from as { storageState: "<file>" } (save one with flow save-storage-state). "default", port and profile sources read a Chrome profile.';

/** The storage-state file of a cookies spec; refuses sources that belong to Chrome. */
export function storageStatePath(spec: CookieSpec): string | undefined {
  const from = spec.from;
  if (from === undefined) {
    if (spec.exportStorageState) return undefined;
    throw new Error(CHROME_SOURCE);
  }
  if (typeof from !== 'object' || from === null) throw new Error(CHROME_SOURCE);
  const state = (from as { storageState?: unknown }).storageState;
  if (typeof state !== 'string' || !state) throw new Error(CHROME_SOURCE);
  return state;
}

const within = (path: string, root: string) =>
  path === root || path.startsWith(root.endsWith('/') ? root : `${root}/`);

function real(path: string) {
  try {
    return realpathSync(path);
  } catch {
    return path;
  }
}

/** `file` resolved against the workspace; it must sit inside the workspace or the .octocode output directory. */
export function stateFileInside(
  file: string,
  workspace: string,
  outputBase: string
): string {
  const path = isAbsolute(file) ? file : resolve(workspace, file);
  // Resolve the folder that exists: the file itself may not yet.
  const folder = real(dirname(path));
  const target = `${folder}/${path.slice(dirname(path).length + 1)}`;
  if (![workspace, outputBase].some(root => within(target, real(root))))
    throw new Error(
      `storage-state file must stay inside the workspace or .octocode output directory: ${file}`
    );
  return path;
}

const SAME_SITE: Record<string, string> = {
  Strict: 'strict',
  Lax: 'lax',
  None: 'none',
};

function toBidiCookie(cookie: CookieRecord) {
  let domain = cookie.domain || '';
  if (!domain && cookie.url) {
    try {
      domain = new URL(cookie.url).hostname;
    } catch {
      domain = '';
    }
  }
  if (!domain) throw new Error(`cookie ${cookie.name} has no domain or url`);
  const expires =
    typeof cookie.expires === 'number' && cookie.expires > 0 && !cookie.session
      ? Math.floor(cookie.expires)
      : undefined;
  return {
    name: cookie.name,
    value: { type: 'string', value: cookie.value },
    domain,
    path: cookie.path || '/',
    httpOnly: Boolean(cookie.httpOnly),
    secure: Boolean(cookie.secure),
    sameSite: SAME_SITE[String(cookie.sameSite)] ?? 'lax',
    ...(expires === undefined ? {} : { expiry: expires }),
  };
}

export type CookieImport = {
  imported: number;
  skipped: number;
  domains: string[];
  cookieNames: string[];
  origins: StorageStateOrigin[];
};

const hostMatches = (cookieDomain: string, domain: string) => {
  const host = cookieDomain.replace(/^\./, '').toLowerCase();
  const want = domain.replace(/^\./, '').toLowerCase();
  return host === want || host.endsWith(`.${want}`);
};

/** Reads a storage-state file and sets its cookies (narrowed by domains and urls) through storage.setCookie. */
export async function importCookies(
  client: BidiClient,
  spec: CookieSpec,
  file: string
): Promise<CookieImport> {
  const raw: unknown = JSON.parse(readFileSync(file, 'utf8'));
  let cookies = readStorageStateCookies(raw);
  let origins = readStorageStateOrigins(raw);
  if (spec.urls?.length) {
    cookies = filterCookies(cookies, spec.urls);
    origins = filterStorageStateOrigins(origins, spec.urls);
  }
  if (spec.domains?.length) {
    const domains = spec.domains;
    cookies = cookies.filter(c =>
      domains.some(d => hostMatches(c.domain || '', d))
    );
  }
  const names: string[] = [];
  const used = new Set<string>();
  let skipped = 0;
  for (const cookie of cookies) {
    let bidi: ReturnType<typeof toBidiCookie>;
    try {
      bidi = toBidiCookie(cookie);
    } catch {
      skipped++;
      continue;
    }
    if (spec.dryRun) {
      names.push(cookie.name);
      used.add(bidi.domain);
      continue;
    }
    try {
      await client.send('storage.setCookie', { cookie: bidi });
      names.push(cookie.name);
      used.add(bidi.domain);
    } catch {
      skipped++;
    }
  }
  return {
    imported: names.length,
    skipped,
    domains: [...used].sort(),
    cookieNames: [...new Set(names)],
    origins,
  };
}

type BidiCookieRow = {
  name: string;
  value: { type?: string; value?: string };
  domain: string;
  path: string;
  httpOnly?: boolean;
  secure?: boolean;
  sameSite?: string;
  expiry?: number;
};

/** Every cookie of the browser as Playwright storage-state cookies. */
export async function readBrowserCookies(client: BidiClient) {
  const reply = (await client.send('storage.getCookies', {})) as {
    cookies?: BidiCookieRow[];
  };
  return (reply.cookies ?? []).map(row => {
    const text = row.value?.value ?? '';
    const value =
      row.value?.type === 'base64'
        ? Buffer.from(text, 'base64').toString()
        : text;
    return toStorageStateCookie({
      name: row.name,
      value,
      domain: row.domain,
      path: row.path,
      httpOnly: row.httpOnly,
      secure: row.secure,
      sameSite:
        row.sameSite === 'strict'
          ? 'Strict'
          : row.sameSite === 'none'
            ? 'None'
            : 'Lax',
      session: row.expiry === undefined,
      expires: row.expiry ?? -1,
    });
  });
}

/** Writes `{cookies, origins}` with owner-only access; refuses to overwrite nothing silently (it replaces). */
export function writeStorageState(
  file: string,
  cookies: unknown[],
  origins: StorageStateOrigin[] = []
) {
  if (!existsSync(dirname(file)))
    mkdirSync(dirname(file), { recursive: true, mode: 0o700 });
  writeFileSync(file, `${JSON.stringify({ cookies, origins }, null, 2)}\n`, {
    mode: 0o600,
  });
}

/** Page script source: seeds localStorage entries of this origin. */
export const SEED_LOCAL_STORAGE = `function(items) { for (const item of JSON.parse(items)) localStorage.setItem(item.name, item.value); return true; }`;
