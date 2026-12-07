import { keyOf } from '../ael/keys';
import type { ShowEntityDetail } from '../ael/schema';
import { Ref } from '../atoms';

/** One 22px row standing for an entity in a list: its reference (to its page), then its key. */
export function EntityStub({ detail }: { detail: ShowEntityDetail }) {
  const { key } = detail.entity;
  return (
    <div className="flex h-[22px] min-w-0 items-center gap-2 overflow-hidden whitespace-nowrap">
      <Ref entityKey={key} />
      <span className="t-mono-s truncate">{keyOf(key)}</span>
    </div>
  );
}
