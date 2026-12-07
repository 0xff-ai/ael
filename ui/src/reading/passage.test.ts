import { describe, expect, it } from 'vitest';
import { ShowEntityDetail } from '../ael/schema';
import { classifyFields, DENSITIES } from '../document/fields';
import { fixtureGraph, WORKSPACES } from '../testing/live';
import {
  bodyFieldId,
  FIELD_ORDER,
  kindFields,
  passage,
  placementOf,
  presentFields,
} from './passage';

const all = WORKSPACES.flatMap((ws) => fixtureGraph(ws).all.map((d) => [ws, d] as const));

describe('passage', () => {
  it.each(DENSITIES)(
    '%s: every present field lands in exactly one of inline and folded',
    (preset) => {
      const placement = placementOf(preset);
      for (const [, d] of all) {
        const { inline, folded } = passage(d, placement);
        const ins = inline.map((b) => b.field);
        const outs = folded.map((f) => f.field);
        expect(new Set(ins).size).toBe(ins.length);
        expect(new Set(outs).size).toBe(outs.length);
        expect(ins.filter((f) => outs.includes(f))).toEqual([]);
        expect([...ins, ...outs].sort()).toEqual([...presentFields(d)].sort());
      }
    },
  );

  it('every non-empty body and extension field belongs to a present field', () => {
    for (const [, d] of all) {
      const present = new Set(presentFields(d));
      const sheet = classifyFields(d.entity);
      const body = [
        ...sheet.prose.map((p) => p.field),
        ...sheet.table.map((r) => r.field),
        ...sheet.section,
      ];
      for (const f of body) expect(present.has(bodyFieldId(d.entity.key.kind, f))).toBe(true);
      if (sheet.extra.length > 0) expect(present.has('extra')).toBe(true);
    }
  });

  it('every present field is one the settings list for the kind', () => {
    for (const [, d] of all) {
      const listed = new Set(kindFields(d.entity.key.kind).map((f) => f.id));
      for (const f of presentFields(d)) expect(listed.has(f)).toBe(true);
    }
  });

  it('full inlines everything but the id (ids live in the inspector); headline inlines the statement alone', () => {
    for (const [, d] of all) {
      expect(passage(d, placementOf('full')).folded.map((f) => f.field)).toEqual(['id']);
      expect(passage(d, placementOf('headline')).inline.map((b) => b.field)).toEqual(['statement']);
    }
  });

  it('prose inlines statement, description and rationale in that order, ahead of the body', () => {
    const decision = fixtureGraph('redis').get('decision.fork_cow_snapshots');
    if (decision === undefined) throw new Error('fork_cow_snapshots');
    const described = ShowEntityDetail.parse({
      ...decision,
      entity: {
        ...decision.entity,
        description: 'The parent keeps serving while the child writes.',
      },
    });
    const inline = passage(described, placementOf('prose')).inline.map((b) => b.field);
    expect(inline.slice(0, 3)).toEqual(['statement', 'description', 'rationale']);
    expect(passage(described, placementOf('headline')).inline.map((b) => b.field)).toEqual([
      'statement',
    ]);
  });

  it('prose inlines written words and folds structure, references and code', () => {
    const redis = fixtureGraph('redis');
    const bgsave = redis.get('operation.rdb::bgsave_cmd');
    if (bgsave === undefined) throw new Error('bgsave');
    const { inline, folded } = passage(bgsave, placementOf('prose'));
    expect(inline.map((b) => b.field)).toContain('statement');
    expect(folded.map((f) => f.field)).toEqual(
      expect.arrayContaining(['body.reads', 'body.writes', 'code']),
    );
  });

  it('blocks and folds follow the kind’s field order', () => {
    for (const [, d] of all) {
      const order = kindFields(d.entity.key.kind).map((f) => f.id);
      const { inline, folded } = passage(d, placementOf('prose'));
      for (const list of [inline.map((b) => b.field), folded.map((f) => f.field)]) {
        const at = list.map((f) => order.indexOf(f));
        expect(at).toEqual([...at].sort((a, b) => a - b));
      }
    }
  });

  it('folded relation fields carry their relation groups', () => {
    for (const [, d] of all) {
      for (const f of passage(d, placementOf('headline')).folded) {
        if (f.field === 'relations.in' || f.field === 'governed')
          expect(f.groups.length).toBeGreaterThan(0);
      }
    }
  });

  it('field order lists the generic fields once', () => {
    expect(new Set(FIELD_ORDER).size).toBe(FIELD_ORDER.length);
  });
});
