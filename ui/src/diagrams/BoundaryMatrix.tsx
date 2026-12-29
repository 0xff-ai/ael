import { Link } from '@tanstack/react-router';
import type { CSSProperties, KeyboardEvent, ReactNode } from 'react';
import { useRef, useState } from 'react';
import type { Graph } from '../ael/graph';
import { keyOf } from '../ael/keys';
import { carried, shellSearch } from '../ael/search';
import { titleOf } from '../ael/title';
import { useScope } from '../atoms';
import type { BoundaryMatrixGeometry, MarkKind, MatrixCell } from './BoundaryMatrix.layout';
import { layoutBoundaryMatrix } from './BoundaryMatrix.layout';
import { DiagramHeader, Figure, place } from './Figure';
import { useMeasure } from './measure';

interface BoundaryMatrixProps {
  /** Every component of this graph becomes a row and a column. */
  graph: Graph;
  /** Beside the title (a link to the graph). */
  action?: ReactNode;
}

/** A row and/or column under the pointer; both light up in the selection tint. */
interface Hot {
  row: number | null;
  col: number | null;
}

const COLD: Hot = { row: null, col: null };

/**
 * Who may depend on whom. Each mark is a link to the dependency's page. The cells form a
 * keyboard grid (one tab stop, arrow keys, Home/End).
 */
export function BoundaryMatrix({ graph, action }: BoundaryMatrixProps) {
  const measure = useMeasure();
  const geometry = measure === null ? null : layoutBoundaryMatrix(graph, measure);
  return (
    <figure aria-label="Component boundaries">
      <DiagramHeader kind="component" title="Component boundaries" action={action} />
      {geometry !== null && <Matrix geometry={geometry} graph={graph} />}
      {geometry !== null && <MatrixKey kinds={new Set(geometry.marks.map((m) => m.kind))} />}
    </figure>
  );
}

/** The marks on show, each drawn as the matrix draws it. */
function MatrixKey({ kinds }: { kinds: ReadonlySet<MarkKind> }) {
  if (kinds.size === 0) {
    return null;
  }
  return (
    <figcaption>
      <ul aria-label="Key" className="flex flex-wrap items-center gap-x-4 gap-y-1 pt-2">
        {(['uses', 'forbids', 'contains'] as const)
          .filter((k) => kinds.has(k))
          .map((k) => (
            <li key={k} className="flex items-center gap-1.5">
              <svg aria-hidden width={10} height={10} className="shrink-0">
                {k === 'uses' && <rect width={10} height={10} className="fill-ink" />}
                {k === 'contains' && (
                  <rect x={2} y={2} width={6} height={6} className="fill-rail" />
                )}
                {k === 'forbids' && (
                  <>
                    <rect
                      x={0.75}
                      y={0.75}
                      width={8.5}
                      height={8.5}
                      className="fill-none stroke-forbid"
                      strokeWidth={1.5}
                    />
                    <line x1={1} y1={9} x2={9} y2={1} className="stroke-forbid" strokeWidth={1.5} />
                  </>
                )}
              </svg>
              <span className={`t-label ${k === 'forbids' ? 'text-forbid' : 'text-secondary'}`}>
                {k}
              </span>
            </li>
          ))}
      </ul>
    </figcaption>
  );
}

