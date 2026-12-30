// A component's boundaries as a chart: the component as the hub, every boundary fanning out to
// the right under the type of what it reaches, each relation named on its own branch (the bans
// in the forbid red), under a strip of the component's standing. Hovering or focusing a row
// lights its branch and peeks what the edge says (a use's purpose, a ban's reasons); a
// click opens the target's page. In a narrow box or under a touch
// it stacks as a list with the notes inline.
import { PreviewCard } from '@base-ui/react/preview-card';
import { GraphIcon } from '@phosphor-icons/react';
import { Link } from '@tanstack/react-router';
import { clsx } from 'clsx';
import type { FocusEvent } from 'react';
import { useState } from 'react';
import { match } from 'ts-pattern';
import { keyOf, kindPlural } from '../ael/keys';
import type { ComponentSpec, ShowEntityDetail } from '../ael/schema';
import { bodyOf } from '../ael/schema';
import { carried, shellSearch } from '../ael/search';
import { titleOf } from '../ael/title';
import { ForbidIcon, KindIcon, Prose, Ref, useScope } from '../atoms';
import { useCoarse } from '../theme/media';
import type {
  BoundaryEdge,
  BoundaryEdges,
  BoundaryGroup,
  ChartLayout,
  EdgeNotes,
  Slot,
} from './BoundaryChart.layout';
import {
  boundaryEdges,
  boundaryLayout,
  CHART,
  edgeCount,
  GROUPS,
  GUTTER,
  MARK_ROOM,
  relationOf,
  tick,
  trunk,
  typesOf,
  visible,
} from './BoundaryChart.layout';

const PEEK_DELAY_MS = 250;

type Hot = string | undefined;
const slotId = (group: BoundaryGroup, key: string): string => `${group}:${key}`;

export function BoundaryChart({ detail }: { detail: ShowEntityDetail }) {
  const body = bodyOf(detail.entity.body);
  if (body.kind !== 'component') {
    return null;
  }
  return <Boundaries detail={detail} spec={body.spec} />;
}

function Boundaries({ detail, spec }: { detail: ShowEntityDetail; spec: ComponentSpec }) {
  const [open, setOpen] = useState<ReadonlySet<BoundaryGroup>>(new Set());
  const edges = boundaryEdges(spec);
  const title = titleOf(detail.entity).text;
  const unfold = (group: BoundaryGroup) => setOpen((o) => new Set([...o, group]));
  // A touch has no hover to light a connector or peek an edge: the list says it all inline.
  const coarse = useCoarse();
  const list = <List edges={edges} open={open} onUnfold={unfold} title={title} />;
  return (
    <section aria-label={`Boundaries of ${title}`} className="@container flex flex-col gap-4 pt-6">
      <Standing detail={detail} spec={spec} title={title} />
      {edgeCount(edges) > 0 &&
        (coarse ? (
          list
        ) : (
          <>
            <div className="hidden @min-[520px]:block">
              <Chart edges={edges} open={open} onUnfold={unfold} title={title} />
            </div>
            <div className="@min-[520px]:hidden">{list}</div>
          </>
        ))}
    </section>
  );
}

// ---------------------------------------------------------------- standing

/** `external` when it is, the parent; then the way into the graph. */
function Standing({
  detail,
  spec,
  title,
}: {
  detail: ShowEntityDetail;
  spec: ComponentSpec;
  title: string;
}) {
  const { ws, links } = useScope();
  const key = keyOf(detail.entity.key);
  const graphLink = (
    <>
      <GraphIcon size={14} aria-hidden />
      Map
    </>
  );
  const linkClass =
    't-label ml-auto inline-flex h-5 shrink-0 items-center gap-1 text-secondary hover:text-ink';
  return (
    <div className="flex flex-wrap items-center gap-x-1.5 gap-y-1.5">
      {spec.external && (
        <span className="t-label inline-flex min-h-5 items-center border border-resting px-1.5 text-secondary">
          external
        </span>
      )}
      {spec.parent !== undefined && (
        <span className="ml-1 inline-flex min-w-0 items-center gap-1.5">
          <span className="t-label text-secondary">in</span>
          <Ref entityKey={spec.parent} fit />
        </span>
      )}
      {links === 'inert' ? (
        <span className={linkClass}>{graphLink}</span>
      ) : (
        <Link
          to="/w/$ws"
          params={{ ws }}
          search={(prev) => ({ ...carried(shellSearch.parse(prev)), view: 'graph', at: key })}
          aria-label={`${title} on the system map`}
          className={linkClass}
        >
          {graphLink}
        </Link>
      )}
    </div>
  );
}

// ---------------------------------------------------------------- shared pieces

