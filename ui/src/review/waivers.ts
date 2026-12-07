import { keyOf } from '../ael/keys';
import type { EntityRef, UnusedWaiver, Waiver } from '../ael/schema';

const scopeText = (scope: EntityRef[]) => scope.map(keyOf).join(' ');

/** Whether the check reported this waiver of change `changeId` as suppressing nothing. */
export const isUnused = (changeId: string, waiver: Waiver, unused: UnusedWaiver[]): boolean =>
  unused.some(
    (u) =>
      u.change_id === changeId &&
      u.rule === waiver.rule &&
      scopeText(u.scope) === scopeText(waiver.scope),
  );
