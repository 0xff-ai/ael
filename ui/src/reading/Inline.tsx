// Relations read in place. A passage lists what it relates to, one quiet line per verb; a click
// on any reference inside a passage (a relation line, a field's reference) opens that entity
// below it, indented: its title, its statement and its own relation lines, which open further in
// turn. Another click on the same reference, or the entity's close button, folds it again. A
// reference already open further up the trail, or past the depth limit, goes to its page.
import { XIcon } from '@phosphor-icons/react';
import type { ReactNode } from 'react';
import { createContext, useContext, useState } from 'react';
import { regimesOf } from '../ael/body';
import type { Graph } from '../ael/graph';
import type { EntityKey, EntityKind } from '../ael/keys';
import { keyOf } from '../ael/keys';
import { titleOf } from '../ael/title';
import type { RefHandler } from '../atoms';
import {
  ForbidIcon,
  HoldsIn,
  isForbidRel,
  KindIcon,
  kindLabel,
  layerText,
  Prose,
  Ref,
  RefHandlerProvider,
} from '../atoms';
import type { RelGroup } from './relations';
import { relationGroups } from './relations';

/** How deep inline entities nest. */
const MAX_DEPTH = 4;
/** References a relation line shows before its "more" control. */
const LINE_CAP = 6;

/** Open inline entities by trail, kept by a document whose passages mount and unmount. */
const ExpansionMemory = createContext<Map<string, string[]> | null>(null);
export const ExpansionMemoryProvider = ExpansionMemory.Provider;

/**
 * A host for inline entities: every plain click on a reference under `handler` opens (or folds)
 * that entity in `opened`, which the host places below its own content. `trail` is what is
 * already open above it.
 */
export function useExpanding(
  graph: Graph,
  trail: readonly string[],
  /** Inline entities list incoming relations too (no margin shows them). */
  incoming: boolean,
): { handler: RefHandler; opened: ReactNode } {
  // What is open outlives the passage's mount: a windowed document unmounts far passages.
  const memory = useContext(ExpansionMemory);
  const id = trail.join('\n');
  const [open, setOpenState] = useState<string[]>(() => memory?.get(id) ?? []);
  const setOpen = (next: (o: string[]) => string[]) =>
    setOpenState((o) => {
      const n = next(o);
      if (n.length === 0) {
        memory?.delete(id);
      } else {
        memory?.set(id, n);
      }
      return n;
    });
  const handler: RefHandler = {
    open: (key: string) => {
      if (trail.length >= MAX_DEPTH || trail.includes(key) || graph.get(key) === undefined) {
        return false;
      }
      setOpen((o) => (o.includes(key) ? o.filter((k) => k !== key) : [...o, key]));
      return true;
    },
    isOpen: (key: string) => open.includes(key),
    peek: false,
  };
  const opened =
    open.length === 0 ? null : (
      <div className="relative z-[1] flex flex-col gap-2 pt-2">
        {open.map((key) => (
          <InlineEntity
            key={key}
            graph={graph}
            entityKey={key}
            trail={[...trail, key]}
            incoming={incoming}
            onClose={() => setOpen((o) => o.filter((k) => k !== key))}
          />
        ))}
      </div>
    );
  return { handler, opened };
}

