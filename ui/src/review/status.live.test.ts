import { expect, it } from 'vitest';
import { CheckReport } from '../ael/schema';
import { fixture } from '../testing/live';
import { statusOf } from './status';

it('distinguishes a blocked check from a clean evaluation', () => {
  expect(statusOf({ status: 'readonly_spec_blocked', strict: false, diagnostics: [] })).toEqual({
    kind: 'readonly',
  });
  const report = fixture('scenarios/active-change/check.json', CheckReport);
  if (report.status !== 'evaluated') throw new Error('expected an evaluated change');
  expect(statusOf({ ...report, waived: [] })).toEqual({ kind: 'clean', waived: 0 });
  expect(statusOf(report)).toEqual({ kind: 'clean', waived: 1 });
});

it('counts active findings separately by severity', () => {
  const report = fixture('scenarios/forbidden-dep/check.json', CheckReport);
  const warning = fixture('scenarios/orphan-requirement/check.json', CheckReport);
  expect(statusOf(report)).toEqual({ kind: 'findings', errors: '1 error', waived: 0 });
  expect(statusOf(warning)).toEqual({ kind: 'findings', warnings: '1 warning', waived: 0 });
  const diagnostics = [...report.diagnostics, ...report.diagnostics, ...warning.diagnostics];
  expect(statusOf({ ...report, diagnostics })).toEqual({
    kind: 'findings',
    errors: '2 errors',
    warnings: '1 warning',
    waived: 0,
  });
});
