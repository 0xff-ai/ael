// What the three reading presets mean, over every fixture workspace: full folds nothing but the
// id, headline writes only the statement.
import { describe, expect, it } from 'vitest';
import { keyOf } from '../ael/keys';
import { fixtureGraph, WORKSPACES } from '../testing/live';
import { passage, placementOf, presentFields } from './passage';

const entities = WORKSPACES.flatMap((ws) => fixtureGraph(ws).all.map((d) => ({ ws, d })));
const name = ({ ws, d }: (typeof entities)[number]) => `${ws} ${keyOf(d.entity.key)}`;

describe('the presets', () => {
  it.each(entities.map((e) => [name(e), e] as const))(
    '%s: full folds nothing but the id; headline inlines only the statement',
    (_, { d }) => {
      expect(passage(d, placementOf('full')).folded.map((b) => b.field)).toEqual(
        presentFields(d).includes('id') ? ['id'] : [],
      );
      for (const b of passage(d, placementOf('headline')).inline) {
        expect(['statement']).toContain(b.field);
      }
    },
  );
});
