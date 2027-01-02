// A component's boundaries as a chart: the component as the hub, what depends on it to the left and
// what it holds, reaches, forbids and serves to the right, each relation named on its own branch
// (the bans in the forbid red, over the reason they share), below a strip of the component's
// standing. Hovering or focusing a row lights its branch and peeks what the edge says; a click
// opens the target's page. A narrower box has room for one side, so every branch fans out to the
// right; in a narrow one or under a touch it stacks as a list with the notes inline.
import { PreviewCard } from '@base-ui/react/preview-card';
import { GraphIcon } from '@phosphor-icons/react';
import { Link } from '@tanstack/react-router';
import { clsx } from 'clsx';
import type { FocusEvent } from 'react';
import { useState } from 'react';
import { match } from 'ts-pattern';
import { keyOf, kindPlural } from '../ael/keys';
import type { ComponentSpec, ExternSpec, ShowEntityDetail } from '../ael/schema';
import { bodyOf } from '../ael/schema';
import { carried, shellSearch } from '../ael/search';
import { titleOf } from '../ael/title';
import { ForbidIcon, KindIcon, Prose, Ref, useScope } from '../atoms';
import { useCoarse } from '../theme/media';
import type {
  BoundaryEdge,
  BoundaryGroup,
  ChartLayout,
  EdgeNotes,
  Slot,
} from './BoundaryChart.layout';
import {
  boundaryGroups,
  boundaryLayout,
  CHART,
  GUTTER,
  hubCenter,
  MARK_ROOM,
  reasonRuns,
  tick,
  trunk,
  typesOf,
  visible,
} from './BoundaryChart.layout';

const PEEK_DELAY_MS = 250;

/** The lit part of a chart: the hub, a branch or a row. */
type Hot = { group?: string; slot?: string } | undefined;

interface ChartProps {
  groups: readonly BoundaryGroup[];
  /** The groups shown whole, by id. */
  open: ReadonlySet<string>;
  onUnfold: (group: string) => void;
  title: string;
  hubKind: 'component' | 'extern';
}

export function BoundaryChart({ detail }: { detail: ShowEntityDetail }) {
  const body = bodyOf(detail.entity.body);
  if (body.kind !== 'component' && body.kind !== 'extern') {
    return null;
  }
  return <Boundaries detail={detail} hubKind={body.kind} spec={body.spec} />;
}

function Boundaries({
  detail,
  hubKind,
  spec,
}: {
  detail: ShowEntityDetail;
  hubKind: 'component' | 'extern';
  spec: ComponentSpec | ExternSpec;
}) {
  const [open, setOpen] = useState<ReadonlySet<string>>(new Set());
  const groups = boundaryGroups(spec, detail.incoming);
  const title = titleOf(detail.entity).text;
  const chart: ChartProps = {
    groups,
    open,
    onUnfold: (group) => setOpen((o) => new Set([...o, group])),
    title,
    hubKind,
  };
  // A touch has no hover to light a connector or peek an edge: the list says it all inline.
  const coarse = useCoarse();
  return (
    <section aria-label={`Boundaries of ${title}`} className="@container flex flex-col gap-4 pt-6">
      <Standing detail={detail} title={title} />
      {groups.length > 0 &&
        (coarse ? (
          <List {...chart} />
        ) : (
          <>
            <div className="hidden @min-[860px]:block">
              <Chart {...chart} sides="both" />
            </div>
            <div className="hidden @min-[520px]:block @min-[860px]:hidden">
              <Chart {...chart} sides="right" />
            </div>
            <div className="@min-[520px]:hidden">
              <List {...chart} />
            </div>
          </>
        ))}
    </section>
  );
}

// ---------------------------------------------------------------- standing

