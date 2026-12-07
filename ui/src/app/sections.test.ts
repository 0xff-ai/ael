import { describe, expect, it } from 'vitest';
import { bodyOf } from '../ael/schema';
import { BLAST_RADIUS_FIELDS, FLOW_LINE_FIELDS } from '../diagrams';
import { sections } from '../document';
import { classifyFields } from '../document/fields';
import { ownershipGaps } from '../document/testing';
import { fixtureGraph, fixturePaths } from '../testing/live';
import { workbenchSections } from './sections';

const merged = { ...sections, ...workbenchSections };
const graphs = fixturePaths.flatMap((p) => (p.endsWith('/graph.json') ? [p.slice(0, -11)] : []));

describe('workbench sections', () => {
  it('own every field only a section can show', () => {
    expect(ownershipGaps(merged)).toEqual([]);
  });

  it('take what a figure draws out of the field table, on every captured entity', () => {
    const drawn = {
      operation: BLAST_RADIUS_FIELDS,
      flow: FLOW_LINE_FIELDS,
    } as const;
    let moved = 0;
    for (const ws of graphs) {
      for (const { entity } of fixtureGraph(ws).all) {
        const kind = bodyOf(entity.body).kind;
        if (kind !== 'operation' && kind !== 'flow') continue;
        const { table, section } = classifyFields(entity, merged[kind]?.owns);
        const fields: readonly string[] = drawn[kind];
        expect(
          table.filter((r) => fields.includes(r.field)),
          `${ws} ${entity.key.id}`,
        ).toEqual([]);
        moved += section.filter((f) => fields.includes(f)).length;
      }
    }
    expect(moved).toBeGreaterThan(50);
  });
});
