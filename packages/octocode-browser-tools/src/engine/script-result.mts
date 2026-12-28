// The return value of a `script` module's run(cdp), carried from the sandboxed runner to the reply.
// The runner writes it in its own run folder; the sandbox launcher, outside the sandbox, copies that
// file to the path the adapter chose in its capture folder. The value never rides on the script's
// stdout, whose marker lines the host does not trust, and the host reads only the file it chose.
import { copyFileSync, constants, lstatSync, rmSync, writeFileSync } from 'fs';
import { join } from 'path';
import { errorMessage } from './error-message.mjs';

/** The saved value's file name, in the runner's run folder and in the adapter's capture folder. */
export const SCRIPT_RESULT_NAME = 'script-result.json';
/** Adapter → engine CLI: where this call wants the value (a file in the adapter's capture folder). */
export const SCRIPT_RESULT_ENV = 'OCTO_SCRIPT_RESULT_FILE';
/** Sandbox → runner: this run is a user script, so save what run(cdp) returns. */
export const SCRIPT_RESULT_FLAG = 'CDP_SCRIPT_RESULT';

/**
 * Saves run(cdp)'s value as compact JSON in the run folder, replacing any file the script wrote
 * under that name. Nothing returned leaves no file; a value JSON cannot encode (a cycle, a BigInt,
 * a function) fails the run with the reason.
 */
export function saveScriptResult(outputDir: string, value: unknown) {
  const file = join(outputDir, SCRIPT_RESULT_NAME);
  rmSync(file, { force: true });
  if (value === undefined) return;
  let text: string | undefined;
  try {
    text = JSON.stringify(value);
  } catch (error) {
    throw new Error(
      `run(cdp) completed, but its return value is not JSON: ${errorMessage(error)}; return plain JSON data`,
      { cause: error }
    );
  }
  if (text === undefined)
    throw new Error(
      `run(cdp) completed, but its return value (${typeof value}) is not JSON; return plain JSON data`
    );
  writeFileSync(file, text, { mode: 0o600, flag: 'wx' });
}

/**
 * Copies the run folder's saved value to `destination`. Only a regular file counts (a link the
 * script planted is refused); a run that saved nothing delivers nothing. Returns whether it copied.
 */
export function deliverScriptResult(outputDir: string, destination: string) {
  const source = join(outputDir, SCRIPT_RESULT_NAME);
  let saved;
  try {
    saved = lstatSync(source);
  } catch {
    return false;
  }
  if (!saved.isFile())
    throw new Error(`${SCRIPT_RESULT_NAME} in the run folder is not a file`);
  copyFileSync(source, destination, constants.COPYFILE_EXCL);
  return true;
}
