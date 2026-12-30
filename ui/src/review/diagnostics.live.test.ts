import { expect, it } from 'vitest';
import { CheckReport } from '../ael/schema';
import { fixture } from '../testing/live';
import { groupDiagnostics, ruleGroup } from './diagnostics';

it('orders categories by registry, rules by first occurrence and findings by input', () => {
  const report = fixture('scenarios/forbidden-dep/check.json', CheckReport);
  const [first] = report.diagnostics;
  if (!first) {
    throw new Error('expected a forbidden dependency');
  }
  const second = { ...first, message: 'another dependency' };
  const undeclared = { ...first, rule: 'arch/undeclared-call' } as const;
  const duplicate = { ...first, rule: 'spec/duplicate-id' } as const;
  const diagnostics = [first, undeclared, duplicate, second];
  const { groups } = groupDiagnostics({ ...report, diagnostics });
  expect(groups.map((g) => g.category)).toEqual(['spec', 'arch']);
  expect(groups.flatMap((g) => g.rules.map((r) => r.items.map((item) => item.d)))).toEqual([
    [duplicate],
    [first, second],
    [undeclared],
  ]);
});

it('keeps waivers out of active findings', () => {
  const report = fixture('scenarios/active-change/check.json', CheckReport);
  if (report.status !== 'evaluated') {
    throw new Error('expected an evaluated change');
  }
  expect(groupDiagnostics({ ...report, waived: [] })).toEqual({ groups: [], waived: [] });
  expect(groupDiagnostics(report)).toEqual({ groups: [], waived: report.waived });
});

it('hoists only guidance shared by every finding of a rule', () => {
  const [first] = fixture('scenarios/undeclared-call/check.json', CheckReport).diagnostics;
  if (!first?.governing_decisions?.length) {
    throw new Error('expected a governed call');
  }
  const second = { ...first, message: 'another call' };
  const common = ruleGroup([first, second]);
  expect(common.fix).toBe(first.fix_in_code);
  expect(common.governing).toEqual(first.governing_decisions);
  for (const item of common.items) {
    expect(item.fix).toBeUndefined();
    expect(item.governing).toBeUndefined();
  }

  const other = { ...second, fix_in_code: 'remove the call', governing_decisions: [] };
  const mixed = ruleGroup([first, other]);
  expect(mixed.fix).toBeUndefined();
  expect(mixed.governing).toBeUndefined();
  expect(mixed.items.map((item) => [item.fix, item.governing])).toEqual([
    [first.fix_in_code, first.governing_decisions],
    [other.fix_in_code, other.governing_decisions],
  ]);
});
