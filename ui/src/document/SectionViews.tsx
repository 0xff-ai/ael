// The sheet's per-kind sections. Each renders exactly the fields its entry in `sections` owns.
// Flow, state and tradeoff are the typeset fallbacks for the flow line, state rail and
// tradeoff beam in `diagrams/`; the app swaps those in through `SectionsProvider`.

import { clsx } from 'clsx';
import { keyOf } from '../ael/keys';
import { fieldLabel, sentenceCase } from '../ael/labels';
import type { FlowStep, ShowEntityDetail, TradeoffSide, Transition } from '../ael/schema';
import { bodyOf } from '../ael/schema';
import { Prose, Ref } from '../atoms';
import { FieldValue } from './FieldValue';
import { BEFORE, Group, NamedRows, PhaseList, RefList, Row, Rows, Statements } from './layout';

/** Preconditions, postconditions and errors: what the operation promises. */
export function OperationContract({ detail }: { detail: ShowEntityDetail }) {
  const body = bodyOf(detail.entity.body);
  if (body.kind !== 'operation') {
    return null;
  }
  const { pre, post, errors } = body.spec;
  return (
    <>
      {pre !== undefined && pre.length > 0 && (
        <Group label={fieldLabel('pre')}>
          <Statements items={pre} />
        </Group>
      )}
      {post !== undefined && post.length > 0 && (
        <Group label={fieldLabel('post')}>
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

/** A step's number, then the operation it runs over what it says, or its words alone. */
function Step({ step, label }: { step: FlowStep; label: string }) {
  const { run, action, on_error } = step;
  return (
    <li className="flex items-baseline gap-x-2">
      <span className={clsx('t-mono-s', BEFORE)}>{label}</span>
      <div className="flex min-w-0 flex-1 flex-col items-start gap-0.5">
        {run !== undefined && <Ref entityKey={run} />}
        {action !== undefined && (
          <Prose text={action} className={clsx('t-body', run !== undefined && 'text-secondary')} />
        )}
        {on_error !== undefined && (
          <span className="flex flex-wrap items-baseline gap-x-2">
            <span className="t-label">on error</span>
            <Ref entityKey={on_error} />
          </span>
        )}
      </div>
    </li>
  );
}

/** A flow's steps in order, each after its number. */
function Steps({ steps }: { steps: readonly FlowStep[] }) {
  return (
    <ol className="flex w-full min-w-0 flex-col gap-1">
      {steps.map((step, i) => (
        // biome-ignore lint/suspicious/noArrayIndexKey: steps are a sequence; position is identity
        <Step key={i} step={step} label={stepNumber(i)} />
      ))}
    </ol>
  );
}

export function FlowSection({ detail }: { detail: ShowEntityDetail }) {
  const body = bodyOf(detail.entity.body);
  if (body.kind !== 'flow') {
    return null;
  }
  const { triggered_by: triggers = [], recovers = [], steps, satisfies, preserves } = body.spec;
  const hasTableAbove = (satisfies?.length ?? 0) > 0 || (preserves?.length ?? 0) > 0;
  return (
    <>
      {(triggers.length > 0 || recovers.length > 0) && (
        // Continues the field table above it when present, so only the row gap.
        <div className={hasTableAbove ? 'pt-1.5' : 'pt-6'}>
          <Rows>
            {triggers.length > 0 && (
              <Row label="triggered by">
                <FieldValue field="triggered_by" value={triggers} />
              </Row>
            )}
            {recovers.length > 0 && (
              <Row label="recovers">
                <RefList keys={recovers} />
              </Row>
            )}
          </Rows>
        </div>
      )}
      {steps !== undefined && steps.length > 0 && (
        <Group label="steps">
          <Steps steps={steps} />
        </Group>
      )}
    </>
  );
}

/** What the phases mean, for the ones that say it. The state rail draws only their names. */
export function PhaseStatements({ detail }: { detail: ShowEntityDetail }) {
  const body = bodyOf(detail.entity.body);
  if (body.kind !== 'state') {
    return null;
  }
  const described = (body.spec.phases ?? []).filter((p) => p.statement !== undefined);
  if (described.length === 0) {
    return null;
  }
  return (
    <div className="pt-4">
      <PhaseList phases={described} />
    </div>
  );
}

/** A state's transitions: from, to, the operations that drive each, and its condition. */
function Transitions({ transitions }: { transitions: readonly Transition[] }) {
  return (
    <table className="w-full border-collapse text-left">
      <thead>
        <tr>
          {['from', 'to', 'via', 'condition'].map((heading) => (
            <th key={heading} scope="col" className="t-label pr-3 pb-1.5 font-normal">
              {sentenceCase(heading)}
            </th>
          ))}
        </tr>
      </thead>
      <tbody>
        {transitions.map((transition) => (
          <tr
            key={`${transition.from.name}>${transition.to.name}:${transition.via.map((v) => v.id).join()}`}
          >
            <td className="t-mono w-[120px] pr-3 pb-1.5 align-top">{transition.from.name}</td>
            <td className="t-mono w-[120px] pr-3 pb-1.5 align-top">{transition.to.name}</td>
            <td className="pr-3 pb-1.5 align-top">
              <RefList keys={transition.via} />
            </td>
            <td className="t-body pb-1.5 align-top text-secondary">{transition.condition}</td>
          </tr>
        ))}
      </tbody>
    </table>
  );
}

export function StateSection({ detail }: { detail: ShowEntityDetail }) {
  const body = bodyOf(detail.entity.body);
  if (body.kind !== 'state') {
    return null;
  }
  const { phases, transitions } = body.spec;
  return (
    <>
      {phases !== undefined && phases.length > 0 && (
        <Group label="phases">
          <PhaseList phases={phases} />
        </Group>
      )}
      {transitions !== undefined && transitions.length > 0 && (
        <Group label="transitions">
          <Transitions transitions={transitions} />
        </Group>
      )}
    </>
  );
}

export function DecisionSection({ detail }: { detail: ShowEntityDetail }) {
  const body = bodyOf(detail.entity.body);
  if (body.kind !== 'decision') {
    return null;
  }
  const { rejected_alternatives, assumes } = body.spec;
  return (
    <>
      {rejected_alternatives !== undefined && Object.keys(rejected_alternatives).length > 0 && (
        <Group label={fieldLabel('rejected_alternatives')}>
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
    </li>
  );
}

export function TradeoffSection({ detail }: { detail: ShowEntityDetail }) {
  const body = bodyOf(detail.entity.body);
  if (body.kind !== 'tradeoff') {
    return null;
  }
  const { through, sides } = body.spec;
  const columns = (['improves', 'degrades'] as const).map((direction) => ({
    direction,
    sides: (sides ?? []).filter((s) => s.direction === direction),
  }));
  return (
    <>
      {through !== undefined && through.length > 0 && (
        <Group label="through">
          <RefList keys={through} />
        </Group>
      )}
      {(sides?.length ?? 0) > 0 && (
        <div className="grid grid-cols-2 gap-x-6">
          {columns.map((column) => (
            <Group key={column.direction} label={column.direction}>
              <ul className="flex flex-col gap-3">
                {column.sides.map((side) => (
                  <Side key={keyOf(side.item)} side={side} />
                ))}
              </ul>
            </Group>
          ))}
        </div>
      )}
    </>
  );
}
