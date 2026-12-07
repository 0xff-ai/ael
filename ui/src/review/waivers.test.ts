import { describe, expect, it } from 'vitest';
import { CheckReport } from '../ael/schema';
import { fixture } from '../testing/live';
import { isUnused } from './waivers';

const report = fixture('scenarios/active-change/check.json', CheckReport);
if (report.status !== 'evaluated') throw new Error('active-change must evaluate');
const [change] = report.active_changes;
if (change === undefined) throw new Error('active-change has one change');
const unused = report.unused_waivers ?? [];

describe('isUnused', () => {
  it('marks exactly the waiver that suppressed nothing', () => {
    expect(change.waivers.map((w) => [w.rule, isUnused(change.id, w, unused)])).toEqual([
      ['arch/forbidden-dep', false],
      ['lint/orphan-requirement', true],
    ]);
  });

  it('matches on the change id too', () => {
    const [orphan] = change.waivers.filter((w) => w.rule === 'lint/orphan-requirement');
    if (orphan === undefined) throw new Error('fixture has the orphan waiver');
    expect(isUnused('change.other', orphan, unused)).toBe(false);
  });

  it('matches on scope', () => {
    const [orphan] = change.waivers.filter((w) => w.rule === 'lint/orphan-requirement');
    if (orphan === undefined) throw new Error('fixture has the orphan waiver');
    expect(isUnused(change.id, { ...orphan, scope: [] }, unused)).toBe(false);
  });
});
