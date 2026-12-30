import { describe, expect, it } from 'vitest';
import { ShowEntityDetail } from '../ael/schema';
import { classifyFields, DENSITIES } from '../document/fields';
import { fixtureGraph, WORKSPACES } from '../testing/live';
import { bodyFieldId, kindFields, passage, presentFields } from './passage';

const all = WORKSPACES.flatMap((ws) => fixtureGraph(ws).all.map((d) => [ws, d] as const));

describe('passage', () => {
  it.each(DENSITIES)(
    '%s: every present field lands in exactly one of inline and folded',
    (preset) => {
      for (const [, detail] of all) {
        const { inline, folded } = passage(detail, preset);
        const ins = inline.map((b) => b.field);
        const outs = folded.map((f) => f.field);
        expect(new Set(ins).size).toBe(ins.length);
        expect(new Set(outs).size).toBe(outs.length);
        expect(ins.filter((f) => outs.includes(f))).toEqual([]);
        expect([...ins, ...outs].toSorted()).toEqual(presentFields(detail).toSorted());
      }
    },
  );

  it('every non-empty body and extension field belongs to a present field, and is one the kind lists', () => {
    for (const [, detail] of all) {
      const present = new Set(presentFields(detail));
      const listed = new Set(kindFields(detail.entity.key.kind).map((f) => f.id));
      for (const field of present) {
        expect(listed.has(field)).toBe(true);
      }
      const sheet = classifyFields(detail.entity);
      const body = [
        ...sheet.heading,
        ...sheet.prose.map((p) => p.field),
        ...sheet.table.map((r) => r.field),
        ...sheet.section,
      ];
      for (const bodyField of body) {
        expect(present.has(bodyFieldId(detail.entity.key.kind, bodyField))).toBe(true);
      }
      if (sheet.extra.length > 0) {
        expect(present.has('extra')).toBe(true);
      }
    }
  });

  it('full inlines everything but the id, headline the statement and when it holds', () => {
    for (const [, detail] of all) {
      expect(passage(detail, 'full').folded.map((f) => f.field)).toEqual(['id']);
      const headline = passage(detail, 'headline').inline.map((b) => b.field);
      const conditional = presentFields(detail).includes('body.holds_in');
      expect(headline).toEqual(conditional ? ['statement', 'body.holds_in'] : ['statement']);
    }
  });

  it('writes when a guarantee holds right after its statement, at every density', () => {
    const conditional = all.filter(([, detail]) => presentFields(detail).includes('body.holds_in'));
    expect(conditional.length).toBeGreaterThan(0);
    for (const [, detail] of conditional) {
      for (const density of DENSITIES) {
        expect(
          passage(detail, density)
            .inline.slice(0, 2)
            .map((b) => b.field),
        ).toEqual(['statement', 'body.holds_in']);
      }
    }
  });

  it('prose inlines statement, description and rationale in that order, ahead of the body', () => {
    const decision = fixtureGraph('redis').get('decision.fork_cow_snapshots');
    if (decision === undefined) {
      throw new Error('fork_cow_snapshots');
    }
    const described = ShowEntityDetail.parse({
      ...decision,
      entity: {
        ...decision.entity,
        description: 'The parent keeps serving while the child writes.',
      },
    });
    const inline = passage(described, 'prose').inline.map((b) => b.field);
    expect(inline.slice(0, 3)).toEqual(['statement', 'description', 'rationale']);
    expect(passage(described, 'headline').inline.map((b) => b.field)).toEqual(['statement']);
  });

  it('blocks and folds follow the kind’s field order', () => {
    for (const [, detail] of all) {
      const order = kindFields(detail.entity.key.kind).map((f) => f.id);
      const { inline, folded } = passage(detail, 'prose');
      for (const list of [inline.map((b) => b.field), folded.map((f) => f.field)]) {
        const at = list.map((f) => order.indexOf(f));
        expect(at).toEqual(at.toSorted((a, b) => a - b));
      }
    }
  });
});
