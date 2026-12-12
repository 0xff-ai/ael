import { describe, expect, it } from 'bun:test';
import { analyzeDiffOutput } from './gate.ts';

describe('analyzeDiffOutput', () => {
  it('detects contract text and locked change warnings independently', () => {
    expect(analyzeDiffOutput('No changes')).toEqual({
      contractTextChanged: false,
      lockedChanges: false,
    });
    expect(analyzeDiffOutput('Contract text changed — review required')).toEqual({
      contractTextChanged: true,
      lockedChanges: false,
    });
    expect(analyzeDiffOutput('Locked changes — review required')).toEqual({
      contractTextChanged: false,
      lockedChanges: true,
    });
  });
});
