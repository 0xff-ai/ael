import { describe, expect, it } from 'vitest';
import type { ShowEntityDetail } from '../ael/schema';
import { bodyOf } from '../ael/schema';
import { DENSITIES, isEmptyValue } from '../document/fields';
import { fixtureGraph, WORKSPACES } from '../testing/live';
import type { Field } from './passage';
import { fieldsOf, passage } from './passage';
import { relationGroups } from './relations';

const all = WORKSPACES.flatMap((ws) => fixtureGraph(ws).all);
const ids = (fields: readonly Field[]) => fields.map((field) => field.id);
const nonEmpty = (record: object | undefined) =>
  Object.entries(record ?? {}).flatMap(([name, value]) => (isEmptyValue(value) ? [] : [name]));

/** Fields no row shows: the entry says them with its title and its statement. */
const IN_HEAD = new Set(['holds_in', 'external']);

/** How many fields of `detail` show the relation `id` (`<dir>.<rel>`). */
const shownBy = (detail: ShowEntityDetail, id: string) =>
  fieldsOf(detail).filter((field) => field.group?.id === id).length;

describe('fieldsOf', () => {
  it('has each non-empty field of the body and of an extension once', () => {
    for (const detail of all) {
      const { key, body, extra } = detail.entity;
      const fields = ids(fieldsOf(detail));
      expect(new Set(fields).size, key.id).toBe(fields.length);
      const written = nonEmpty(bodyOf(body).spec).filter((name) => !IN_HEAD.has(name));
      expect(
        written.filter((name) => !fields.includes(`body.${name}`)),
        key.id,
      ).toEqual([]);
      expect(fields.includes('extra'), key.id).toBe(nonEmpty(extra).length > 0);
    }
  });

  it('shows each relation once, as the field that holds it or as a row of its own', () => {
    for (const detail of all) {
      const { key, body, extra } = detail.entity;
      const forbids = nonEmpty(bodyOf(body).spec).includes('forbids');
      for (const { id, dir, rel } of relationGroups(detail)) {
        const elsewhere =
          dir === 'out' && (nonEmpty(extra).includes(rel) || (rel === 'forbids_per' && forbids));
        expect(shownBy(detail, id), `${key.id} ${id}`).toBe(elsewhere ? 0 : 1);
      }
    }
  });
});

describe('passage', () => {
  it.each(DENSITIES)('%s writes its fields in the one order', (density) => {
    for (const detail of all) {
      const text = ids(passage(detail, density));
      expect(text).toEqual(ids(fieldsOf(detail)).filter((id) => text.includes(id)));
    }
  });

  it('writes only a decision’s rationale at headline, every field at full, and more at each density', () => {
    for (const detail of all) {
      const [headline, prose, full] = DENSITIES.map((density) => ids(passage(detail, density)));
      const reasoned =
        detail.entity.key.kind === 'decision' && detail.entity.rationale !== undefined;
      expect(headline).toEqual(reasoned ? ['rationale'] : []);
      expect(full).toEqual(ids(fieldsOf(detail)));
      expect(full).toEqual(expect.arrayContaining(prose ?? []));
    }
  });
});
