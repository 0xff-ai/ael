// An entity as the document writes it.
import type { Diagnostic, ShowEntityDetail } from '../ael/schema';
import type { ItemStyle } from './DocItem';
import { DocItem } from './DocItem';
import { EntryBody } from './EntryBody';

export interface PassageProps {
  detail: ShowEntityDetail;
  item: ItemStyle;
  findings: readonly Diagnostic[];
  selected: boolean;
  lead?: 2 | 3 | 4;
  /** Name the kind after the title at rest too. */
  showKind?: boolean;
  /** The title clicked. */
  onOpen?: () => void;
}

export function Passage({
  detail,
  item,
  findings,
  selected,
  lead,
  showKind,
  onOpen,
}: PassageProps) {
  return (
    <DocItem
      detail={detail}
      style={item}
      selected={selected}
      lead={lead}
      showKind={showKind}
      onOpen={onOpen}
    >
      <EntryBody detail={detail} findings={findings} />
    </DocItem>
  );
}
