/**
 * Every graphQuery operation an agent can send has an output form: a new
 * operation whose answers the output contract does not name is withheld as a
 * contract violation at run time.
 */
import { expect, it } from 'vitest';
import { DIRECT_TOOL_DEFINITIONS } from '@octocodeai/octocode-core/schema';
import { sentForms } from '@octocodeai/octocode-core/schema';
import { operationValues } from './support.ts';
import { GraphEvidenceResultsSchema } from '../rows/evidence.ts';

it('names every graphQuery input operation in the output contract', () => {
  const tool = DIRECT_TOOL_DEFINITIONS.find(t => t.name === 'graphQuery');
  expect(tool).toBeDefined();
  const sent = [...new Set(sentForms(tool!).flatMap(operationValues))].sort();
  const answered = GraphEvidenceResultsSchema.options
    .flatMap(form => {
      const operation = form.shape.operation;
      const inner = 'unwrap' in operation ? operation.unwrap() : operation;
      return 'options' in inner ? inner.options : [inner.value];
    })
    .sort();
  expect(answered).toEqual(sent);
});
