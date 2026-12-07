// The one renderer of a diagram's geometry: SVG for strokes and rectangles, absolutely placed
// HTML for labels. It draws exactly the boxes the layout computed and does no arithmetic of
// its own, so what the property tests check is what the page shows.
import {
  type CSSProperties,
  type ReactNode,
  type RefObject,
  useEffect,
  useRef,
  useState,
} from 'react';
import type { EntityKey } from '../ael/keys';
import { KindIcon, Ref, Stamp } from '../atoms';
import type { Box, Drawing, Label, Paint, Rect, Stroke } from './geometry';
import { STROKE } from './geometry';
import { ROLE_CLASS } from './measure';

const FILL: Record<Paint, string> = {
  ink: 'fill-ink',
  rail: 'fill-rail',
  ground: 'fill-ground',
  secondary: 'fill-secondary',
  forbid: 'fill-forbid',
  intent: 'fill-layer-intent',
  architecture: 'fill-layer-architecture',
  behavior: 'fill-layer-behavior',
  reasoning: 'fill-layer-reasoning',
};

const STROKE_PAINT: Record<Paint, string> = {
  ink: 'stroke-ink',
  rail: 'stroke-rail',
  ground: 'stroke-ground',
  secondary: 'stroke-secondary',
  forbid: 'stroke-forbid',
  intent: 'stroke-layer-intent',
  architecture: 'stroke-layer-architecture',
  behavior: 'stroke-layer-behavior',
  reasoning: 'stroke-layer-reasoning',
};

export const place = (b: Box): CSSProperties => ({
  position: 'absolute',
  left: b.x,
  top: b.y,
  width: b.w,
  height: b.h,
});

const points = (s: Stroke) => s.map((p) => `${p.x},${p.y}`).join(' ');

function RectShape({ rect }: { rect: Rect }) {
  const { box, fill, outline, slash } = rect;
  // The outline sits inside the box: inset by half the stroke.
  const inset = outline === undefined ? 0 : STROKE / 2;
  return (
    <>
      <rect
        x={box.x + inset}
        y={box.y + inset}
        width={box.w - 2 * inset}
        height={box.h - 2 * inset}
        className={`${fill === 'none' ? 'fill-none' : FILL[fill]} ${outline === undefined ? '' : STROKE_PAINT[outline]}`}
        strokeWidth={outline === undefined ? 0 : STROKE}
      />
      {slash === true && outline !== undefined && (
        <line
          x1={box.x}
          y1={box.y + box.h}
          x2={box.x + box.w}
          y2={box.y}
          className={STROKE_PAINT[outline]}
          strokeWidth={STROKE}
        />
      )}
    </>
  );
}

interface PlateProps {
  entityKey: EntityKey;
  lines: readonly string[];
  id: readonly string[];
}

function Plate({ entityKey, lines, id }: PlateProps) {
  return (
    <div className="flex h-full flex-col justify-center gap-1 bg-panel p-3">
      <div className="flex items-start gap-2">
        <span className="flex h-5 items-center">
          <KindIcon kind={entityKey.kind} size={18} />
        </span>
        <span className="t-strong">
          {lines.map((l) => (
            <span key={l} className="block">
              {l}
            </span>
          ))}
        </span>
      </div>
      <span className="t-mono-s">
        {id.map((l) => (
          <span key={l} className="block">
            {l}
          </span>
        ))}
      </span>
    </div>
  );
}

function LabelView({ label }: { label: Label }) {
  const { box, content } = label;
  switch (content.kind) {
    case 'ref':
      return (
        <div style={place(box)} className="flex items-center whitespace-nowrap">
          <Ref entityKey={content.key} />
        </div>
      );
    case 'stamp':
      return (
        <div style={place(box)} className="flex whitespace-nowrap">
          <Stamp tone={content.tone}>{content.text}</Stamp>
        </div>
      );
    case 'plate':
      return (
        <div style={place(box)}>
          <Plate entityKey={content.key} lines={content.lines} id={content.id} />
        </div>
      );
    case 'text': {
      const lineHeight = `${box.h / content.lines.length}px`;
      return (
        <div
          style={{ ...place(box), lineHeight }}
          className={`${ROLE_CLASS[content.role]} whitespace-nowrap ${content.tone === 'secondary' ? 'text-secondary' : ''}`}
        >
          {content.lines.map((l, i) => (
            // Lines of one paragraph can repeat; their order is their identity.
            // biome-ignore lint/suspicious/noArrayIndexKey: see above
            <span key={i} className="block" style={{ lineHeight }}>
              {l}
            </span>
          ))}
        </div>
      );
    }
  }
}

