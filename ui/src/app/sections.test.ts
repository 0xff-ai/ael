import { expect, it } from 'vitest';
import { BLAST_RADIUS_FIELDS, FLOW_LINE_FIELDS } from '../diagrams';
import { sections } from '../document';
import { ownershipGaps } from '../document/testing';
import { workbenchSections } from './sections';

it('assigns every section-only field and every field drawn by a figure', () => {
  const merged = { ...sections, ...workbenchSections };
  expect(ownershipGaps(merged)).toEqual([]);
  expect(merged.operation?.owns).toEqual(expect.arrayContaining([...BLAST_RADIUS_FIELDS]));
  expect(merged.flow?.owns).toEqual(expect.arrayContaining([...FLOW_LINE_FIELDS]));
});
