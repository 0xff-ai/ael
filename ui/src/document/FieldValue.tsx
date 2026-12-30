// Renders one field-table value. Fields with their own form are looked up by name; every other
// value is rendered by its shape, which is what lets extension fields (`entity.extra`, arbitrary
// KCL data) use the same table. Values are parsed, never cast.
import type { ReactNode } from 'react';
import { z } from 'zod';
import { keyOf } from '../ael/keys';
import {
  ComponentForbid,
  ComponentUse,
  EntityKindSchema,
  FlowTrigger,
  forbidTarget,
  guaranteeAnswers,
  isExplained,
  Phase,
  StateGuarantees,
  triggerSource,
  usedTarget,
} from '../ael/schema';
import { Prose, Ref } from '../atoms';
import { MonoList, NamedRows, PhaseList, RefList } from './layout';

/** A reference anywhere in engine data; extension values may carry extra keys (`subtype`). */
export const RefValue = z.object({ kind: EntityKindSchema, id: z.string() });
export const Scalar = z.union([z.string(), z.number(), z.boolean()]);

const BY_FIELD: Record<string, (value: unknown) => ReactNode | undefined> = {
  uses: (value) => {
    const uses = z.array(ComponentUse).safeParse(value);
    if (!uses.success) {
      return undefined;
    }
    if (uses.data.every((u) => u.purpose === undefined)) {
      return <RefList keys={uses.data.map(usedTarget)} />;
    }
    return (
      <span className="flex flex-col gap-1.5">
        {uses.data.map((componentUse) => {
          const target = usedTarget(componentUse);
          return (
            <span key={keyOf(target)} className="flex flex-col gap-0.5">
              <Ref entityKey={target} />
              {componentUse.purpose !== undefined && (
                <Prose text={componentUse.purpose} className="t-note" />
              )}
            </span>
          );
        })}
      </span>
    );
  },
  triggered_by: (value) => {
    const triggers = z.array(FlowTrigger).safeParse(value);
    if (!triggers.success) {
      return undefined;
    }
    return (
      <span className="flex flex-col gap-1.5">
        {triggers.data.map((trigger, i) => (
          // biome-ignore lint/suspicious/noArrayIndexKey: one source can appear with two conditions
          <span key={i} className="flex flex-col gap-0.5">
            <Ref entityKey={triggerSource(trigger)} />
            {trigger.condition !== undefined && (
              <Prose text={trigger.condition} className="t-note" />
            )}
          </span>
        ))}
      </span>
    );
  },
  forbids: (value) => {
    const forbids = z.array(ComponentForbid).safeParse(value);
    if (!forbids.success) {
      return undefined;
    }
    if (!forbids.data.some(isExplained)) {
      return <RefList keys={forbids.data.map(forbidTarget)} tone="forbid" />;
    }
    return (
      <span className="flex flex-col gap-1.5">
        {forbids.data.map((componentForbid) => {
          const target = forbidTarget(componentForbid);
          return (
            <span key={target.id} className="flex flex-col gap-0.5">
              <Ref entityKey={target} tone="forbid" />
              {componentForbid.reason !== undefined && (
                <Prose text={componentForbid.reason} className="t-note" />
              )}
              {componentForbid.per !== undefined && (
                <span className="flex flex-wrap items-baseline gap-x-2">
                  <span className="t-label">per</span>
                  <Ref entityKey={componentForbid.per} />
                </span>
              )}
            </span>
          );
        })}
      </span>
    );
  },
  guarantees: (value) => {
    const guarantees = StateGuarantees.safeParse(value);
    if (!guarantees.success) {
      return undefined;
    }
    return <NamedRows entries={Object.fromEntries(guaranteeAnswers(guarantees.data))} />;
  },
  phases: (value) => {
    const phases = z.array(Phase).safeParse(value);
    return phases.success ? <PhaseList phases={phases.data} /> : undefined;
  },
};

function byShape(value: unknown): ReactNode {
  const scalar = Scalar.safeParse(value);
  if (scalar.success) {
    return <span className="t-mono">{String(scalar.data)}</span>;
  }
  const one = RefValue.safeParse(value);
  if (one.success) {
    return <Ref entityKey={one.data} />;
  }
  const refs = z.array(RefValue).safeParse(value);
  if (refs.success) {
    return <RefList keys={refs.data} />;
  }
  const scalars = z.array(Scalar).safeParse(value);
  if (scalars.success) {
    return <MonoList items={scalars.data.map(String)} />;
  }
  const record = z.record(z.string(), z.string()).safeParse(value);
  if (record.success) {
    return <NamedRows entries={record.data} />;
  }
  return <span className="t-mono break-all">{JSON.stringify(value)}</span>;
}

export function FieldValue({ field, value }: { field: string; value: unknown }) {
  return BY_FIELD[field]?.(value) ?? byShape(value);
}
