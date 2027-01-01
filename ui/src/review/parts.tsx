// Layout pieces shared by the review components: the 96px label lane, sections, the meter bar,
// rejected alternatives, rows of refs.
import type { ReactNode } from 'react';
import { keyOf } from '../ael/keys';
import type { EntityRef } from '../ael/schema';
import { Prose, Ref } from '../atoms';

/**
 * A row on the 96px label lane: section label left, content right. An absent label leaves the
 * lane empty. Labels never wrap: the content is exactly the width right of the lane, so a
 * label wider than 96 pushes it onto the next line, where `ml-auto` keeps it indented 96.
 * Under 480 of width the label stacks over full-width content instead.
 */
export function Lane({ label, children }: { label?: string; children: ReactNode }) {
  return (
    <div className="@container">
      <div className="flex flex-wrap">
        {label !== undefined && (
          <span className="t-section w-full pt-0.5 pr-2 whitespace-nowrap @min-[480px]:w-auto @min-[480px]:min-w-24">
            {label}
          </span>
        )}
        <div className="flex w-full min-w-0 flex-col gap-1.5 @min-[480px]:ml-auto @min-[480px]:w-[calc(100%-96px)]">
          {children}
        </div>
      </div>
    </div>
  );
}

/** A section: its label, 6px, then content. */
export function Section({ label, children }: { label: string; children: ReactNode }) {
  return (
    <section data-section={label} className="flex flex-col gap-1.5">
      <h3 className="t-section">{label}</h3>
      {children}
    </section>
  );
}

/**
 * A short meter up to 240 wide: the filled share in secondary over a hairline track. No colour
 * by value. Decorative: the figure it draws is always printed beside it.
 */
export function MeterBar({ fraction }: { fraction: number }) {
  return (
    <div aria-hidden className="relative h-[3px] w-full max-w-[240px]">
      <div className="absolute inset-x-0 top-px h-px bg-resting" />
      <div
        className="absolute inset-y-0 left-0 bg-secondary"
        style={{ width: `${fraction * 100}%` }}
      />
    </div>
  );
}

/** Rejected alternatives: the name struck in mono, the engine's reason beside it. */
export function RejectedList({ rejected }: { rejected: Record<string, string> }) {
  return (
    <ul className="flex flex-col gap-1.5">
      {Object.entries(rejected).map(([name, reason]) => (
        <li key={name} className="flex flex-col">
          <span className="t-mono text-secondary line-through">{name}</span>
          <Prose text={reason} />
        </li>
      ))}
    </ul>
  );
}

/** Refs in a wrapping row, 12px apart. */
export function Refs({ keys }: { keys: EntityRef[] }) {
  return (
    <span className="flex flex-wrap gap-x-3 gap-y-1">
      {keys.map((entityKey) => (
        <Ref key={keyOf(entityKey)} entityKey={entityKey} />
      ))}
    </span>
  );
}
