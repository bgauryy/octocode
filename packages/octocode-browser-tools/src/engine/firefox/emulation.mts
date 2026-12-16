// open.emulation on Firefox: BiDi emulation.* and browsingContext.setViewport. A command an older Firefox lacks
// becomes a warning in the open reply instead of failing open. Color scheme and reduced motion are profile
// prefs (BiDi has no command for them in this Firefox), applied when the browser starts.
import type { BidiClient } from './bidi.mjs';
import { BidiError } from './bidi.mjs';

export type Emulation = Record<string, unknown>;
export type EmulationReport = { applied: string[]; warnings: string[] };

/** Profile prefs for the emulation keys that only a pref can set. */
export function emulationPrefs(
  emulation: Emulation | undefined
): Record<string, number> {
  const prefs: Record<string, number> = {};
  if (!emulation) return prefs;
  if (emulation.colorScheme === 'dark') prefs['ui.systemUsesDarkTheme'] = 1;
  else if (emulation.colorScheme === 'light')
    prefs['ui.systemUsesDarkTheme'] = 0;
  if (typeof emulation.reducedMotion === 'boolean')
    prefs['ui.prefersReducedMotion'] = emulation.reducedMotion ? 1 : 0;
  return prefs;
}

const isMissing = (error: unknown) =>
  error instanceof BidiError &&
  /unknown command|unsupported operation|invalid argument/.test(error.code);

/** Scope of one override: every tab of the default user context, else this tab only. */
async function scoped(
  client: BidiClient,
  method: string,
  params: Record<string, unknown>,
  context: string
) {
  try {
    await client.send(method, { ...params, userContexts: ['default'] });
  } catch (error) {
    if (!isMissing(error)) throw error;
    await client.send(method, { ...params, contexts: [context] });
  }
}

/** The origin of an http(s) URL, else undefined. */
const originOf = (url: string | undefined) => {
  try {
    const parsed = new URL(url ?? '');
    return /^https?:$/.test(parsed.protocol) ? parsed.origin : undefined;
  } catch {
    return undefined;
  }
};

/** Applies one validated emulation; returns the keys applied and a warning per key Firefox could not honour. */
export async function applyEmulation(
  client: BidiClient,
  context: string,
  emulation: Emulation,
  pageUrl?: string
): Promise<EmulationReport> {
  const applied: string[] = [];
  const warnings: string[] = [];
  const reset = emulation.reset === true;
  const attempt = async (key: string, run: () => Promise<unknown>) => {
    try {
      await run();
      applied.push(key);
    } catch (error) {
      warnings.push(
        `${key} not applied: ${error instanceof Error ? error.message : String(error)}`
      );
    }
  };
  const value = <T,>(set: T | undefined): T | null =>
    reset ? null : (set ?? null);
  if (reset || emulation.width !== undefined || emulation.height !== undefined)
    await attempt('viewport', async () => {
      if (reset) {
        await client.send('browsingContext.setViewport', {
          context,
          viewport: null,
          devicePixelRatio: null,
        });
        return;
      }
      const size = (await client.send('script.evaluate', {
        expression: '[innerWidth, innerHeight]',
        target: { context },
        awaitPromise: false,
      })) as { result?: { value?: { value: number }[] } };
      const [w, h] = (size.result?.value ?? []).map(v => v.value);
      await client.send('browsingContext.setViewport', {
        context,
        viewport: {
          width: Number(emulation.width ?? w ?? 1280),
          height: Number(emulation.height ?? h ?? 720),
        },
        ...(emulation.deviceScaleFactor === undefined
          ? {}
          : { devicePixelRatio: Number(emulation.deviceScaleFactor) }),
      });
    });
  else if (emulation.deviceScaleFactor !== undefined)
    await attempt('deviceScaleFactor', () =>
      client.send('browsingContext.setViewport', {
        context,
        devicePixelRatio: Number(emulation.deviceScaleFactor),
      })
    );
  if (reset || emulation.userAgent !== undefined)
    await attempt('userAgent', () =>
      scoped(
        client,
        'emulation.setUserAgentOverride',
        { userAgent: value(emulation.userAgent) },
        context
      )
    );
  if (reset || emulation.timezone !== undefined)
    await attempt('timezone', () =>
      scoped(
        client,
        'emulation.setTimezoneOverride',
        { timezone: value(emulation.timezone) },
        context
      )
    );
  if (reset || emulation.locale !== undefined)
    await attempt('locale', () =>
      scoped(
        client,
        'emulation.setLocaleOverride',
        { locale: value(emulation.locale) },
        context
      )
    );
  const geo = emulation.geolocation as
    { latitude: number; longitude: number; accuracy?: number } | undefined;
  if (reset || geo)
    await attempt('geolocation', async () => {
      await scoped(
        client,
        'emulation.setGeolocationOverride',
        {
          coordinates: geo
            ? {
                latitude: geo.latitude,
                longitude: geo.longitude,
                ...(geo.accuracy === undefined
                  ? {}
                  : { accuracy: geo.accuracy }),
              }
            : null,
        },
        context
      );
      const origin = originOf(pageUrl);
      if (geo && origin)
        await client.send('permissions.setPermission', {
          descriptor: { name: 'geolocation' },
          state: 'granted',
          origin,
        });
      else if (geo)
        warnings.push(
          'geolocation permission not granted: open with an http(s) url so the page origin can be allowed'
        );
    });
  for (const key of ['cpuThrottle', 'touch', 'mobile'])
    if (emulation[key] !== undefined)
      warnings.push(`${key} is not available on Firefox`);
  return { applied, warnings };
}