function GroupName({ group }: { group: BoundaryGroup }) {
  return group === 'forbids' ? (
    <span className="t-label inline-flex items-center gap-1 text-forbid">
      <ForbidIcon size={12} />
      {group}
    </span>
  ) : (
    <span className="t-label text-secondary">{relationOf(group)}</span>
  );
}

function More({
  group,
  count,
  onUnfold,
}: {
  group: BoundaryGroup;
  count: number;
  onUnfold: (group: BoundaryGroup) => void;
}) {
  return (
    <button
      type="button"
      aria-label={`${count} more: ${relationOf(group)}`}
      onClick={() => onUnfold(group)}
      className="t-label inline-flex h-5 cursor-pointer items-center text-secondary hover:text-ink"
    >
      +{count} more
    </button>
  );
}

/** What the edge says: prose first, then the references it names. */
function Notes({ notes }: { notes: EdgeNotes }) {
  return (
    <div className="flex min-w-0 flex-col gap-1">
      {notes.purpose !== undefined && <Prose text={notes.purpose} className="t-note" />}
      {notes.reason !== undefined && <Prose text={notes.reason} className="t-note" />}
      {notes.per !== undefined && (
        <span className="flex min-w-0 items-baseline gap-2">
          <span className="t-label shrink-0 text-secondary">per</span>
          <Ref entityKey={notes.per} peek={false} />
        </span>
      )}
    </div>
  );
}

function Peek({ edge, title }: { edge: BoundaryEdge; title: string }) {
  const { graph } = useScope();
  const target = graph.get(edge.key);
  const forbid = edge.group === 'forbids';
  return (
    <div className="flex flex-col gap-1.5">
      <span className="flex min-w-0 flex-wrap items-center gap-x-1.5 gap-y-0.5">
        <span className="t-label text-secondary">{title}</span>
        <span className={clsx('t-label', forbid ? 'text-forbid' : 'text-secondary')}>
          {relationOf(edge.group)}
        </span>
        {target !== undefined && (
          <span className="inline-flex min-w-0 items-center gap-1.5">
            <KindIcon
              kind={target.entity.key.kind}
              className={forbid ? 'text-forbid' : undefined}
            />
            <span className="t-strong">{titleOf(target.entity).text}</span>
          </span>
        )}
      </span>
      {target !== undefined && (
        <p className="line-clamp-3">
          <Prose text={target.entity.statement} />
        </p>
      )}
      {edge.notes !== undefined && (
        <div className="border-resting border-t pt-1.5">
          <Notes notes={edge.notes} />
        </div>
      )}
    </div>
  );
}

// ---------------------------------------------------------------- chart

type Lit = 'rest' | 'lit' | 'dim';
/** A row lights its own tick and its branch's trunk; the hub lights everything. */
const litOf = (hot: Hot, id: string, group: BoundaryGroup): Lit =>
  match(hot)
    .returnType<Lit>()
    .with(undefined, () => 'rest')
    .with('center', id, `${group}:branch`, () => 'lit')
    .otherwise(() => 'dim');
const groupOf = (hot: Hot): string | undefined => hot?.split(':')[0];

const STROKE: Record<'plain' | 'forbid', Record<Lit, string>> = {
  plain: { rest: 'stroke-tertiary', lit: 'stroke-ink', dim: 'stroke-tertiary opacity-30' },
  forbid: { rest: 'stroke-forbid/60', lit: 'stroke-forbid', dim: 'stroke-forbid/60 opacity-30' },
};
const FILL: Record<Lit, string> = {
  rest: 'fill-tertiary',
  lit: 'fill-ink',
  dim: 'fill-tertiary opacity-30',
};
const SMOOTH = 'transition-[opacity,stroke] duration-150 motion-reduce:transition-none';

const slotKey = (slot: Slot): string =>
  slot.type === 'target' ? slotId(slot.group, slot.key) : `${slot.group}:more`;

/** The end mark of a row: none for a more row, a ring with a slash for a forbid, an arrowhead otherwise. */
function slotMark(slot: Slot, width: number, stroke: string, fill: string) {
  if (slot.type === 'more') {
    return null;
  }
  if (slot.group === 'forbids') {
    const cx = width - 5;
    return (
      <g className={clsx(stroke, 'fill-ground')} strokeWidth={1.25}>
        <circle cx={cx} cy={slot.y} r={4} />
        <line x1={cx - 2.8} y1={slot.y + 2.8} x2={cx + 2.8} y2={slot.y - 2.8} />
      </g>
    );
  }
  return (
    <path
      d={`M ${width - MARK_ROOM.arrow} ${slot.y - 3.5} L ${width - 1} ${slot.y} L ${width - MARK_ROOM.arrow} ${slot.y + 3.5} Z`}
      className={fill}
    />
  );
}

