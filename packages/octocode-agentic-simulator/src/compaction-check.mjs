/**
 * Grade a structured recall response against an independently authored fixture.
 * Each obligation is an exact output line. Test free-form meaning separately.
 * @param {string} response
 * @param {{required: string[], superseded: string[]}} fixture
 */
export function checkCompactionRecall(response, fixture) {
  const lines = new Set(response.split(/\r?\n/).map(line => line.trim()));
  const missing = fixture.required.filter(value => !lines.has(value));
  const stale = fixture.superseded.filter(value => response.includes(value));
  return { pass: missing.length === 0 && stale.length === 0, missing, stale };
}
