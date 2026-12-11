import { describe, expect, it } from 'vitest';
import { CheckReport } from '../ael/schema';
import { fixture } from '../testing/live';
import { coverageMeter } from './meter';

const coverage = (path: string) => {
  const r = fixture(path, CheckReport);
  if (r.status !== 'evaluated') throw new Error('fixture evaluates');
  return r.coverage;
};

describe('coverageMeter', () => {
  it('fills the bar by modelled over total', () => {
    expect(coverageMeter(coverage('scenarios/drift/check.json'))).toEqual({
      text: '2 / 3',
      fraction: 2 / 3,
    });
    expect(coverageMeter(coverage('self/check.json')).fraction).toBe(1);
  });

  it('has no bar when no source is indexed', () => {
    expect(coverageMeter(coverage('redis/check.json'))).toEqual({
      text: '0 / 0',
      fraction: undefined,
    });
  });
});
