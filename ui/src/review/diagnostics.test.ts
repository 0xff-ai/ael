import { describe, expect, it } from 'vitest';
import { type AgentDiagnostic, CheckReport } from '../ael/schema';
import { fixture } from '../testing/live';
import { groupDiagnostics, ruleGroup } from './diagnostics';

const check = (path: string) => fixture(path, CheckReport);
const findings = (path: string): AgentDiagnostic[] => check(path).diagnostics;
const shape = (path: string) =>
  groupDiagnostics(check(path)).groups.map((g) => [
    g.category,
    g.rules.map((r) => [r.rule, r.items.length]),
  ]);

describe('groupDiagnostics', () => {
  it('is empty for a clean check', () => {
    expect(groupDiagnostics(check('self/check.json'))).toEqual({ groups: [], waived: [] });
  });

  it('groups the drift scenario by category, rules in engine order, with their counts', () => {
    expect(shape('scenarios/drift/check.json')).toEqual([
      [
        'bind',
        [
          ['bind/missing-verifier', 6],
          ['bind/broken-anchor', 5],
          ['bind/unowned-file', 1],
        ],
      ],
      [
        'drift',
        [
          ['drift/needs-lock', 1],
          ['drift/signature-changed', 1],
        ],
      ],
    ]);
  });

  it('keeps the engine order inside a rule', () => {
    const taint = findings('scenarios/security-taint/check.json');
    const [group] = groupDiagnostics(check('scenarios/security-taint/check.json')).groups;
    expect(group?.rules[0]?.items.map((f) => f.d)).toEqual(taint);
  });

  it('orders categories model, arch, security, bind, drift, lint whatever the engine order', () => {
    const report = check('scenarios/orphan-requirement/check.json');
    if (report.status !== 'evaluated') throw new Error('fixture is not evaluated');
    const mixed = {
      ...report,
      diagnostics: [
        'scenarios/orphan-requirement/check.json',
        'scenarios/drift/check.json',
        'scenarios/security-taint/check.json',
        'scenarios/forbidden-dep/check.json',
        'scenarios/duplicate-id/check.json',
      ].flatMap(findings),
    };
    expect(groupDiagnostics(mixed).groups.map((g) => g.category)).toEqual([
      'model',
      'arch',
      'security',
      'bind',
      'drift',
      'lint',
    ]);
  });

  it('lists waived findings apart, after the groups', () => {
    const grouped = groupDiagnostics(check('scenarios/active-change/check.json'));
    expect(grouped.groups).toEqual([]);
    expect(grouped.waived.map((w) => [w.change_id, w.diagnostic.rule])).toEqual([
      ['change.split_io', 'arch/forbidden-dep'],
    ]);
  });
});

describe('ruleGroup', () => {
  it('hoists a fix shared by every finding and leaves none on the findings', () => {
    const taint = ruleGroup(findings('scenarios/security-taint/check.json'));
    expect(taint.items).toHaveLength(4);
    expect(taint.fix).toBe(findings('scenarios/security-taint/check.json')[0]?.fix_in_code);
    expect(taint.items.every((f) => f.fix === undefined)).toBe(true);
  });

  it('keeps differing fixes on each finding', () => {
    const drift = findings('scenarios/drift/check.json');
    const two = drift.filter(
      (d) => d.rule === 'bind/unowned-file' || d.rule === 'drift/signature-changed',
    );
    const group = ruleGroup(two);
    expect(group.fix).toBeUndefined();
    expect(group.items.map((f) => f.fix)).toEqual(two.map((d) => d.fix_in_code));
  });

  it('hoists governing decisions only when every finding has the same ones', () => {
    const undeclared = ruleGroup(findings('scenarios/undeclared-call/check.json'));
    expect(undeclared.governing?.map((g) => g.key.id)).toEqual(['fork_cow_snapshots']);
    expect(undeclared.items[0]?.governing).toBeUndefined();

    // broken-anchor: rdb::bgsave_cmd findings are governed by fork_cow_snapshots, others by nothing.
    const broken = ruleGroup(
      findings('scenarios/drift/check.json').filter((d) => d.rule === 'bind/broken-anchor'),
    );
    expect(broken.governing).toBeUndefined();
    expect(broken.items.map((f) => f.governing?.length ?? 0)).toEqual([0, 1, 1, 0, 0]);
  });
});
