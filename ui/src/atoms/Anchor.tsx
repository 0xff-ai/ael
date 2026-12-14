import type { AnchorPinKind } from '../ael/schema';
import { FileLink } from './FileLink';
import { Path } from './Path';
import { Stamp } from './Stamp';

/**
 * A code anchor. Resolved anchors (`clean` / `dirty`) carry coordinates from the engine's
 * `resolved_anchors`, and `pinned` when recorded in `.ael/ael.pins` (a signature, verifier or label);
 * an `unresolved` anchor has none, only its symbol. The file links to its source at those lines.
 */
type AnchorProps =
  | {
      state: 'clean' | 'dirty';
      file: string;
      start: number;
      end: number;
      symbol?: string;
      pinned?: AnchorPinKind;
    }
  | { state: 'unresolved'; symbol: string };

const SYMBOL = 'decoration-accent decoration-[1.5px] underline-offset-[3px]';

export function Anchor(props: AnchorProps) {
  if (props.state === 'unresolved') {
    return (
      <span className="inline-flex items-baseline gap-2">
        <Path
          path={props.symbol}
          soft
          className="t-mono"
          segmentClassName={`${SYMBOL} [text-decoration-line:underline_line-through]`}
        />
        <Stamp tone="direct">unresolved</Stamp>
      </span>
    );
  }
  const { file, start, end, symbol, state, pinned } = props;
  const stamps = (
    <>
      {pinned !== undefined && <Stamp tone="inherited">pinned: {pinned}</Stamp>}
      {state === 'dirty' && <Stamp tone="direct">dirty</Stamp>}
    </>
  );
  return (
    <span className="inline-flex flex-col">
      {symbol !== undefined && (
        <span className="inline-flex flex-wrap items-baseline gap-x-2 gap-y-1">
          <Path path={symbol} soft className="t-mono" segmentClassName={`${SYMBOL} underline`} />
          {stamps}
        </span>
      )}
      <span className="inline-flex flex-wrap items-baseline gap-x-2 gap-y-1">
        <FileLink
          path={file}
          suffix={`:${start === end ? start : `${start}-${end}`}`}
          hash={start === end ? `L${start}` : `L${start}-L${end}`}
        />
        {symbol === undefined && stamps}
      </span>
    </span>
  );
}
