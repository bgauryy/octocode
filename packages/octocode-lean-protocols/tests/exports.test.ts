import { describe, expect, it } from 'vitest';
import * as api from '../src/index.js';

describe('public API', () => {
  it('exposes exactly the documented functions and legend', () => {
    expect(Object.keys(api).sort()).toEqual([
      'SIGNATURE_LEGEND',
      'createLeanTool',
      'renderSignature',
      'signatureLegend',
      'simplifyJsonSchema',
      'toLeanSchema',
      'toLeanZod',
      'validateProtocol',
      'validateProtocolAsync',
      'withLeanProtocols',
    ]);
  });
});
