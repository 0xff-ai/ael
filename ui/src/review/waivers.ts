import { keyOf } from '../ael/keys';
import type { EntityRef, UnusedWaiver, Waiver } from '../ael/schema';

const scopeText = (scope: EntityRef[]) => scope.map(keyOf).join(' ');

/** Whether the check reported this waiver of change `changeId` as suppressing nothing. */
export const isUnused = (changeId: string, waiver: Waiver, unused: UnusedWaiver[]): boolean =>
  unused.some(
    (unusedWaiver) =>
      unusedWaiver.change_id === changeId &&
      unusedWaiver.rule === waiver.rule &&
      scopeText(unusedWaiver.scope) === scopeText(waiver.scope),
  );