function Matrix({ geometry, graph }: { geometry: BoundaryMatrixGeometry; graph: Graph }) {
  const [hot, setHot] = useState<Hot>(COLD);
  const [focus, setFocus] = useState({ row: 0, col: 0 });
  const grid = useRef<HTMLTableElement>(null);
  const n = geometry.rows.length;
  const nameOf = (i: number) => {
    const key = geometry.rows[i]?.key;
    const entity = key === undefined ? undefined : graph.get(key)?.entity;
    return entity === undefined ? (key === undefined ? '' : keyOf(key)) : titleOf(entity).text;
  };
  const lit = (c: MatrixCell) => c.row === hot.row || c.col === hot.col;

  const move = (e: KeyboardEvent) => {
    const step: Record<string, [number, number]> = {
      ArrowUp: [-1, 0],
      ArrowDown: [1, 0],
      ArrowLeft: [0, -1],
      ArrowRight: [0, 1],
    };
    let { row, col } = focus;
    const d = step[e.key];
    if (d !== undefined) {
      row = Math.min(n - 1, Math.max(0, row + d[0]));
      col = Math.min(n - 1, Math.max(0, col + d[1]));
    } else if (e.key === 'Home') {
      col = 0;
    } else if (e.key === 'End') {
      col = n - 1;
    } else {
      return;
    }
    e.preventDefault();
    setFocus({ row, col });
    grid.current?.querySelector<HTMLElement>(`[data-cell="${row},${col}"]`)?.focus();
  };

  const under = (
    <>
      {geometry.cells.map((c) => (
        <div
          key={`${c.row},${c.col}`}
          style={place(c.box)}
          className={c.diagonal ? 'bg-ground' : lit(c) ? 'bg-selection' : 'bg-panel'}
        />
      ))}
      {geometry.rowHeads.map((b, i) => (
        <div
          // biome-ignore lint/suspicious/noArrayIndexKey: a header's index is its row
          key={i}
          style={place(b)}
          className={hot.row === i ? 'bg-selection' : ''}
        />
      ))}
      {geometry.columnHeads.map((b, i) => (
        <div
          // biome-ignore lint/suspicious/noArrayIndexKey: a header's index is its column
          key={i}
          style={place(b)}
          className={hot.col === i ? 'bg-selection' : ''}
        />
      ))}
    </>
  );

  // Pointer targets over the header labels; the tint itself is drawn under them.
  const zones = [...geometry.rowHeads, ...geometry.columnHeads].map((b, i) => (
    <div
      // biome-ignore lint/suspicious/noArrayIndexKey: rows first, then columns
      key={i}
      aria-hidden
      style={place(b)}
      onMouseEnter={() => setHot({ row: i % n, col: i % n })}
      onMouseLeave={() => setHot(COLD)}
    />
  ));

  return (
    <Figure drawing={geometry} under={under}>
      {zones}
      <table
        ref={grid}
        aria-label="Component boundaries"
        aria-rowcount={n}
        aria-colcount={n}
        onKeyDown={move}
        className="contents"
      >
        <tbody className="contents">
          {geometry.rows.map((row, r) => (
            <tr key={keyOf(row.key)} aria-rowindex={r + 1} className="contents">
              {geometry.cells
                .filter((c) => c.row === r)
                .map((c) => {
                  const kinds = geometry.marks
                    .filter((m) => m.row === c.row && m.col === c.col)
                    .map((m) => m.kind);
                  const label =
                    kinds.length === 0
                      ? `${nameOf(c.row)}, ${nameOf(c.col)}: no relation`
                      : `${nameOf(c.row)} ${kinds.join(' and ')} ${nameOf(c.col)}`;
                  const props: CellProps = {
                    'data-cell': `${c.row},${c.col}`,
                    tabIndex: focus.row === c.row && focus.col === c.col ? 0 : -1,
                    style: place(c.box),
                    className: 'focus-visible:z-10',
                    onMouseEnter: () => setHot({ row: c.row, col: c.col }),
                    onMouseLeave: () => setHot(COLD),
                    onFocus: () => setFocus({ row: c.row, col: c.col }),
                  };
                  return kinds.length === 0 ? (
                    <td key={c.col} aria-colindex={c.col + 1} aria-label={label} {...props} />
                  ) : (
                    <td key={c.col} aria-colindex={c.col + 1} className="contents">
                      <MarkLink cell={c} geometry={geometry} label={label} cellProps={props} />
                    </td>
                  );
                })}
            </tr>
          ))}
        </tbody>
      </table>
    </Figure>
  );
}

interface CellProps {
  'data-cell': string;
  tabIndex: number;
  style: CSSProperties;
  className: string;
  onMouseEnter: () => void;
  onMouseLeave: () => void;
  onFocus: () => void;
}

interface MarkLinkProps {
  cell: MatrixCell;
  geometry: BoundaryMatrixGeometry;
  label: string;
  cellProps: CellProps;
}

/** The same link semantics `Ref` has, aimed at the pair's target: its page. */
function MarkLink({ cell, geometry, label, cellProps }: MarkLinkProps) {
  const { ws, links } = useScope();
  const source = geometry.rows[cell.row]?.key;
  const target = geometry.rows[cell.col]?.key;
  if (links === 'inert' || source === undefined || target === undefined) {
    return <a {...cellProps} role="link" aria-disabled="true" aria-label={label} />;
  }
  return (
    <Link
      {...cellProps}
      aria-label={label}
      to="/w/$ws/e/$key"
      params={{ ws, key: keyOf(target) }}
      search={(prev) => carried(shellSearch.parse(prev))}
    />
  );
}
