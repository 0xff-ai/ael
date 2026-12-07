// The sheet's per-kind sections. Each renders exactly the fields its entry in `sections` owns.
// Flow, state and tradeoff are the typeset fallbacks for the flow line, state rail and
// tradeoff beam in `diagrams/`; the app swaps those in through `SectionsProvider`.

import { keyOf } from '../ael/keys';
import {
  bodyOf,
  type FlowStep,
  type ShowEntityDetail,
  stepMeta,
  type TradeoffSide,
} from '../ael/schema';
import { Gate, Note, Ref } from '../atoms';
import { fieldLabel } from './fields';
import { EffectStamps, Group, MonoList, NamedRows, RefList, Row, Rows, Statements } from './layout';

/** An operation's contract and, under it, its effects and gates. */
export function OperationSection({ detail }: { detail: ShowEntityDetail }) {
  const body = bodyOf(detail.entity.body);
  if (body.kind !== 'operation') return null;
  const { effects, when } = body.spec;
  const hasEffects = (effects?.has?.length ?? 0) + (effects?.forbids?.length ?? 0) > 0;
  return (
    <>
      <OperationContract detail={detail} />
      {effects !== undefined && hasEffects && (
        <Group label="effects">
          <EffectStamps effects={effects} />
        </Group>
      )}
      {when !== undefined && when.length > 0 && (
        // Each Gate reads `when <config> <values>`, so the gates need no caps label of their own.
        <div className={`flex flex-col gap-1.5 ${hasEffects ? 'pt-1.5' : 'pt-6'}`}>
          {when.map((g) => (
            <Gate key={g.config.id} gate={g} />
          ))}
        </div>
      )}
    </>
  );
}

/** Preconditions, postconditions and errors: what the operation promises. */
export function OperationContract({ detail }: { detail: ShowEntityDetail }) {
  const body = bodyOf(detail.entity.body);
  if (body.kind !== 'operation') return null;
  const { pre, post, errors } = body.spec;
  return (
    <>
      {pre !== undefined && pre.length > 0 && (
        <Group label="preconditions">
          <Statements items={pre} />
        </Group>
      )}
      {post !== undefined && post.length > 0 && (
        <Group label="postconditions">
          <Statements items={post} />
        </Group>
      )}
      {errors !== undefined && Object.keys(errors).length > 0 && (
        <Group label="errors">
          <NamedRows entries={errors} />
        </Group>
      )}
    </>
  );
}

/** Two-digit step numbers. */
const stepNumber = (i: number): string => String(i + 1).padStart(2, '0');

function Step({ step: raw, n }: { step: FlowStep; n: string }) {
  const step = stepMeta(raw);
  return (
    <li className="flex flex-col gap-0.5">
      <div className="flex items-start gap-3">
        <span className="t-mono-s w-6 shrink-0 pt-0.5">{n}</span>
        <span className="min-w-0 flex-1">
          {typeof step.target === 'string' ? (
            <span className="t-body">{step.target}</span>
          ) : (
            <Ref entityKey={step.target} />
          )}
        </span>
      </div>
      {step.action !== undefined && (
        <div className="pl-9">
          <Note>{step.action}</Note>
        </div>
      )}
      {step.on_error !== undefined && (
        <div className="flex items-baseline gap-2 pl-9">
          <span className="t-caps">on error</span>
          <Ref entityKey={step.on_error} />
        </div>
      )}
    </li>
  );
}

export function FlowSection({ detail }: { detail: ShowEntityDetail }) {
  const body = bodyOf(detail.entity.body);
  if (body.kind !== 'flow') return null;
  const { trigger, watches, recovers, steps } = body.spec;
  const hasHead =
    trigger !== undefined || (watches?.length ?? 0) > 0 || (recovers?.length ?? 0) > 0;
  return (
    <>
      {hasHead && (
        // Continues the field table above it (`mode` is always there), so only the row gap.
        <div className="pt-1.5">
          <Rows>
            {trigger !== undefined && (
              <Row label="trigger">
                {typeof trigger === 'string' ? (
                  <span className="t-body">{trigger}</span>
                ) : (
                  <Ref entityKey={trigger} />
                )}
              </Row>
            )}
            {watches !== undefined && watches.length > 0 && (
              <Row label="watches">
                <RefList keys={watches} />
              </Row>
            )}
            {recovers !== undefined && recovers.length > 0 && (
              <Row label="recovers">
                <RefList keys={recovers} />
              </Row>
            )}
          </Rows>
        </div>
      )}
      {steps !== undefined && steps.length > 0 && (
        <Group label="steps">
          <ol className="flex flex-col gap-1.5">
            {steps.map((step, i) => (
              // biome-ignore lint/suspicious/noArrayIndexKey: steps are a sequence; position is identity
              <Step key={i} step={step} n={stepNumber(i)} />
            ))}
          </ol>
        </Group>
      )}
    </>
  );
}

