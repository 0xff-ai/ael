// Test helpers for the section seam, shared by the document tests and the app's.
import { KIND_ORDER } from '../ael/keys';
import type { Placement } from './fields';
import { PLACEMENT } from './fields';
import type { Sections } from './sections';

/**
 * `kind.field` for every field only a section can show that the kind's renderer does not own,
 * plus `kind` for a kind with such fields and no renderer at all. Empty when the seam is whole.
 */
export function ownershipGaps(sections: Sections): string[] {
  return KIND_ORDER.flatMap((kind) => {
    const placement: Readonly<Record<string, Placement>> = PLACEMENT[kind];
    const needed = Object.keys(placement).filter((f) => placement[f] === 'section');
    if (needed.length === 0) {
      return [];
    }
    const owned: readonly string[] | undefined = sections[kind]?.owns;
    if (owned === undefined) {
      return [kind];
    }
    return needed.filter((f) => !owned.includes(f)).map((f) => `${kind}.${f}`);
  });
}
