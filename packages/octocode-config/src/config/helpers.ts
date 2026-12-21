import {
  CONFIG_FIELDS,
  DEFAULT_CONFIG_VALUE,
} from './contract.generated.js';

/** Every setting's generated default (the native resolver's base layer). */
export const DEFAULT_CONFIG = Object.freeze(DEFAULT_CONFIG_VALUE);

/**
 * The env var bound to a config field (e.g. `classification.api`), or
 * `undefined` for an unknown path or an env-less field.
 */
export function configFieldEnvName(fieldPath: string): string | undefined {
  return CONFIG_FIELDS.find(candidate => candidate.path === fieldPath)?.env
    ?.name;
}