/** The trunks with their relation named on them, the bus and a tick to every row. */
function Gutter({
  layout,
  hot,
  onHot,
}: {
  layout: ChartLayout;
  hot: Hot;
  onHot: (id: Hot) => void;
}) {
  const { width, bus } = GUTTER;
  const branchLit = (group: BoundaryGroup): Lit => {
    if (hot === undefined) {
      return 'rest';
    }
    return hot === 'center' || groupOf(hot) === group ? 'lit' : 'dim';
  };
  return (
    <div className="relative" style={{ width, height: layout.height }}>
      <svg
        aria-hidden
        width={width}
        height={layout.height}
        viewBox={`0 0 ${width} ${layout.height}`}
        className="absolute inset-0 overflow-visible"
      >
        {layout.branches.map((branch) => {
          const lit = branchLit(branch.group);
          const forbid = branch.group === 'forbids';
          return (
            <path
              key={branch.group}
              data-lit={lit}
              d={trunk(layout.center, branch.y)}
              fill="none"
              strokeWidth={lit === 'lit' ? 1.5 : 1}
              className={clsx(STROKE[forbid ? 'forbid' : 'plain'][lit], SMOOTH)}
            />
          );
        })}
        {layout.slots.map((slot) => {
          const id = slotKey(slot);
          const lit = litOf(hot, id, slot.group);
          const forbid = slot.group === 'forbids';
          const branch = layout.branches.find((b) => b.group === slot.group);
          const from = branch?.y ?? slot.y;
          const stroke = STROKE[forbid ? 'forbid' : 'plain'][lit];
          return (
            <g key={id}>
              <path
                data-lit={lit}
                d={tick(from, slot.y, forbid ? MARK_ROOM.forbid : MARK_ROOM.arrow)}
                fill="none"
                strokeWidth={lit === 'lit' ? 1.5 : 1}
                strokeDasharray={slot.type === 'more' ? '2 3' : undefined}
                className={clsx(stroke, SMOOTH)}
              />
              {slotMark(slot, width, stroke, FILL[lit])}
            </g>
          );
        })}
        {/* The bus never outruns its rows: a dot where a lone row's trunk meets it. */}
        {layout.branches
          .filter((b) => b.top !== b.bottom)
          .map((branch) => (
            <circle
              key={`${branch.group}:join`}
              cx={bus}
              cy={branch.y}
              r={1.5}
              className={FILL[branchLit(branch.group)]}
            />
          ))}
      </svg>
      {layout.branches.map((branch) => (
        <span
          key={branch.group}
          className="absolute flex h-4 -translate-x-1/2 -translate-y-1/2 items-center bg-ground px-1"
          style={{ left: GUTTER.label, top: branch.y }}
          onPointerEnter={() => onHot(`${branch.group}:branch`)}
        >
          <GroupName group={branch.group} />
        </span>
      ))}
    </div>
  );
}

function Row({
  slot,
  edge,
  hot,
  title,
  onHot,
  onUnfold,
}: {
  slot: Slot;
  edge?: BoundaryEdge;
  hot: Hot;
  title: string;
  onHot: (id: string) => void;
  onUnfold: (group: BoundaryGroup) => void;
}) {
  const id = slotKey(slot);
  const place = { top: slot.y - CHART.row / 2, height: CHART.row };
  const className = clsx('absolute inset-x-0 flex items-center px-2', hot === id && 'bg-panel');
  if (slot.type === 'more' || edge === undefined) {
    return (
      <div className={className} style={place} onPointerEnter={() => onHot(id)}>
        {slot.type === 'more' && <More group={slot.group} count={slot.more} onUnfold={onUnfold} />}
      </div>
    );
  }
  return (
    <PreviewCard.Root>
      <PreviewCard.Trigger
        delay={PEEK_DELAY_MS}
        render={
          // biome-ignore lint/a11y/noStaticElementInteractions: hover lights the branch; the link inside is the control
          <div
            className={className}
            style={place}
            onPointerEnter={() => onHot(id)}
            onFocus={() => onHot(id)}
          />
        }
      >
        <Ref
          entityKey={edge.target}
          peek={false}
          fit
          tone={edge.group === 'forbids' ? 'forbid' : undefined}
        />
      </PreviewCard.Trigger>
      <PreviewCard.Portal>
        <PreviewCard.Positioner
          side="right"
          align="center"
          sideOffset={8}
          collisionPadding={8}
          className="z-50"
        >
          <PreviewCard.Popup className="surface-popup motion-popup w-[300px] p-3">
            <Peek edge={edge} title={title} />
          </PreviewCard.Popup>
        </PreviewCard.Positioner>
      </PreviewCard.Portal>
    </PreviewCard.Root>
  );
}

