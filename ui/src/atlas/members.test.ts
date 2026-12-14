// Pack member rows on the System Map: the owned entities a shown pack's records name grow their
// cards by exactly their rows, and the layout stays sound.
import { describe, expect, it } from 'vitest';
import { MEASURERS } from '../diagrams/testing';
import { packsOf } from '../packs/model';
import { membersOf, placeRows } from '../packs/placement';
import { fixtureGraph } from '../testing/live';
import { atlasDrawing, MEMBER } from './geometry';
import { project } from './projection';
import { geometryProblems } from './testing';

const normal = MEASURERS.find((m) => m.name === 'normal')?.measure ?? (() => 0);

const routed = (p: ReturnType<typeof project>) => p.edges.filter((e) => e.route);

describe('pack member rows', () => {
  it('self: pack member rows grow their cards and keep the layout sound', async () => {
    const graph = fixtureGraph('self');
    const p = project(graph, { kind: 'system' });
    const rows = packsOf(graph).list.flatMap((pk) => pk.rows);
    const members = membersOf(placeRows(graph, rows, p.standsFor));
    expect(members.size).toBeGreaterThan(0);
    const plain = await atlasDrawing(p, graph, normal);
    const packed = await atlasDrawing(p, graph, normal, members);
    expect(geometryProblems(packed.geometry, routed(packed.projection))).toEqual([]);
    const h = (d: typeof plain, key: string) =>
      d.geometry.nodes.find((n) => n.key === key)?.box.h ?? 0;
    for (const [key, list] of members) {
      const rowsShown = Math.min(list.length, MEMBER.max);
      expect(packed.cards.get(key)?.members).toHaveLength(rowsShown);
      expect(h(packed, key) - h(plain, key)).toBe(MEMBER.gap + MEMBER.row * rowsShown);
    }
  });
});
