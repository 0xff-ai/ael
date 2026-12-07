import { describe, expect, it } from 'vitest';
import { KIND_ORDER } from '../ael/keys';
import { bodyOf } from '../ael/schema';
import { fixtureGraph, WORKSPACES } from '../testing/live';
import { classifyFields, KIND_SPEC, PLACEMENT } from './fields';
import { sections } from './sections';
import { ownershipGaps } from './testing';

const nonEmpty = (v: unknown): boolean =>
  v !== undefined &&
  v !== null &&
  v !== '' &&
  !(Array.isArray(v) && v.length === 0) &&
  !(typeof v === 'object' && !Array.isArray(v) && Object.keys(v).length === 0);

describe('field placement', () => {
  it('places exactly the fields each kind schema declares', () => {
    for (const kind of KIND_ORDER) {
      expect(Object.keys(PLACEMENT[kind]).sort(), kind).toEqual(
        Object.keys(KIND_SPEC[kind].shape).sort(),
      );
    }
  });

  it('gives every field only a section can show an owning renderer', () => {
    expect(ownershipGaps(sections)).toEqual([]);
    expect(ownershipGaps({ ...sections, flow: { owns: ['steps'], render: () => null } })).toEqual([
      'flow.trigger',
      'flow.watches',
      'flow.recovers',
    ]);
  });

  it('takes the fields a section owns out of the table', () => {
    const bgsave = fixtureGraph('redis').get('operation.rdb::bgsave_cmd')?.entity;
    if (bgsave === undefined) throw new Error('fixture lacks operation.rdb::bgsave_cmd');
    const tableFields = (owns?: readonly string[]) =>
      classifyFields(bgsave, owns).table.map((r) => r.field);
    expect(tableFields()).toEqual(expect.arrayContaining(['reads', 'writes']));
    const c = classifyFields(bgsave, ['reads', 'writes', 'pre']);
    expect(c.table.map((r) => r.field)).not.toContain('reads');
    expect(c.table.map((r) => r.field)).not.toContain('writes');
    expect(c.section).toEqual(expect.arrayContaining(['reads', 'writes', 'pre']));
  });

  it('renders every non-empty body field of every fixture entity in exactly one place', () => {
    let checked = 0;
    for (const ws of WORKSPACES) {
      for (const { entity } of fixtureGraph(ws).all) {
        const { spec } = bodyOf(entity.body);
        const present = Object.entries(spec)
          .filter(([, v]) => nonEmpty(v))
          .map(([k]) => k)
          .sort();
        const c = classifyFields(entity, sections[entity.key.kind]?.owns);
        const placed = [
          ...c.prose.map((p) => p.field),
          ...c.table.map((t) => t.field),
          ...c.section,
        ];
        expect(placed.sort(), `${ws} ${entity.key.kind}.${entity.key.id}`).toEqual(present);
        checked += present.length;
      }
    }
    expect(checked).toBeGreaterThan(500);
  });

  it('keeps prose fields as text and out of the table', () => {
    for (const ws of WORKSPACES) {
      for (const { entity } of fixtureGraph(ws).all) {
        for (const p of classifyFields(entity).prose) expect(typeof p.text).toBe('string');
      }
    }
  });

  it('lists extension fields as their own rows, skipping empty ones', () => {
    const controller = fixtureGraph('kubernetes').get('component.scheduler')?.entity;
    expect(controller?.subtype).toBe('controller');
    const extra = controller === undefined ? [] : classifyFields(controller).extra;
    // `owns_resources` is empty for the scheduler; `watches` holds one ref.
    expect(extra.map((r) => r.field)).toEqual(['watches']);

    const bgsave = fixtureGraph('redis').get('operation.rdb::bgsave_cmd')?.entity;
    const rows = bgsave === undefined ? [] : classifyFields(bgsave).extra;
    // false and negative numbers are values, not absences.
    expect(rows.map((r) => [r.field, r.value])).toContainEqual(['propagates', false]);
    expect(rows.map((r) => [r.field, r.value])).toContainEqual(['arity', -1]);
  });
});
