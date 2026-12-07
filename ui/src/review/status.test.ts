import { describe, expect, it } from 'vitest';
import { CheckReport } from '../ael/schema';
import { fixture } from '../testing/live';
import { statusOf } from './status';

const check = (path: string) => fixture(path, CheckReport);

describe('statusOf', () => {
  it('is clean for self', () => {
    expect(statusOf(check('self/check.json'))).toEqual({ kind: 'clean', waived: 0 });
  });

  it('is clean but counts the waived finding for active-change', () => {
    expect(statusOf(check('scenarios/active-change/check.json'))).toEqual({
      kind: 'clean',
      waived: 1,
    });
  });

  it('names a single error without a warning part', () => {
    expect(statusOf(check('scenarios/forbidden-dep/check.json'))).toEqual({
      kind: 'findings',
      errors: '1 error',
      warnings: undefined,
      waived: 0,
    });
  });

  it('names a single warning without an error part', () => {
    expect(statusOf(check('scenarios/orphan-requirement/check.json'))).toMatchObject({
      errors: undefined,
      warnings: '1 warning',
    });
  });

  it('pluralises and counts both severities (drift: 13 errors, 1 warning)', () => {
    expect(statusOf(check('scenarios/drift/check.json'))).toMatchObject({
      errors: '13 errors',
      warnings: '1 warning',
    });
    expect(statusOf(check('scenarios/security-taint/check.json'))).toMatchObject({
      errors: '4 errors',
    });
  });

  it('counts the finding of a read-only spec that still evaluates', () => {
    expect(statusOf(check('scenarios/readonly-spec/check.json'))).toMatchObject({
      kind: 'findings',
      errors: '1 error',
    });
  });
});
