import { describe, expect, it } from 'vitest';
import { CheckReport } from '../ael/schema';
import { fixture } from '../testing/live';
import { statusOf } from './status';

const check = (path: string) => fixture(path, CheckReport);

describe('statusOf', () => {
  it.each<[string, string, Partial<ReturnType<typeof statusOf>>]>([
    ['clean for self', 'self/check.json', { kind: 'clean', waived: 0 }],
    [
      'clean with waived finding for active-change',
      'scenarios/active-change/check.json',
      { kind: 'clean', waived: 1 },
    ],
    [
      'single error without warning part',
      'scenarios/forbidden-dep/check.json',
      { kind: 'findings', errors: '1 error', warnings: undefined, waived: 0 },
    ],
    [
      'single warning without error part',
      'scenarios/orphan-requirement/check.json',
      { errors: undefined, warnings: '1 warning' },
    ],
    [
      'pluralises both severities (drift)',
      'scenarios/drift/check.json',
      { errors: '13 errors', warnings: '1 warning' },
    ],
    [
      'pluralises multiple errors (security-taint)',
      'scenarios/security-taint/check.json',
      { errors: '4 errors' },
    ],
    [
      'counts findings on a read-only spec that still evaluates',
      'scenarios/readonly-spec/check.json',
      { kind: 'findings', errors: '1 error' },
    ],
  ])('%s', (_label, fixturePath, expected) => {
    expect(statusOf(check(fixturePath))).toMatchObject(expected);
  });
});
