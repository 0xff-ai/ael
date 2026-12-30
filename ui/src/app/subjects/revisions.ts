// Revision choices for the change picker and the check's base: branches, tags, then recent
// commits on HEAD. Values are what the server accepts as a revision.

import type { GitRevisions } from '../../ael/schema';
import type { ChoiceItem } from '../../chrome/Choice';

export function revisionItems(revs: GitRevisions | undefined, first: ChoiceItem): ChoiceItem[] {
  const items: ChoiceItem[] = [first];
  const seen = new Set([first.value]);
  const push = (item: ChoiceItem) => {
    if (seen.has(item.value)) {
      return;
    }
    seen.add(item.value);
    items.push(item);
  };
  for (const branch of revs?.branches ?? []) {
    push({ value: branch.name, label: branch.name, note: 'branch' });
  }
  for (const tag of revs?.tags ?? []) {
    push({ value: tag.name, label: tag.name, note: 'tag' });
  }
  for (const commit of revs?.commits ?? []) {
    push({ value: commit.short, label: commit.short, note: commit.subject });
  }
  return items;
}

/** `value` when the list does not have it (a revision typed into the URL). */
export function withCurrent(items: ChoiceItem[], value: string): ChoiceItem[] {
  return items.some((i) => i.value === value) ? items : [...items, { value, label: value }];
}
