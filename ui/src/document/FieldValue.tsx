// Renders one field-table value. Fields with their own form are looked up by name; every other
// value is rendered by its shape, which is what lets extension fields (`entity.extra`, arbitrary
// KCL data) use the same table. Values are parsed, never cast.
import type { ReactNode } from 'react';
import { z } from 'zod';
import {
  Bound,
  ComponentForbid,
  ComponentUse,
  ConfigGate,
  EffectSpec,
  EntityKindSchema,
  forbidTarget,
  useTarget,
} from '../ael/schema';
import { BoundExpr, Prose, Ref } from '../atoms';
import { EffectStamps, MonoList, NamedRows, RefList } from './layout';

/** A reference anywhere in engine data; extension values may carry extra keys (`subtype`). */
export const RefValue = z.object({ kind: EntityKindSchema, id: z.string() });
export const Scalar = z.union([z.string(), z.number(), z.boolean()]);

const BY_FIELD: Record<string, (value: unknown) => ReactNode | undefined> = {
  uses: (value) => {
    const uses = z.array(ComponentUse).safeParse(value);
    if (!uses.success) return undefined;
    if (uses.data.every((u) => !('target' in u))) {
      return <RefList keys={uses.data.map(useTarget)} />;
    }
    return (
      <span className="flex flex-col gap-1.5">
        {uses.data.map((u) => {
          const target = useTarget(u);
          if (!('target' in u)) return <Ref key={target.id} entityKey={target} />;
          return (
            <span key={target.id} className="flex flex-col gap-0.5">
              <Ref entityKey={target} />
              {u.purpose !== undefined && <Prose text={u.purpose} className="t-note" />}
              {u.via !== undefined && u.via.length > 0 && (
                <span className="flex flex-wrap items-baseline gap-x-2">
                  <span className="t-label">via</span>
                  <RefList keys={u.via} />
                </span>
              )}
              {u.parts !== undefined && u.parts.length > 0 && (
                <span className="flex flex-wrap items-baseline gap-x-2">
                  <span className="t-label">parts</span>
                  <RefList keys={u.parts} />
                </span>
              )}
            </span>
          );
        })}
      </span>
    );
  },
  forbids: (value) => {
    const forbids = z.array(ComponentForbid).safeParse(value);
    if (!forbids.success) return undefined;
    if (forbids.data.every((f) => !('target' in f))) {
      return <RefList keys={forbids.data.map(forbidTarget)} tone="forbid" />;
    }
    return (
      <span className="flex flex-col gap-1.5">
        {forbids.data.map((f) => {
          const target = forbidTarget(f);
          if (!('target' in f)) return <Ref key={target.id} entityKey={target} tone="forbid" />;
          return (
            <span key={target.id} className="flex flex-col gap-0.5">
              <Ref entityKey={target} tone="forbid" />
              {f.allow_explicit_type_only_imports && (
                <span className="t-note">Allows explicit type-only imports/exports.</span>
              )}
              {f.reason !== undefined && <Prose text={f.reason} className="t-note" />}
              {f.per !== undefined && f.per.length > 0 && (
                <span className="flex flex-wrap items-baseline gap-x-2">
                  <span className="t-label">per</span>
                  <RefList keys={f.per} />
                </span>
              )}
            </span>
          );
        })}
      </span>
    );
  },
  when: (value) => {
    const gates = z.array(ConfigGate).safeParse(value);
    if (!gates.success) return undefined;
    // The row's label already says `when`, so each gate is its config and values.
    return (
      <span className="flex flex-col gap-0.5">
        {gates.data.map((g) => (
          <span key={g.config.id} className="flex h-5 items-center gap-1.5">
            <Ref entityKey={g.config} />
            <span className="inline-flex flex-wrap gap-x-1.5">
              {g.any_of.map((v) => (
                <span key={v} className="t-mono-s">
                  {v}
                </span>
              ))}
            </span>
          </span>
        ))}
      </span>
    );
  },
  bounds: (value) => {
    const bounds = z.array(Bound).safeParse(value);
    if (!bounds.success) return undefined;
    return (
      <span className="flex flex-col gap-1.5">
        {bounds.data.map((b) => (
          <BoundExpr key={`${b.measure.id}${b.op}${b.limit}`} bound={b} />
        ))}
      </span>
    );
  },
  effects: (value) => {
    const effects = EffectSpec.safeParse(value);
    return effects.success ? <EffectStamps effects={effects.data} /> : undefined;
  },
};

function byShape(value: unknown): ReactNode {
  const scalar = Scalar.safeParse(value);
  if (scalar.success) return <span className="t-mono">{String(scalar.data)}</span>;
  const one = RefValue.safeParse(value);
  if (one.success) return <Ref entityKey={one.data} />;
  const refs = z.array(RefValue).safeParse(value);
  if (refs.success) return <RefList keys={refs.data} />;
  const scalars = z.array(Scalar).safeParse(value);
  if (scalars.success) return <MonoList items={scalars.data.map(String)} />;
  const record = z.record(z.string(), z.string()).safeParse(value);
  if (record.success) return <NamedRows entries={record.data} />;
  return <span className="t-mono break-all">{JSON.stringify(value)}</span>;
}

export function FieldValue({ field, value }: { field: string; value: unknown }) {
  return BY_FIELD[field]?.(value) ?? byShape(value);
}