/** The way into the system map. */
function Standing({ detail, title }: { detail: ShowEntityDetail; title: string }) {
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
      {links === 'inert' ? (
        <span className={linkClass}>{graphLink}</span>
      ) : (
        <Link
          to="/w/$ws"
          params={{ ws }}
          search={(prev) => ({ ...carried(shellSearch.parse(prev)), view: 'graph', at: key })}
          // Not from the map to itself.
          activeOptions={{ includeSearch: true }}
          activeProps={{ style: { display: 'none' } }}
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
  return group.forbid ? (
    <span className="t-label inline-flex items-center gap-1 whitespace-nowrap text-forbid">
      <ForbidIcon size={12} />
      {group.label}
    </span>
  ) : (
    <span className="t-label whitespace-nowrap text-secondary">{group.label}</span>
  );
}

function More({
  group,
  count,
  onUnfold,
}: {
  group: BoundaryGroup;
  count: number;
  onUnfold: (group: string) => void;
}) {
  return (
    <button
      type="button"
      aria-label={`${count} more: ${group.label}`}
      onClick={() => onUnfold(group.id)}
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

function Peek({ edge, group, title }: { edge: BoundaryEdge; group: BoundaryGroup; title: string }) {
  const { graph } = useScope();
  const target = graph.get(edge.key);
  return (
    <div className="flex flex-col gap-1.5">
      <span className="flex min-w-0 flex-wrap items-center gap-x-1.5 gap-y-0.5">
        <span className="t-label text-secondary">{title}</span>
        <span className={clsx('t-label', group.forbid ? 'text-forbid' : 'text-secondary')}>
          {group.label}
        </span>
        {target !== undefined && (
          <span className="inline-flex min-w-0 items-center gap-1.5">
            <KindIcon
              kind={target.entity.key.kind}
              className={group.forbid ? 'text-forbid' : undefined}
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
const strokeOf = (group: BoundaryGroup, lit: Lit): string =>
  STROKE[group.forbid ? 'forbid' : 'plain'][lit];

const slotKey = (slot: Slot): string =>
  `${slot.group}:${slot.type}:${slot.type === 'more' ? '' : slot.key}`;

/** A row lights its own tick and its branch's trunk; a branch or the hub lights all its ticks. */
const tickLit = (hot: Hot, slot: Slot): Lit =>
  match(hot)
    .returnType<Lit>()
    .with(undefined, () => 'rest')
    .when(
      (h) =>
        (h?.group ?? slot.group) === slot.group && (h?.slot ?? slotKey(slot)) === slotKey(slot),
      () => 'lit',
    )
    .otherwise(() => 'dim');
const trunkLit = (hot: Hot, group: BoundaryGroup): Lit =>
  match(hot)
    .returnType<Lit>()
    .with(undefined, () => 'rest')
    .when(
      (h) => (h?.group ?? group.id) === group.id,
      () => 'lit',
    )
    .otherwise(() => 'dim');

/**
 * The mark of a row at `y`, at the end the relation points to: a ring with a slash for what the
 * component forbids, an arrowhead for the rest. What depends on the component points at the hub.
 */
function EndMark({ group, y, lit }: { group: BoundaryGroup; y: number; lit: Lit }) {
  const { width } = GUTTER;
  if (group.forbid) {
    const cx = width - 5;
    return (
      <g className={clsx(strokeOf(group, lit), 'fill-ground')} strokeWidth={1.25}>
        <circle cx={cx} cy={y} r={4} />
        <line x1={cx - 2.8} y1={y + 2.8} x2={cx + 2.8} y2={y - 2.8} />
      </g>
    );
  }
  return (
    <path
      d={`M ${width - MARK_ROOM.arrow} ${y - 3.5} L ${width - 1} ${y} L ${width - MARK_ROOM.arrow} ${y + 3.5} Z`}
      className={FILL[lit]}
    />
  );
}

const roomOf = (group: BoundaryGroup): number => {
  if (group.side === 'in') {
    return MARK_ROOM.none;
  }
  return group.forbid ? MARK_ROOM.forbid : MARK_ROOM.arrow;
};

/** The connectors of one side: a trunk per branch, its bus and a tick to every row. */
function Connectors({
  layout,
  center,
  hot,
  mirrored,
}: Pick<FanProps, 'layout' | 'center' | 'hot' | 'mirrored'>) {
  const { width, bus } = GUTTER;
  const { height } = layout;
  const branches = new Map(layout.branches.map((branch) => [branch.group.id, branch]));
  return (
    <svg
      aria-hidden
      width={width}
      height={height}
      viewBox={`0 0 ${width} ${height}`}
      className={clsx('absolute inset-0 overflow-visible', mirrored && '-scale-x-100')}
    >
      {layout.branches.map(({ group, y }) => {
        const lit = trunkLit(hot, group);
        return (
          <path
            key={group.id}
            data-lit={lit}
            d={trunk(center, y)}
            fill="none"
            strokeWidth={lit === 'lit' ? 1.5 : 1}
            className={clsx(strokeOf(group, lit), SMOOTH)}
          />
        );
      })}
      {layout.slots.map((slot) => {
        const branch = branches.get(slot.group);
        if (branch === undefined || slot.type === 'note') {
          return null;
        }
        const { group } = branch;
        const lit = tickLit(hot, slot);
        return (
          <g key={slotKey(slot)}>
            <path
              data-lit={lit}
              d={tick(branch.y, slot.y, roomOf(group))}
              fill="none"
              strokeWidth={lit === 'lit' ? 1.5 : 1}
              strokeDasharray={slot.type === 'more' ? '2 3' : undefined}
              className={clsx(strokeOf(group, lit), SMOOTH)}
            />
            {slot.type === 'target' && group.side === 'out' && (
              <EndMark group={group} y={slot.y} lit={lit} />
            )}
          </g>
        );
      })}
      {/* The bus never outruns its rows: a dot where a lone row's trunk meets it. */}
      {layout.branches
        .filter((branch) => branch.top !== branch.bottom)
        .map(({ group, y }) => (
          <circle key={group.id} cx={bus} cy={y} r={1.5} className={FILL[trunkLit(hot, group)]} />
        ))}
      {mirrored && (
        <path
          d={`M 7 ${center - 3.5} L 1 ${center} L 7 ${center + 3.5} Z`}
          className={FILL[hot === undefined ? 'rest' : 'lit']}
        />
      )}
    </svg>
  );
}

interface FanProps extends ChartProps {
  layout: ChartLayout;
  /** The hub's centre line. */
  center: number;
  hot: Hot;
  onHot: (hot: Hot) => void;
  /** The left side: the rows end where the connectors start. */
  mirrored: boolean;
}

function Gutter({ layout, center, hot, onHot, mirrored }: Omit<FanProps, keyof ChartProps>) {
  const { width, label } = GUTTER;
  return (
    <div className="relative" style={{ width, height: layout.height }}>
      <Connectors layout={layout} center={center} hot={hot} mirrored={mirrored} />
      {layout.branches.map(({ group, y }) => (
        <span
          key={group.id}
          className="absolute flex h-4 -translate-x-1/2 -translate-y-1/2 items-center bg-ground px-1"
          style={{ left: mirrored ? width - label : label, top: y }}
          onPointerEnter={() => onHot({ group: group.id })}
        >
          <GroupName group={group} />
        </span>
      ))}
    </div>
  );
}

/** Why the targets over it are forbidden, on one line. The peek of each says it whole. */
function ReasonRow({ notes, y }: { notes: EdgeNotes; y: number }) {
  return (
    <div
      className="absolute inset-x-0 flex items-start gap-1.5 px-2"
      style={{ top: y - CHART.note / 2, height: CHART.note }}
    >
      {notes.reason !== undefined && (
        <span title={notes.reason} className="min-w-0 truncate">
          <Prose text={notes.reason} className="t-label text-secondary" />
        </span>
      )}
      {notes.per !== undefined && (
        <>
          <span className="t-label shrink-0 text-secondary">per</span>
          <Ref entityKey={notes.per} fit />
        </>
      )}
    </div>
  );
}

function TargetRow({
  edge,
  group,
  y,
  slot,
  hot,
  onHot,
  title,
  mirrored,
}: {
  edge: BoundaryEdge;
  group: BoundaryGroup;
  y: number;
  /** The row's own id among the lit parts. */
  slot: string;
} & Pick<FanProps, 'hot' | 'onHot' | 'title' | 'mirrored'>) {
  const light = () => onHot({ group: group.id, slot });
  return (
    <PreviewCard.Root>
      <PreviewCard.Trigger
        delay={PEEK_DELAY_MS}
        render={
          // biome-ignore lint/a11y/noStaticElementInteractions: hover lights the branch; the link inside is the control
          <div
            className={clsx(
              'absolute inset-x-0 flex items-center px-2',
              // The icons stand in one column at the connectors' ends on both sides.
              mirrored && 'justify-end [&_a]:flex-row-reverse',
              hot?.slot === slot && 'bg-panel',
            )}
            style={{ top: y - CHART.row / 2, height: CHART.row }}
            onPointerEnter={light}
            onFocus={light}
          />
        }
      >
        <Ref entityKey={edge.target} peek={false} fit tone={group.forbid ? 'forbid' : undefined} />
      </PreviewCard.Trigger>
      <PreviewCard.Portal>
        <PreviewCard.Positioner
          side={mirrored ? 'left' : 'right'}
          align="center"
          sideOffset={8}
          collisionPadding={8}
          className="z-50"
        >
          <PreviewCard.Popup className="surface-popup motion-popup w-[300px] p-3">
            <Peek edge={edge} group={group} title={title} />
          </PreviewCard.Popup>
        </PreviewCard.Positioner>
      </PreviewCard.Portal>
    </PreviewCard.Root>
  );
}

function Rows({ layout, groups, hot, title, onHot, onUnfold, mirrored }: FanProps) {
  const byId = new Map(groups.map((group) => [group.id, group]));
  return (
    <div className="relative min-w-0" style={{ height: layout.height }}>
      {layout.headings.map((heading) => (
        <h4
          key={heading.kind}
          className={clsx(
            't-section absolute inset-x-0 flex h-5 items-center px-2 text-secondary',
            mirrored && 'justify-end',
          )}
          style={{ top: heading.y }}
        >
          {kindPlural(heading.kind)}
        </h4>
      ))}
      {layout.slots.map((slot) => {
        const group = byId.get(slot.group);
        const id = slotKey(slot);
        if (group === undefined) {
          return null;
        }
        if (slot.type === 'note') {
          return <ReasonRow key={id} notes={slot.notes} y={slot.y} />;
        }
        if (slot.type === 'more') {
          return (
            <div
              key={id}
              className={clsx(
                'absolute inset-x-0 flex items-center px-2',
                mirrored && 'justify-end',
                hot?.slot === id && 'bg-panel',
              )}
              style={{ top: slot.y - CHART.row / 2, height: CHART.row }}
              onPointerEnter={() => onHot({ group: group.id, slot: id })}
            >
              <More group={group} count={slot.more} onUnfold={onUnfold} />
            </div>
          );
        }
        const edge = group.edges.find(({ key }) => key === slot.key);
        return (
          edge !== undefined && (
            <TargetRow
              key={id}
              edge={edge}
              group={group}
              y={slot.y}
              slot={id}
              hot={hot}
              onHot={onHot}
              title={title}
              mirrored={mirrored}
            />
          )
        );
      })}
    </div>
  );
}

/** `both`: what depends on the component on its left. `right`: every branch on its right. */
function Chart({
  groups,
  open,
  onUnfold,
  title,
  hubKind,
  sides,
}: ChartProps & { sides: 'both' | 'right' }) {
  const [hot, setHot] = useState<Hot>();
  const onLeft = sides === 'both' ? groups.filter(({ side }) => side === 'in') : [];
  const onRight = groups.filter((group) => !onLeft.includes(group));
  const center = hubCenter([onLeft, onRight]);
  const leave = (event: FocusEvent<HTMLDivElement>) => {
    if (!event.currentTarget.contains(event.relatedTarget)) {
      setHot(undefined);
    }
  };
  const fan = (some: readonly BoundaryGroup[], mirrored: boolean): FanProps => ({
    groups: some,
    open,
    onUnfold,
    title,
    hubKind,
    layout: boundaryLayout(some, open),
    center,
    hot,
    onHot: setHot,
    mirrored,
  });
  const left = fan(onLeft, true);
  const right = fan(onRight, false);
  return (
    // biome-ignore lint/a11y/noStaticElementInteractions: leaving the chart puts its branches back to rest
    <div
      className={clsx(
        'grid items-start',
        onLeft.length === 0
          ? 'grid-cols-[auto_auto_minmax(0,1fr)]'
          : 'grid-cols-[minmax(0,4fr)_auto_auto_auto_minmax(0,5fr)]',
      )}
      onPointerLeave={() => setHot(undefined)}
      onBlur={leave}
    >
      {onLeft.length > 0 && (
        <>
          <Rows {...left} />
          <Gutter {...left} />
        </>
      )}
      <div
        className={clsx(
          'flex max-w-[180px] items-center gap-2 border bg-panel px-3',
          hubKind === 'extern' && 'border-dashed',
          hot !== undefined && hot.group === undefined ? 'border-ink' : 'border-rail',
        )}
        style={{ height: CHART.center, marginTop: center - CHART.center / 2 }}
        onPointerEnter={() => setHot({})}
      >
        <span className="shrink-0">
          <KindIcon kind={hubKind} size={18} />
        </span>
        <span title={title} className="t-strong row-map line-clamp-2">
          {title}
        </span>
      </div>
      {onRight.length > 0 && (
        <>
          <Gutter {...right} />
          <Rows {...right} />
        </>
      )}
    </div>
  );
}

// ---------------------------------------------------------------- list

/** One relation of the list: its targets, the forbidden ones over the reason they share. */
function ListGroup({
  group,
  open,
  onUnfold,
}: { group: BoundaryGroup } & Pick<ChartProps, 'open' | 'onUnfold'>) {
  const { items, more } = visible(group.edges, open.has(group.id));
  // A purpose is said of one target, a reason of every target it forbids.
  const runs = group.forbid
    ? reasonRuns(items)
    : items.map((edge) => ({ key: edge.key, notes: edge.notes, edges: [edge] }));
  // Targets are spaced alike, but for more space on both sides of a run with a note, to show whose
  // the note is.
  const noted = (index: number) => runs[index]?.notes !== undefined;
  return (
    <div className="flex flex-col gap-1.5">
      <GroupName group={group} />
      <ul className="flex flex-col gap-1 border-resting border-l pl-3">
        {runs.map((run, index) => (
          <li
            key={run.key}
            className={clsx(
              'flex min-w-0 flex-col gap-1',
              index > 0 && (noted(index) || noted(index - 1)) && 'mt-1',
            )}
          >
            {run.edges.map((edge) => (
              <Ref
                key={edge.key}
                entityKey={edge.target}
                peek={false}
                tone={group.forbid ? 'forbid' : undefined}
              />
            ))}
            {run.notes !== undefined && <Notes notes={run.notes} />}
          </li>
        ))}
        {more > 0 && (
          <li className={clsx(noted(runs.length - 1) && 'mt-1')}>
            <More group={group} count={more} onUnfold={onUnfold} />
          </li>
        )}
      </ul>
    </div>
  );
}

/** Under the hub, each type's heading over its relations, each relation over its targets. */
function List({ groups, open, onUnfold, title, hubKind }: ChartProps) {
  return (
    <div className="flex flex-col">
      <div
        className={clsx(
          'flex h-9 items-center gap-2 self-start border border-rail bg-panel px-3',
          hubKind === 'extern' && 'border-dashed',
        )}
      >
        <KindIcon kind={hubKind} size={18} />
        <span className="t-strong">{title}</span>
      </div>
      <div className="ml-[21px] flex flex-col gap-5 border-resting border-l pt-3 pl-4">
        {typesOf(groups).map((type) => (
          <section key={type.kind} className="flex flex-col gap-2">
            <h4 className="t-section text-secondary">{kindPlural(type.kind)}</h4>
            <div className="flex flex-col gap-3">
              {type.groups.map((group) => (
                <ListGroup key={group.id} group={group} open={open} onUnfold={onUnfold} />
              ))}
            </div>
          </section>
        ))}
      </div>
    </div>
  );
}
