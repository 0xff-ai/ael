import { keyOf } from '../ael/keys';
import type { ParsedTradeoff } from '../ael/schema';
import { titleOf } from '../ael/title';
import { useScope } from '../atoms';
import { DiagramHeader, Figure } from './Figure';
import { useMeasure } from './measure';
import { layoutTradeoffBeam } from './TradeoffBeam.layout';

interface TradeoffBeamProps {
  /** As carried by `ShowEntityDetail.tradeoffs`, `HistoryReport.tradeoffs` or a context envelope. */
  tradeoff: ParsedTradeoff;
  /** The diagram's own title block; off where the page already names the entity. */
  header?: boolean;
}

/** A tradeoff as a balance, resolved against the enclosing WorkspaceScope. */
export function TradeoffBeam({ tradeoff, header = true }: TradeoffBeamProps) {
  const { graph } = useScope();
  const measure = useMeasure();
  const entity = graph.get(tradeoff.key)?.entity;
  const title = entity === undefined ? keyOf(tradeoff.key) : titleOf(entity).text;
  const geometry = measure === null ? null : layoutTradeoffBeam({ tradeoff, graph }, measure);
  return (
    <figure aria-label={`${title} tradeoff`}>
      {header && <DiagramHeader kind="tradeoff" title={title} sub={keyOf(tradeoff.key)} />}
      {geometry !== null && <Figure drawing={geometry} />}
    </figure>
  );
}
