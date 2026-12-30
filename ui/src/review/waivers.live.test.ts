import { describe, expect, it } from 'vitest';
import { CheckReport } from '../ael/schema';
import { fixture } from '../testing/live';
import { isUnused } from './waivers';

const report = fixture('scenarios/active-change/check.json', CheckReport);
expect.assert(report.status === 'evaluated', 'active-change is evaluated');
const [change] = report.active_changes;
expect.assert(change !== undefined, 'active-change has a change');
const unused = report.unused_waivers ?? [];

describe('isUnused', () => {
  it('marks exactly the waiver that suppressed nothing', () => {
    expect(change.waivers.map((w) => [w.rule, isUnused(change.id, w, unused)])).toEqual([
      ['arch/forbidden-dep', false],
      ['lint/orphan-requirement', true],
    ]);
  });

  it('matches on the change id and the scope too', () => {
    const orphan = change.waivers.find((w) => w.rule === 'lint/orphan-requirement');
    expect.assert(orphan !== undefined, 'the change waives lint/orphan-requirement');
    expect(isUnused('change.other', orphan, unused)).toBe(false);
    expect(isUnused(change.id, { ...orphan, scope: [] }, unused)).toBe(false);
  });
});
