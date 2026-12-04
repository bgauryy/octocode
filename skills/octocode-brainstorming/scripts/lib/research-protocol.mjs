import { createHash } from 'node:crypto';
import { statSync } from 'node:fs';
import { resolve } from 'node:path';

export const CLAIM_STATUSES = new Set(['supported', 'contradicted', 'unresolved']);
export const CLAIM_KINDS = ['fact', 'hypothesis'];
const CONTROL_ROLES = ['positive', 'negative', 'fidelity'];
const OUTCOMES = ['supports', 'refutes', 'inconclusive', 'invalid'];
const text = (value) => typeof value === 'string' && value.trim().length > 0;
const normalized = (value) => value.trim().replace(/\s+/g, ' ').toLowerCase();
const object = (value) => value && typeof value === 'object' && !Array.isArray(value);

function reject(row, message) { throw new Error(`${row.at}: ${message}`); }
function fields(row, value, names, label) {
  if (!object(value)) reject(row, `${label} must be an object`);
  for (const name of Object.keys(value)) if (!names.includes(name)) reject(row, `${label}.${name} is not a declared field`);
}
function requireText(row, value, label) {
  if (!text(value)) reject(row, `${label} must be a non-empty string`);
}
function canonical(value) {
  if (Array.isArray(value)) return value.map(canonical);
  if (!object(value)) return value;
  return Object.fromEntries(Object.keys(value).sort().map((key) => [key, canonical(value[key])]));
}

/** Bind a test to its scoped proposition and complete prospective protocol, independent of key order. */
export function protocolDigest(row) {
  const { id, kind, question, claim, rival, refutedBy, protocol } = row;
  return createHash('sha256').update(JSON.stringify(canonical({ id, kind, question, claim, rival, refutedBy, protocol }))).digest('hex');
}

/** Validate declared protocol/result structure; scientific adequacy and honest observations still need review. */
export function validateProtocol(row) {
  const p = row.protocol;
  fields(row, p, ['version', 'method', 'test', 'predictions', 'assumptions', 'controls', 'measures', 'analysis', 'stoppingRule', 'outcomes', 'amendment'], 'protocol');
  if (!Number.isSafeInteger(p.version) || p.version < 1) reject(row, 'protocol.version must be a positive integer');
  if (!['source', 'poc'].includes(p.method)) reject(row, 'protocol.method must be source or poc');
  for (const name of ['test', 'measures', 'analysis', 'stoppingRule']) requireText(row, p[name], `protocol.${name}`);
  if (p.version > 1 || p.amendment != null) requireText(row, p.amendment, 'protocol.amendment');
  fields(row, p.predictions, ['hypothesis', 'rival'], 'protocol.predictions');
  for (const name of ['hypothesis', 'rival']) requireText(row, p.predictions[name], `protocol.predictions.${name}`);
  if (normalized(p.predictions.hypothesis) === normalized(p.predictions.rival)) reject(row, 'protocol.predictions must distinguish the hypothesis from its rival');
  if (!Array.isArray(p.assumptions) || p.assumptions.some((a) => !text(a))) reject(row, 'protocol.assumptions must be an array of non-empty strings (empty means none declared)');
  fields(row, p.controls, CONTROL_ROLES, 'protocol.controls');
  for (const role of CONTROL_ROLES) {
    const control = p.controls[role];
    fields(row, control, ['check', 'notApplicable'], `protocol.controls.${role}`);
    if (Object.keys(control).length !== 1) reject(row, `protocol.controls.${role} needs exactly one check or notApplicable reason`);
    requireText(row, control.check ?? control.notApplicable, `protocol.controls.${role}`);
  }
  fields(row, p.outcomes, OUTCOMES, 'protocol.outcomes');
  for (const name of OUTCOMES) requireText(row, p.outcomes[name], `protocol.outcomes.${name}`);
  if (new Set(OUTCOMES.map((name) => normalized(p.outcomes[name]))).size !== OUTCOMES.length) reject(row, 'protocol.outcomes must distinguish support, refutation, inconclusive and invalid results');
  const digest = protocolDigest(row);
  if (row.result != null) validateResult(row, digest);
  return { id: row.id, version: p.version, digest, method: p.method, test: p.test, status: p.method === 'source' ? 'notApplicable' : row.result?.status ?? 'unrun' };
}

function validateResult(row, digest) {
  const r = row.result;
  if (row.protocol.method !== 'poc') reject(row, 'result records belong to a poc protocol; source evidence belongs in the verified ledger');
  fields(row, r, ['protocolDigest', 'status', 'claimStatus', 'observed', 'evidence', 'controls'], 'result');
  if (r.protocolDigest !== digest) reject(row, 'result protocol digest does not match the scoped protocol; preserve the old result with its old plan');
  if (!['valid', 'invalid', 'inconclusive'].includes(r.status)) reject(row, 'result.status must be valid, invalid or inconclusive; omit result for an unrun test');
  if (!CLAIM_STATUSES.has(r.claimStatus)) reject(row, 'result.claimStatus must be supported, contradicted or unresolved');
  if (r.status !== 'valid' && r.claimStatus !== 'unresolved') reject(row, 'an invalid or inconclusive result must leave the claim unresolved');
  for (const name of ['observed', 'evidence']) requireText(row, r[name], `result.${name}`);
  fields(row, r.controls, CONTROL_ROLES, 'result.controls');
  for (const role of CONTROL_ROLES) {
    const outcome = r.controls[role];
    const exempt = row.protocol.controls[role].notApplicable != null;
    if (exempt ? outcome !== 'notApplicable' : !['pass', 'fail'].includes(outcome)) reject(row, `result.controls.${role} must match the protocol's declared check or exemption`);
    if (outcome === 'fail' && r.status !== 'invalid') reject(row, 'a failed control requires an invalid result');
  }
  try {
    if (!statSync(resolve(row.baseDir ?? '.', r.evidence)).isFile()) throw new Error('not a file');
  } catch { reject(row, 'result.evidence must name an existing file, relative to the plan file or absolute'); }
}

/** Compare with the preserved snapshot; a changed prospective protocol cannot silently keep its version. */
export function validateRevision(row, previous) {
  if (!previous) {
    if (row.result != null) reject(row, 'a POC result requires --previous-plan with its preserved pre-run protocol');
    if (row.protocol.version !== 1) reject(row, 'a revised protocol requires --previous-plan with its preceding version');
    return;
  }
  if (previous.kind !== 'hypothesis') reject(row, 'changing a fact into a hypothesis requires a new claim id');
  if (protocolDigest(row) === protocolDigest(previous)) return;
  if (row.result != null) reject(row, 'a result requires the matching pre-run protocol snapshot; validate a revised protocol before executing it');
  if (row.protocol.version !== previous.protocol.version + 1) reject(row, 'a changed protocol requires the next version and the preserved --previous-plan');
  requireText(row, row.protocol.amendment, 'protocol.amendment');
}