function Rows({
  layout,
  edges,
  hot,
  title,
  onHot,
  onUnfold,
}: {
  layout: ChartLayout;
  edges: BoundaryEdges;
  hot: Hot;
  title: string;
  onHot: (id: string) => void;
  onUnfold: (group: BoundaryGroup) => void;
}) {
  const byKey = new Map(GROUPS.flatMap((g) => edges[g].map((e) => [slotId(g, e.key), e])));
  return (
    <div className="relative min-w-0" style={{ height: layout.height }}>
      {layout.headings.map((heading) => (
        <h4
          key={heading.kind}
          className="t-caps absolute inset-x-0 flex h-5 items-center px-2 text-secondary"
          style={{ top: heading.y }}
        >
          {kindPlural(heading.kind)}
        </h4>
      ))}
      {layout.slots.map((slot) => (
        <Row
          key={slotKey(slot)}
          slot={slot}
          edge={slot.type === 'target' ? byKey.get(slotId(slot.group, slot.key)) : undefined}
          hot={hot}
          title={title}
          onHot={onHot}
          onUnfold={onUnfold}
        />
      ))}
    </div>
  );
}

function Chart({
  edges,
  open,
  onUnfold,
  title,
}: {
  edges: BoundaryEdges;
  open: ReadonlySet<BoundaryGroup>;
  onUnfold: (group: BoundaryGroup) => void;
  title: string;
}) {
  const [hot, setHot] = useState<Hot>();
  const layout = boundaryLayout(edges, open);
  const leave = (event: FocusEvent<HTMLDivElement>) => {
    if (!event.currentTarget.contains(event.relatedTarget)) {
      setHot(undefined);
    }
  };
  return (
    // biome-ignore lint/a11y/noStaticElementInteractions: leaving the chart puts its branches back to rest
    <div
      className="grid grid-cols-[auto_auto_minmax(0,1fr)] items-start"
      onPointerLeave={() => setHot(undefined)}
      onBlur={leave}
    >
      <div className="flex items-center" style={{ height: layout.height }}>
        <div
          className={clsx(
            'flex max-w-[180px] items-center gap-2 border bg-panel px-3',
            hot === 'center' ? 'border-ink' : 'border-rail',
          )}
          style={{ height: CHART.center }}
          onPointerEnter={() => setHot('center')}
        >
          <KindIcon kind="component" size={18} />
          <span className="t-strong truncate">{title}</span>
        </div>
      </div>
      <Gutter layout={layout} hot={hot} onHot={setHot} />
      <Rows
        layout={layout}
        edges={edges}
        hot={hot}
        title={title}
        onHot={setHot}
        onUnfold={onUnfold}
      />
    </div>
  );
}

// ---------------------------------------------------------------- list

/** Under the hub, each type's heading over its relations, each relation over its targets. */
function List({
  edges,
  open,
  onUnfold,
  title,
}: {
  edges: BoundaryEdges;
  open: ReadonlySet<BoundaryGroup>;
  onUnfold: (group: BoundaryGroup) => void;
  title: string;
}) {
  return (
    <div className="flex flex-col">
      <div className="flex h-9 items-center gap-2 self-start border border-rail bg-panel px-3">
        <KindIcon kind="component" size={18} />
        <span className="t-strong">{title}</span>
      </div>
      <div className="ml-[21px] flex flex-col gap-5 border-resting border-l pt-3 pl-4">
        {typesOf(edges).map((type) => (
          <section key={type.kind} className="flex flex-col gap-2">
            <h4 className="t-caps text-secondary">{kindPlural(type.kind)}</h4>
            {type.groups.map((group) => {
              const all = edges[group];
              const { more } = visible(
                all.map((e) => e.key),
                open.has(group),
              );
              const shown = all.slice(0, all.length - more);
              return (
                <div key={group} className="flex flex-col gap-1.5">
                  <GroupName group={group} />
                  <ul className="flex flex-col gap-2 border-resting border-l pl-3">
                    {shown.map((edge) => (
                      <li key={edge.key} className="flex min-w-0 flex-col gap-0.5">
                        <Ref
                          entityKey={edge.target}
                          peek={false}
                          tone={group === 'forbids' ? 'forbid' : undefined}
                        />
                        {edge.notes !== undefined && <Notes notes={edge.notes} />}
                      </li>
                    ))}
                    {more > 0 && (
                      <li>
                        <More group={group} count={more} onUnfold={onUnfold} />
                      </li>
                    )}
                  </ul>
                </div>
              );
            })}
          </section>
        ))}
      </div>
    </div>
  );
}
