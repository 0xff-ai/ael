// The map's pack tray: each shown pack's groups (its milestones, or another grouping field's
// values) as chips that light their blast radius on the map, and the records on the selected
// node, each opening in the docked inspector, where leader lines tie it back to its cards.

import type { RefObject } from 'react';
import { type ReactNode, useEffect, useState } from 'react';
import { CapsLabel } from '../../atoms';
import type { Pack } from '../model';
import type { Placed } from '../placement';
import { groupRows } from '../query';
import { FieldChip, RecordId, RowGlyph, ValueChip } from './Chips';
import { Glyph } from './Glyph';
import { usePacks } from './RecordDetail';

export interface TrayGroup {
  pack: string;
  value: string;
  rows: ReadonlySet<string>;
}

/** The groups a shown pack offers the tray: by its own grouping field. */
export function trayGroups(pack: Pack): TrayGroup[] {
  if (pack.group === undefined) return [];
  return groupRows(pack, pack.rows, pack.group).flatMap((g) =>
    g.value === undefined || g.value.startsWith('?')
      ? []
      : [{ pack: pack.id, value: g.value, rows: new Set(g.rows.map((r) => r.key)) }],
  );
}

function GroupChip({
  pack,
  group,
  pressed,
  onPress,
  onPreview,
}: {
  pack: Pack;
  group: TrayGroup;
  pressed: boolean;
  onPress: () => void;
  onPreview: (on: boolean) => void;
}) {
  const packs = usePacks();
  const linked = packs.row(group.value);
  const label: ReactNode =
    linked !== undefined ? (
      <span className="flex min-w-0 items-center gap-1.5">
        <RowGlyph pack={pack} row={linked} base={8} />
        <span className="t-note truncate text-ink">{linked.title}</span>
      </span>
    ) : (
      <ValueChip value={group.value} strong />
    );
  return (
    <button
      type="button"
      aria-pressed={pressed}
      onClick={onPress}
      onPointerEnter={() => onPreview(true)}
      onPointerLeave={() => onPreview(false)}
      onFocus={() => onPreview(true)}
      onBlur={() => onPreview(false)}
      title={linked?.title ?? group.value}
      className={`flex min-w-0 max-w-[220px] items-center border px-1 text-left focus-inset pointer-coarse:py-2 ${pressed ? 'border-ink bg-selection' : 'border-resting hover:bg-selection'}`}
    >
      {label}
    </button>
  );
}

export function PackTray({
  shown,
  picked,
  onPick,
  onPreview,
  node,
  nodeTitle,
  records,
  onInspect,
}: {
  shown: readonly Pack[];
  picked?: TrayGroup;
  onPick: (group: TrayGroup | undefined) => void;
  onPreview: (group: TrayGroup | undefined) => void;
  /** The selected node, and the records on it. */
  node?: string;
  nodeTitle?: string;
  records: readonly Placed[];
  onInspect: (key: string) => void;
}) {
  const packs = usePacks();
  return (
    <div data-testid="pack-tray" className="flex min-w-0 flex-col gap-3">
      {shown.map((pack) => {
        const groups = trayGroups(pack);
        if (groups.length === 0) return null;
        return (
          <section
            key={pack.id}
            aria-label={`${pack.id} ${pack.group}`}
            className="flex min-w-0 flex-col gap-1.5"
          >
            <span className="flex items-center gap-1.5">
              <Glyph ordinal={pack.ordinal} size={8} />
              <CapsLabel className="text-secondary">{pack.group}</CapsLabel>
            </span>
            <div className="flex min-w-0 flex-wrap gap-1">
              {groups.map((g) => {
                const same = picked?.pack === g.pack && picked.value === g.value;
                return (
                  <GroupChip
                    key={g.value}
                    pack={pack}
                    group={g}
                    pressed={same}
                    onPress={() => onPick(same ? undefined : g)}
                    onPreview={(on) => onPreview(on ? g : undefined)}
                  />
                );
              })}
            </div>
          </section>
        );
      })}
      {node !== undefined && records.length > 0 && (
        <section
          aria-label={`Records on ${nodeTitle ?? node}`}
          className="flex min-w-0 flex-col gap-1"
        >
          <CapsLabel className="truncate text-secondary">On {nodeTitle ?? node}</CapsLabel>
          <ul className="flex flex-col">
            {records.map(({ row, member }) => {
              const pack = packs.get(row.pack);
              if (pack === undefined) return null;
              return (
                <li key={row.key}>
                  <button
                    type="button"
                    onClick={() => onInspect(row.key)}
                    className="flex w-full min-w-0 flex-col gap-0.5 px-1 py-1 text-left hover:bg-selection focus-inset"
                  >
                    <span className="flex min-w-0 flex-wrap items-center gap-x-1.5 gap-y-0.5">
                      <RowGlyph pack={pack} row={row} />
                      <RecordId row={row} />
                      {pack.lifecycle !== undefined && (
                        <FieldChip pack={pack} row={row} field={pack.lifecycle} />
                      )}
                      {pack.rank !== undefined && (
                        <FieldChip pack={pack} row={row} field={pack.rank} />
                      )}
                    </span>
                    <span className="t-note line-clamp-2 text-ink">
                      {row.title}
                      {member !== undefined && (
                        <span className="t-mono-s text-tertiary">
                          {' '}
                          · {member.slice(member.lastIndexOf(':') + 1)}
                        </span>
                      )}
                    </span>
                  </button>
                </li>
              );
            })}
          </ul>
        </section>
      )}
    </div>
  );
}

/**
 * Leader lines from each card a record lands on to the map's right edge, where the docked
 * inspector holds the record. Follows the cards as the map pans and zooms.
 */
export function LeaderLines({
  host,
  nodes,
}: {
  host: RefObject<HTMLElement | null>;
  nodes: readonly string[];
}) {
  const [paths, setPaths] = useState<string[]>([]);
  useEffect(() => {
    let frame = 0;
    let last = '';
    const tick = () => {
      const el = host.current;
      if (el !== null) {
        const box = el.getBoundingClientRect();
        const toY = 110;
        const toX = box.width;
        const next = nodes.flatMap((n) => {
          const card = el.querySelector(`[data-atlas-key="${CSS.escape(n)}"]`);
          if (card === null) return [];
          const r = card.getBoundingClientRect();
          const x = r.right - box.left;
          const y = r.top - box.top + r.height / 2;
          if (x < 0 || x > toX || y < -40 || y > box.height + 40) return [];
          const bend = Math.max(24, (toX - x) / 2);
          return [
            `M ${x.toFixed(1)} ${y.toFixed(1)} C ${(x + bend).toFixed(1)} ${y.toFixed(1)}, ${(toX - bend).toFixed(1)} ${toY}, ${toX} ${toY}`,
          ];
        });
        const key = next.join('|');
        if (key !== last) {
          last = key;
          setPaths(next);
        }
      }
      frame = requestAnimationFrame(tick);
    };
    frame = requestAnimationFrame(tick);
    return () => cancelAnimationFrame(frame);
  }, [host, nodes]);
  return (
    <svg
      aria-hidden
      data-testid="leader-lines"
      className="pointer-events-none absolute inset-0 size-full overflow-visible"
    >
      {paths.map((d) => (
        <path
          key={d}
          d={d}
          fill="none"
          stroke="var(--ael-accent)"
          strokeWidth={1}
          strokeDasharray="3 3"
        />
      ))}
    </svg>
  );
}