interface FigureProps {
  drawing: Drawing;
  /** Drawn under the strokes (cell fills, highlights). */
  under?: ReactNode;
  /** Drawn over everything (interaction targets). */
  children?: ReactNode;
}

/** A drawing at its own size; when wider than its column it scrolls horizontally. */
export function Figure({ drawing, under, children }: FigureProps) {
  const scroller = useRef<HTMLDivElement>(null);
  const more = useMoreToScroll(scroller);
  return (
    <div className="relative max-w-full">
      <div ref={scroller} className="max-w-full overflow-x-auto overflow-y-hidden">
        <div className="relative" style={{ width: drawing.width, height: drawing.height }}>
          {under}
          <svg
            aria-hidden
            width={drawing.width}
            height={drawing.height}
            className="pointer-events-none absolute inset-0 overflow-visible"
            strokeLinecap="square"
            strokeLinejoin="miter"
          >
            {drawing.strokes.map((s) => (
              <polyline
                key={points(s)}
                points={points(s)}
                className="fill-none stroke-rail"
                strokeWidth={STROKE}
              />
            ))}
            {drawing.rects.map((r) => (
              <RectShape key={`${r.box.x},${r.box.y},${r.box.w}`} rect={r} />
            ))}
          </svg>
          {drawing.labels.map((l) => (
            <LabelView key={`${l.box.x},${l.box.y},${l.content.kind}`} label={l} />
          ))}
          {children}
        </div>
      </div>
      {/* A figure wider than its column scrolls: fade the edge that hides more of it. */}
      {more.left && (
        <span
          aria-hidden
          className="pointer-events-none absolute inset-y-0 left-0 w-8 bg-linear-to-r from-ground"
        />
      )}
      {more.right && (
        <span
          aria-hidden
          className="pointer-events-none absolute inset-y-0 right-0 w-8 bg-linear-to-l from-ground"
        />
      )}
    </div>
  );
}

interface DiagramHeaderProps {
  kind: EntityKey['kind'];
  title: ReactNode;
  /** The mono line under the title (the entity key). */
  sub?: string;
  /** Right-aligned on the mono line (a flow's mode). */
  aside?: string;
  /** Right-aligned on the title line (a link to another view of the same thing). */
  action?: ReactNode;
}

/** Kind icon, diagram title, and a mono line under it. */
export function DiagramHeader({ kind, title, sub, aside, action }: DiagramHeaderProps) {
  return (
    <header className="mb-5 flex flex-col gap-1">
      <div className="flex items-center gap-2">
        <KindIcon kind={kind} size={18} />
        <h3 className="t-subtitle">{title}</h3>
        {action !== undefined && <span className="ml-auto">{action}</span>}
      </div>
      {(sub !== undefined || aside !== undefined) && (
        <div className="flex items-baseline justify-between gap-3">
          <span className="t-mono-s">{sub}</span>
          {aside !== undefined && <span className="t-caps text-ink">{aside}</span>}
        </div>
      )}
    </header>
  );
}

/** Whether a horizontal scroller hides content off either edge; tracks scrolling and resizes. */
function useMoreToScroll(ref: RefObject<HTMLDivElement | null>): { left: boolean; right: boolean } {
  const [more, setMore] = useState({ left: false, right: false });
  useEffect(() => {
    const el = ref.current;
    if (el === null) return;
    const update = () => {
      const left = el.scrollLeft > 1;
      const right = el.scrollLeft + el.clientWidth < el.scrollWidth - 1;
      setMore((m) => (m.left === left && m.right === right ? m : { left, right }));
    };
    update();
    el.addEventListener('scroll', update, { passive: true });
    const observer = new ResizeObserver(update);
    observer.observe(el);
    return () => {
      el.removeEventListener('scroll', update);
      observer.disconnect();
    };
  }, [ref]);
  return more;
}
