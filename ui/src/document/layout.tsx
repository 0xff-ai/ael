// The sheet's typographic structure: caps-labelled groups, the 96 label lane, wrapped refs and
// 120-lane name/text rows. Structure comes from space and type only; nothing is boxed.
import type { ReactNode } from 'react';
import { type EntityKey, type EntityKind, keyOf } from '../ael/keys';
import type { EffectSpec, Phase } from '../ael/schema';
import {
  CapsLabel,
  kindLabel,
  layerText,
  PAIR,
  PAIR_LABEL,
  PAIRS,
  Prose,
  Ref,
  Stamp,
} from '../atoms';

/** A block under a caps label: 24 above the label, 6 below it. */
export function Group({ label, children }: { label: string; children: ReactNode }) {
  return (
    <section className="flex flex-col gap-1.5 pt-6">
      <h2 className="flex items-baseline justify-between">
        <CapsLabel>{label}</CapsLabel>
      </h2>
      {children}
    </section>
  );
}

/** Label/value rows: rows 22 high, 6 apart, labels in a 96 lane (stacked under 480 wide). */
export function Rows({ children }: { children: ReactNode }) {
  return <dl className={`${PAIRS} flex flex-col gap-1.5`}>{children}</dl>;
}

export function Row({ label, children }: { label: string; children: ReactNode }) {
  return (
    <div className={`${PAIR} min-h-[22px] py-px`}>
      <dt className={`t-label ${PAIR_LABEL}`}>{label}</dt>
      {/* A flex column, so a bare mono value sets its own line box instead of sitting on the
          dd's Inter strut (which made scalar rows 23 high). */}
      <dd className="flex min-w-0 flex-1 flex-col items-start">{children}</dd>
    </div>
  );
}

/** React keys for a list whose items may repeat: the item's id, then `#2`, `#3` for repeats. */
function keyed<T>(items: readonly T[], id: (item: T) => string): [string, T][] {
  const seen = new Map<string, number>();
  return items.map((item) => {
    const k = id(item);
    const n = (seen.get(k) ?? 0) + 1;
    seen.set(k, n);
    return [n === 1 ? k : `${k}#${n}`, item];
  });
}

/** References that wrap with 12 between them, optionally grouped by kind with quiet labels. */
export function RefList({
  keys,
  tone,
  grouped = false,
}: {
  keys: readonly EntityKey[];
  tone?: 'forbid';
  grouped?: boolean;
}) {
  if (!grouped) {
    return (
      <span className="flex flex-wrap gap-x-3 gap-y-1">
        {keyed(keys, keyOf).map(([key, k]) => (
          <Ref key={key} entityKey={k} tone={tone} />
        ))}
      </span>
    );
  }
  const by = new Map<EntityKind, EntityKey[]>();
  for (const k of keys) {
    const list = by.get(k.kind);
    if (list === undefined) by.set(k.kind, [k]);
    else list.push(k);
  }
  return (
    <div className="flex flex-col gap-1">
      {[...by.entries()].map(([kind, list]) => (
        <div key={kind} className="flex min-w-0 items-baseline gap-x-2">
          <span
            className={`t-note w-[78px] shrink-0 ${tone === 'forbid' ? 'text-forbid/85' : layerText(kind)}`}
          >
            {kindLabel(kind, list.length)}
          </span>
          <span className="flex min-w-0 flex-1 flex-wrap gap-x-3 gap-y-1">
            {keyed(list, keyOf).map(([key, k]) => (
              <Ref key={key} entityKey={k} tone={tone} />
            ))}
          </span>
        </div>
      ))}
    </div>
  );
}

/** Mono words that wrap with 12 between them. */
export function MonoList({ items }: { items: readonly (string | number)[] }) {
  return (
    <span className="flex flex-wrap gap-x-3">
      {keyed(items, String).map(([key, item]) => (
        <span key={key} className="t-mono">
          {item}
        </span>
      ))}
    </span>
  );
}

/** A state's phases in order: names alone, or a row each once one has a statement. */
export function PhaseList({ phases }: { phases: readonly Phase[] }) {
  if (phases.every((p) => p.statement === undefined)) {
    return <MonoList items={phases.map((p) => p.name)} />;
  }
  return <NamedRows entries={phases.map((p) => [p.name, p.statement] as const)} />;
}

/**
 * `name -> text` records (errors, rejected): the name in t-mono in a lane at least 120
 * wide. A longer identifier widens the lane for every row rather than breaking mid-word, so the
 * texts stay aligned. Under 480 wide each name sits over its text. Takes the full width, because
 * a size container has no intrinsic width and would collapse in a shrink-to-fit parent (`Row`).
 */
export function NamedRows({
  entries,
  struck = false,
}: {
  /** Pairs keep their order whatever the names, and a pair may have no text. */
  entries: Record<string, string> | (readonly [name: string, text: string | undefined])[];
  /** Strike the names through (rejected alternatives). */
  struck?: boolean;
}) {
  return (
    <div className={`${PAIRS} w-full`}>
      <dl className="flex flex-col gap-y-1.5 @min-[480px]:grid @min-[480px]:grid-cols-[minmax(120px,max-content)_1fr] @min-[480px]:gap-x-3">
        {(Array.isArray(entries) ? entries : Object.entries(entries)).map(([name, text]) => (
          <div key={name} className="flex flex-col @min-[480px]:contents">
            <dt className={`t-mono ${struck ? 'text-secondary line-through' : ''}`}>{name}</dt>
            <dd className="min-w-0">{text !== undefined && <Prose text={text} />}</dd>
          </div>
        ))}
      </dl>
    </div>
  );
}

/** Statements as a list with square markers in `tertiary`. */
export function Statements({ items }: { items: readonly string[] }) {
  return (
    <ul className="flex list-[square] flex-col gap-1.5 pl-4 marker:text-tertiary">
      {keyed(items, String).map(([key, s]) => (
        <li key={key} className="t-body">
          <Prose text={s} />
        </li>
      ))}
    </ul>
  );
}

/** Declared effects as direct Stamps, forbidden ones struck. */
export function EffectStamps({ effects }: { effects: EffectSpec }) {
  return (
    <span className="flex flex-wrap gap-x-1.5 gap-y-0.5">
      {(effects.has ?? []).map((e) => (
        <Stamp key={`has:${e}`} tone="direct">
          {e}
        </Stamp>
      ))}
      {(effects.forbids ?? []).map((e) => (
        <Stamp key={`forbids:${e}`} tone="forbidden">
          {e}
        </Stamp>
      ))}
    </span>
  );
}
