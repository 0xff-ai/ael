import { describe, expect, it } from 'vitest';
import { KIND_ORDER } from '../ael/keys';
import { fixtureGraph } from '../testing/live';
import { classifyFields, KIND_SPEC, PLACEMENT } from './fields';

describe('field placement', () => {
  it('places exactly the fields each kind schema declares', () => {
    for (const kind of KIND_ORDER) {
      expect(Object.keys(PLACEMENT[kind]).sort(), kind).toEqual(
        Object.keys(KIND_SPEC[kind].shape).sort(),
      );
    }
  });

  it('takes the fields a section owns out of the table', () => {
    const bgsave = fixtureGraph('redis').get('operation.bgsave_cmd')?.entity;
    if (bgsave === undefined) {
      throw new Error('fixture lacks operation.bgsave_cmd');
    }
    const tableFields = (owns?: readonly string[]) =>
      classifyFields(bgsave, owns).table.map((row) => row.field);
    expect(tableFields()).toEqual(expect.arrayContaining(['reads', 'writes']));
    const sheetFields = classifyFields(bgsave, ['reads', 'writes', 'pre']);
    expect(sheetFields.table.map((row) => row.field)).not.toContain('reads');
    expect(sheetFields.table.map((row) => row.field)).not.toContain('writes');
    expect(sheetFields.section).toEqual(expect.arrayContaining(['reads', 'writes', 'pre']));
  });

  it('lists extension fields as their own rows, skipping empty ones', () => {
    const controller = fixtureGraph('kubernetes').get('component.scheduler')?.entity;
    expect(controller?.subtype).toBe('controller');
    const extra = controller === undefined ? [] : classifyFields(controller).extra;
    // `owns_resources` is empty for the scheduler; `watches` holds one ref.
    expect(extra.map((row) => row.field)).toEqual(['watches']);

    const bgsave = fixtureGraph('redis').get('operation.bgsave_cmd')?.entity;
    const rows = bgsave === undefined ? [] : classifyFields(bgsave).extra;
    // false and negative numbers are values, not absences.
    expect(rows.map((row) => [row.field, row.value])).toContainEqual(['propagates', false]);
    expect(rows.map((row) => [row.field, row.value])).toContainEqual(['arity', -1]);
  });
});
