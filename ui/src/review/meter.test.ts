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
    const selfCov = coverage('self/check.json');
    expect(selfCov.total_public_symbols).toBeGreaterThan(500);
    expect(selfCov.modeled_public_symbols).toBe(selfCov.total_public_symbols);
    expect(coverageMeter(selfCov)).toEqual({
      text: `${selfCov.modeled_public_symbols.toLocaleString()} / ${selfCov.total_public_symbols.toLocaleString()}`,
      fraction: 1,
    });
    expect(coverageMeter(coverage('scenarios/drift/check.json'))).toEqual({
      text: '2 / 3',
      fraction: 2 / 3,
    });
  });

  it('has no bar when no source is indexed', () => {
    expect(coverageMeter(coverage('redis/check.json'))).toEqual({
      text: '0 / 0',
      fraction: undefined,
    });
  });
});