/** One entity opened in place: indented under a hairline, collapsible. */
function InlineEntity({
  graph,
  entityKey,
  trail,
  incoming,
  onClose,
}: {
  graph: Graph;
  entityKey: string;
  trail: readonly string[];
  incoming: boolean;
  onClose: () => void;
}) {
  const d = graph.get(entityKey);
  const inner = useExpanding(graph, trail, incoming);
  if (d === undefined) {
    return null;
  }
  const title = titleOf(d.entity);
  const groups = relationGroups(d).filter((g) => incoming || g.dir === 'out');
  return (
    <section
      aria-label={title.text}
      data-inline-entity={entityKey}
      className="flex flex-col gap-1.5 border-resting border-l-[1.5px] pl-4"
    >
      <header className="flex items-start gap-1.5">
        <KindIcon kind={d.entity.key.kind} className="mt-[18px] shrink-0" />
        <div className="flex min-w-0 flex-1 flex-col gap-0.5">
          <span className={`t-note leading-none ${layerText(d.entity.key.kind)}`}>
            {kindLabel(d.entity.key.kind)}
          </span>
          <span
            className={`min-w-0 break-words ${title.mono ? 't-mono font-medium' : 'font-medium'}`}
          >
            {title.text}
          </span>
        </div>
        <button
          type="button"
          aria-label={`Fold ${title.text}`}
          title={`Fold ${title.text}`}
          onClick={onClose}
          className="touch-hit flex size-5 shrink-0 items-center justify-center text-tertiary hover:text-ink"
        >
          <XIcon size={12} aria-hidden />
        </button>
      </header>
      {d.entity.statement !== '' && (
        <p className="text-secondary">
          <Prose text={d.entity.statement} />
        </p>
      )}
      <HoldsIn regimes={regimesOf(d.entity.body)} />
      <RefHandlerProvider value={inner.handler}>
        <RelationLines groups={groups} />
      </RefHandlerProvider>
      {inner.opened}
    </section>
  );
}

/** A passage's relations, one line per verb: the verb, then its references. */
export function RelationLines({ groups }: { groups: readonly RelGroup[] }) {
  if (groups.length === 0) {
    return null;
  }
  return (
    <div className="flex flex-col gap-1">
      {groups.map((g) => (
        <RelationLine key={g.id} group={g} />
      ))}
    </div>
  );
}

/** Groups refs by entity kind in order of first appearance, so each kind is named once. */
function groupRefsByKind(refs: readonly EntityKey[]): { kind: EntityKind; refs: EntityKey[] }[] {
  const by = new Map<EntityKind, EntityKey[]>();
  for (const k of refs) {
    const list = by.get(k.kind);
    if (list === undefined) {
      by.set(k.kind, [k]);
    } else {
      list.push(k);
    }
  }
  return [...by.entries()].map(([kind, list]) => ({ kind, refs: list }));
}

function RelationLine({ group: g }: { group: RelGroup }) {
  const [all, setAll] = useState(false);
  const forbid = isForbidRel(g.rel);
  const shown = all ? g.refs : g.refs.slice(0, LINE_CAP);
  const runs = groupRefsByKind(shown);
  const hasMore = shown.length < g.refs.length;
  return (
    <div
      data-relation={g.id}
      className="grid grid-cols-[104px_minmax(0,1fr)] gap-x-3 @max-[480px]:grid-cols-1"
    >
      <span
        className={`t-label flex h-6 items-center gap-1 ${forbid ? 'text-forbid' : 'text-secondary'}`}
      >
        {forbid && <ForbidIcon size={12} />}
        {g.verb}
      </span>
      <div className="flex min-w-0 flex-col gap-1">
        {runs.map((run, i) => (
          <div key={run.kind} className="flex min-w-0 items-baseline gap-x-2.5">
            <span
              className={`t-note w-[84px] shrink-0 leading-6 ${forbid ? 'text-forbid/85' : layerText(run.kind)}`}
            >
              {kindLabel(run.kind, run.refs.length)}
            </span>
            <span className="flex min-w-0 flex-1 flex-wrap items-center gap-x-3 gap-y-0.5">
              {run.refs.map((k) => (
                <Ref key={keyOf(k)} entityKey={k} tone={forbid ? 'forbid' : undefined} />
              ))}
              {hasMore && i === runs.length - 1 && (
                <button
                  type="button"
                  onClick={() => setAll(true)}
                  className="t-label text-secondary hover:text-ink"
                >
                  more
                </button>
              )}
            </span>
          </div>
        ))}
      </div>
    </div>
  );
}
