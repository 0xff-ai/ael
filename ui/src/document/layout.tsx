// The sheet's typographic structure: labelled groups, the 96 label lane, wrapped refs and
// name/text rows. Structure comes from space and type only; nothing is boxed.
import { clsx } from 'clsx';
import type { ReactNode } from 'react';
import type { EntityKey } from '../ael/keys';
import { keyOf } from '../ael/keys';
import { sentenceCase } from '../ael/labels';
import type { Phase } from '../ael/schema';
import {
  ForbidIcon,
  kindLabel,
  layerText,
  PAIR,
  PAIR_LABEL,
  PAIRS,
  Prose,
  Ref,
  SectionLabel,
} from '../atoms';

/** A block under a section label: 24 above the label, 6 below it. */
export function Group({ label, children }: { label: string; children: ReactNode }) {
  return (
    <section className="flex flex-col gap-1.5 pt-6">
      <h2 className="flex items-baseline justify-between">
        <SectionLabel>{label}</SectionLabel>
      </h2>
      {children}
    </section>
  );
}

/** Label/value rows: rows 22 high, 6 apart, labels in a 96 lane (stacked under 480 wide). */
export function Rows({ children }: { children: ReactNode }) {
  return <dl className={clsx(PAIRS, 'flex flex-col gap-1.5')}>{children}</dl>;
}

/** A label and its value. */
export function Row({
  label,
  field,
  tone,
  children,
}: {
  label: string;
  /** The field it shows, on the element as `data-field`. */
  field?: string;
  tone?: 'forbid';
  children: ReactNode;
}) {
  return (
    <div data-field={field} className={clsx(PAIR, 'min-h-[22px] py-px')}>
      <dt
        className={clsx(
          't-label flex items-center gap-1',
          PAIR_LABEL,
          tone === 'forbid' ? 'text-forbid' : 'text-secondary',
        )}
      >
        {tone === 'forbid' && <ForbidIcon size={12} />}
        {sentenceCase(label)}
      </dt>
      {/* A flex column, so a bare mono value sets its own line box instead of sitting on the
          dd's Inter strut (which made scalar rows 23 high). */}
      <dd className="flex min-w-0 flex-1 flex-col items-start">{children}</dd>
    </div>
  );
}

/** React keys for a list whose items may repeat: the item's id, then `#2`, `#3` for repeats. */
function keyed<Item>(items: readonly Item[], id: (item: Item) => string): [string, Item][] {
  const seen = new Map<string, number>();
  return items.map((item) => {
    const itemId = id(item);
    const occurrence = (seen.get(itemId) ?? 0) + 1;
    seen.set(itemId, occurrence);
    return [occurrence === 1 ? itemId : `${itemId}#${occurrence}`, item];
  });
}

/** References that wrap with 12 between them. */
export function RefList({ keys, tone }: { keys: readonly EntityKey[]; tone?: 'forbid' }) {
  return (
    <span className="flex flex-wrap gap-x-3 gap-y-1">
      {keyed(keys, keyOf).map(([key, entityKey]) => (
        <Ref key={key} entityKey={entityKey} tone={tone} />
      ))}
    </span>
  );
}

/** What stands before references in a row, in a lane of its own: their kind, a step's number. */
export const BEFORE = 'w-[78px] shrink-0';

/** What is said of a reference: a use's purpose, a forbid's reason. Equal ids say the same. */
export interface RefNote {
  id: string;
  text: ReactNode;
}

/**
 * What a relation points at: each kind's name once, in a lane of its own, then its references.
 * References with the same note stand together, over it.
 */
export function References({
  keys,
  tone,
  notes,
}: {
  keys: readonly EntityKey[];
  tone?: 'forbid';
  /** By entity key. */
  notes?: ReadonlyMap<string, RefNote>;
}) {
  const kinds = Map.groupBy(keyed(keys, keyOf), ([, entityKey]) => entityKey.kind);
  const texts = new Map(notes?.values().map(({ id, text }) => [id, text]));
  return (
    <div className="flex w-full min-w-0 flex-col gap-1">
      {[...kinds].map(([kind, refs]) => (
        <div key={kind} className="flex min-w-0 items-baseline gap-x-2">
          <span
            className={clsx('t-label', BEFORE, tone === 'forbid' ? 'text-forbid' : layerText(kind))}
          >
            {kindLabel(kind, refs.length)}
          </span>
          <div className="flex min-w-0 flex-1 flex-col items-start gap-1.5">
            {[...Map.groupBy(refs, ([, entityKey]) => notes?.get(keyOf(entityKey))?.id ?? '')].map(
              ([note, noted]) => (
                <div key={note} className="flex min-w-0 max-w-full flex-col items-start gap-0.5">
                  <span className="flex max-w-full flex-wrap gap-x-3 gap-y-1">
                    {noted.map(([key, entityKey]) => (
                      <Ref key={key} entityKey={entityKey} tone={tone} />
                    ))}
                  </span>
                  {texts.get(note)}
                </div>
              ),
            )}
          </div>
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
 * Names and what is said of each, the names in the lane of what stands before references (`BEFORE`).
 * A longer name widens the lane for every row rather than breaking mid-word. Under 480 wide each
 * name sits over its text. For a `dl` in a `PAIRS` container; each pair is a `NAMED_ROW`.
 */
export const NAMED_ROWS =
  'flex flex-col gap-y-1.5 @min-[480px]:grid @min-[480px]:grid-cols-[minmax(78px,max-content)_1fr] @min-[480px]:gap-x-2';
export const NAMED_ROW = 'flex flex-col @min-[480px]:contents';

/**
 * `name -> text` records (errors, rejected), the name in t-mono. Takes the full width, because a size
 * container has no intrinsic width and would collapse in a shrink-to-fit parent (`Row`).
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
    <div className={clsx(PAIRS, 'w-full')}>
      <dl className={NAMED_ROWS}>
        {(Array.isArray(entries) ? entries : Object.entries(entries)).map(([name, text]) => (
          <div key={name} className={NAMED_ROW}>
            <dt className={clsx('t-mono', struck && 'text-secondary line-through')}>{name}</dt>
            <dd className="min-w-0">{text !== undefined && <Prose text={text} />}</dd>
          </div>
        ))}
      </dl>
    </div>
  );
}

/** Statements as a list with square markers in `tertiary`; one alone needs no marker. */
export function Statements({ items }: { items: readonly string[] }) {
  const [only] = items;
  if (only !== undefined && items.length === 1) {
    return <Prose text={only} />;
  }
  return (
    <ul className="flex list-[square] flex-col gap-1.5 pl-4 marker:text-tertiary">
      {keyed(items, String).map(([key, statement]) => (
        <li key={key} className="t-body">
          <Prose text={statement} />
        </li>
      ))}
    </ul>
  );
}