export function StateSection({ detail }: { detail: ShowEntityDetail }) {
  const body = bodyOf(detail.entity.body);
  if (body.kind !== 'state') return null;
  const { phases, transitions } = body.spec;
  return (
    <>
      {phases !== undefined && phases.length > 0 && (
        <Group label="phases">
          <MonoList items={phases} />
        </Group>
      )}
      {transitions !== undefined && transitions.length > 0 && (
        <Group label="transitions">
          <table className="w-full border-collapse text-left">
            <thead>
              <tr>
                {['from', 'to', 'via', 'condition'].map((h) => (
                  <th key={h} scope="col" className="t-label pr-3 pb-1.5 font-normal">
                    {h}
                  </th>
                ))}
              </tr>
            </thead>
            <tbody>
              {transitions.map((t) => (
                <tr key={`${t.from}>${t.to}:${t.via.map((v) => v.id).join()}`}>
                  <td className="t-mono w-[120px] pr-3 pb-1.5 align-top">{t.from}</td>
                  <td className="t-mono w-[120px] pr-3 pb-1.5 align-top">{t.to}</td>
                  <td className="pr-3 pb-1.5 align-top">
                    <RefList keys={t.via} />
                  </td>
                  <td className="t-note pb-1.5 align-top">{t.condition}</td>
                </tr>
              ))}
            </tbody>
          </table>
        </Group>
      )}
    </>
  );
}

export function DecisionSection({ detail }: { detail: ShowEntityDetail }) {
  const body = bodyOf(detail.entity.body);
  if (body.kind !== 'decision') return null;
  const { rejected_alternatives, assumes } = body.spec;
  return (
    <>
      {rejected_alternatives !== undefined && Object.keys(rejected_alternatives).length > 0 && (
        <Group label="rejected alternatives">
          <NamedRows entries={rejected_alternatives} struck />
        </Group>
      )}
      {assumes !== undefined && assumes.length > 0 && (
        <Group label="assumes">
          <RefList keys={assumes} />
        </Group>
      )}
    </>
  );
}

function Side({ side }: { side: TradeoffSide }) {
  return (
    <li className="flex flex-col gap-0.5">
      <Ref entityKey={side.item} />
      <p className="t-body">{side.explanation}</p>
      {side.measures !== undefined && side.measures.length > 0 && (
        <span className="flex flex-wrap items-baseline gap-x-3">
          <Note>measured by</Note>
          <RefList keys={side.measures} />
        </span>
      )}
    </li>
  );
}

export function TradeoffSection({ detail }: { detail: ShowEntityDetail }) {
  const body = bodyOf(detail.entity.body);
  if (body.kind !== 'tradeoff') return null;
  const { via, sides } = body.spec;
  const columns = (['improves', 'degrades'] as const).map((direction) => ({
    direction,
    sides: (sides ?? []).filter((s) => s.direction === direction),
  }));
  return (
    <>
      {via !== undefined && via.length > 0 && (
        <Group label="via">
          <RefList keys={via} />
        </Group>
      )}
      {(sides?.length ?? 0) > 0 && (
        <div className="grid grid-cols-2 gap-x-6">
          {columns.map((c) => (
            <Group key={c.direction} label={c.direction}>
              <ul className="flex flex-col gap-3">
                {c.sides.map((s) => (
                  <Side key={keyOf(s.item)} side={s} />
                ))}
              </ul>
            </Group>
          ))}
        </div>
      )}
    </>
  );
}

export function ConfigSection({ detail }: { detail: ShowEntityDetail }) {
  const body = bodyOf(detail.entity.body);
  if (body.kind !== 'config') return null;
  const { values = [], default: fallback } = body.spec;
  const listed =
    fallback === undefined || values.includes(fallback) ? values : [...values, fallback];
  return (
    <Group label={fieldLabel('values')}>
      <span className="flex flex-wrap gap-x-3">
        {listed.map((v) => (
          <span key={v} className="inline-flex items-baseline gap-1.5">
            <span className="t-mono">{v}</span>
            {v === fallback && <Note>default</Note>}
          </span>
        ))}
      </span>
    </Group>
  );
}
