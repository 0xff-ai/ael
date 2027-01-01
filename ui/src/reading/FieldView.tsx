// An entity's fields as labelled rows. The text, the card beside it and an entity opened in place all
// set their fields here, so a field has one name, one place in the order and one form.
import { useQuery } from '@tanstack/react-query';
import { clsx } from 'clsx';
import type { ReactNode } from 'react';
import { useRef } from 'react';
import { match } from 'ts-pattern';
import { historyQuery } from '../ael/api';
import type { EntityKey } from '../ael/keys';
import { keyOf } from '../ael/keys';
import { words } from '../ael/labels';
import type { ShowEntityDetail } from '../ael/schema';
import {
  bodyOf,
  forbidTarget,
  guaranteeAnswers,
  isExplained,
  triggerSource,
  usedTarget,
} from '../ael/schema';
import { ErrorMessage, isForbidRel, Mono, PAIRS, Prose, Ref, useScope } from '../atoms';
import { StateRail } from '../diagrams';
import { FieldValue } from '../document/FieldValue';
import { classifyFields } from '../document/fields';
import type { RefNote } from '../document/layout';
import {
  NAMED_ROW,
  NAMED_ROWS,
  NamedRows,
  PhaseList,
  References,
  Row,
  Rows,
  Statements,
} from '../document/layout';
import { Steps, Transitions } from '../document/SectionViews';
import { ProvenanceLedger } from '../review/ProvenanceLedger';
import { CodeTargets, VerifierTargets } from './CodeRows';
import type { Field } from './passage';
import { RAIL_FIELDS } from './passage';
import { useSeen } from './useSeen';

/** Text beside a reference: secondary, so the names lead. */
function NoteText({ text }: { text: string }) {
  return <Prose text={text} className="t-body text-secondary" />;
}

const noteOf = (text: string): RefNote => ({ id: text, text: <NoteText text={text} /> });

/** Why a component must not use another: the reason, and the decision that says so. */
function forbidNote({ reason, per }: { reason?: string; per?: EntityKey }): RefNote {
  return {
    id: [reason, per === undefined ? undefined : keyOf(per)].join('|'),
    text: (
      <span className="flex min-w-0 flex-col items-start gap-0.5">
        {reason !== undefined && <NoteText text={reason} />}
        {per !== undefined && (
          <span className="flex flex-wrap items-baseline gap-x-2">
            <span className="t-label">per</span>
            <Ref entityKey={per} />
          </span>
        )}
      </span>
    ),
  };
}

/**
 * What the spec says of each entity a relation points at, by key: why it is used, on what condition
 * it triggers, why it is forbidden and by which decision.
 */
function notesOf(detail: ShowEntityDetail, name: string): ReadonlyMap<string, RefNote> {
  return match([bodyOf(detail.entity.body), name] as const)
    .returnType<ReadonlyMap<string, RefNote>>()
    .with(
      [{ kind: 'component' }, 'uses'],
      ([{ spec }]) =>
        new Map(
          (spec.uses ?? []).flatMap((use) =>
            use.purpose === undefined ? [] : [[keyOf(usedTarget(use)), noteOf(use.purpose)]],
          ),
        ),
    )
    .with(
      [{ kind: 'component' }, 'forbids'],
      ([{ spec }]) =>
        new Map(
          (spec.forbids ?? [])
            .filter(isExplained)
            .map((forbid) => [keyOf(forbidTarget(forbid)), forbidNote(forbid)]),
        ),
    )
    .with([{ kind: 'flow' }, 'triggered_by'], ([{ spec }]) => {
      const triggers = Map.groupBy(spec.triggered_by ?? [], (trigger) =>
        keyOf(triggerSource(trigger)),
      );
      return new Map(
        [...triggers].flatMap(([key, some]) => {
          const conditions = some.flatMap(({ condition }) => condition ?? []);
          return conditions.length === 0 ? [] : [[key, noteOf(conditions.join('; '))]];
        }),
      );
    })
    .otherwise(() => new Map());
}

/** A field of the entity's body. A guarantee's answers and a tradeoff's sides take a row each. */
function BodyRows({ detail, field }: { detail: ShowEntityDetail; field: Field }) {
  const name = field.id.slice('body.'.length);
  const body = bodyOf(detail.entity.body);
  const row = (value: ReactNode) => (
    <Row label={field.label} field={field.id}>
      {value}
    </Row>
  );
  return match([body, name] as const)
    .with([{ kind: 'state' }, 'guarantees'], ([{ spec }]) =>
      guaranteeAnswers(spec.guarantees).map(([answered, text]) => (
        <Row key={answered} label={answered} field={field.id}>
          <Prose text={text} />
        </Row>
      )),
    )
    .with([{ kind: 'state' }, 'phases'], ([{ spec }]) =>
      row(<PhaseList phases={spec.phases ?? []} />),
    )
    .with([{ kind: 'state' }, 'transitions'], ([{ spec }]) =>
      row(<Transitions transitions={spec.transitions ?? []} />),
    )
    .with([{ kind: 'operation' }, 'pre'], ([{ spec }]) =>
      row(<Statements items={spec.pre ?? []} />),
    )
    .with([{ kind: 'operation' }, 'post'], ([{ spec }]) =>
      row(<Statements items={spec.post ?? []} />),
    )
    .with([{ kind: 'operation' }, 'errors'], ([{ spec }]) =>
      row(<NamedRows entries={spec.errors ?? {}} />),
    )
    .with([{ kind: 'decision' }, 'rejected_alternatives'], ([{ spec }]) =>
      row(<NamedRows entries={spec.rejected_alternatives ?? {}} struck />),
    )
    .with([{ kind: 'interface' }, 'compatibility'], ([{ spec }]) =>
      row(<Prose text={spec.compatibility ?? ''} />),
    )
    .with([{ kind: 'assumption' }, 'if_broken'], ([{ spec }]) =>
      row(<Prose text={spec.if_broken ?? ''} />),
    )
    .with([{ kind: 'flow' }, 'steps'], ([{ spec }]) => row(<Steps steps={spec.steps ?? []} />))
    .with([{ kind: 'tradeoff' }, 'sides'], ([{ spec }]) =>
      (['improves', 'degrades'] as const).map((direction) => {
        const sides = (spec.sides ?? []).filter((side) => side.direction === direction);
        return (
          sides.length > 0 && (
            <Row key={direction} label={direction} field={field.id}>
              <References
                keys={sides.map((side) => side.item)}
                notes={new Map(sides.map((side) => [keyOf(side.item), noteOf(side.explanation)]))}
              />
            </Row>
          )
        );
      }),
    )
    .otherwise(() => {
      const { spec } = body;
      const value: unknown = (spec as Readonly<Record<string, unknown>>)[name];
      return row(<FieldValue field={name} value={value} />);
    });
}

/** A relation: its label, then what it points at under each kind's name. */
function RelationRow({ detail, field }: { detail: ShowEntityDetail; field: Field }) {
  const { group } = field;
  if (group === undefined) {
    return null;
  }
  const tone = isForbidRel(group.rel) ? 'forbid' : undefined;
  return (
    <Row label={field.label} field={field.id} tone={tone}>
      <References
        keys={group.refs}
        tone={tone}
        notes={group.dir === 'out' ? notesOf(detail, group.rel) : undefined}
      />
    </Row>
  );
}

/** The fields a pack adds to the entity, under its subtype's name. */
function ExtensionFields({ detail }: { detail: ShowEntityDetail }) {
  return (
    <div className={clsx(PAIRS, 'w-full')}>
      <dl className={NAMED_ROWS}>
        {classifyFields(detail.entity).extra.map((row) => (
          <div key={row.field} className={NAMED_ROW}>
            <dt className="t-label text-secondary">{words(row.field)}</dt>
            <dd className="min-w-0">
              <FieldValue field={row.field} value={row.value} />
            </dd>
          </div>
        ))}
      </dl>
    </div>
  );
}

/**
 * The changes to the entity in the repository's log, read once the row is on screen: each is a walk
 * of the log. Where the entity is declared stands in for them until then.
 */
function History({ detail: { entity } }: { detail: ShowEntityDetail }) {
  const { ws } = useScope();
  const ref = useRef<HTMLDivElement>(null);
  const seen = useSeen(ref);
  const { data, error } = useQuery({ ...historyQuery(ws, keyOf(entity.key)), enabled: seen });
  const { loc } = entity;
  let changes: ReactNode;
  if (data !== undefined) {
    changes = <ProvenanceLedger git={data.git} id={entity.key.id} />;
  } else if (error === null) {
    changes = (
      <span className="flex min-h-9 items-center pointer-coarse:min-h-11">
        {loc !== undefined && (
          <span className="t-mono text-secondary">{`${loc.file}:${loc.line}`}</span>
        )}
      </span>
    );
  } else {
    changes = (
      <div className="flex flex-col gap-1 pt-2">
        <p className="t-note">Could not read the history.</p>
        <ErrorMessage error={error} />
      </div>
    );
  }
  return (
    <div
      ref={ref}
      className={clsx(
        'min-w-0 max-w-full',
        // The folded line is a control, taller than a row's: level with the label all the same.
        data?.git.status !== 'unavailable' && '-mt-2 pointer-coarse:-mt-3',
      )}
    >
      {changes}
    </div>
  );
}

/** One field of `detail` as its row. */
function FieldRow({ detail, field }: { detail: ShowEntityDetail; field: Field }) {
  const { entity, impl_binding: impl, security_binding: trust } = detail;
  const { id, label } = field;
  const row = (value: ReactNode) => (
    <Row label={label} field={id}>
      {value}
    </Row>
  );
  switch (id) {
    case 'description':
    case 'rationale':
      return row(<Prose text={entity[id] ?? ''} />);
    case 'extra':
      return row(<ExtensionFields detail={detail} />);
    case 'code':
      return row(<CodeTargets detail={detail} source={false} />);
    case 'verifiers':
      return row(<VerifierTargets detail={detail} />);
    case 'gaps':
      return row(<Statements items={(impl?.gaps ?? []).map((gap) => gap.reason)} />);
    case 'trust.privilege':
      return row(<Mono>{trust?.privilege}</Mono>);
    case 'trust.integrity':
      return row(<Mono>{trust?.integrity}</Mono>);
    case 'trust.confidentiality':
      return row(<Mono>{trust?.confidentiality}</Mono>);
    case 'history':
      return row(<History detail={detail} />);
    default:
      return SHAPED.has(id) || field.group === undefined ? (
        <BodyRows detail={detail} field={field} />
      ) : (
        <RelationRow detail={detail} field={field} />
      );
  }
}

/** Relations whose field says more than what they point at: an order, a direction, a condition. */
const SHAPED: ReadonlySet<string> = new Set(['body.steps', 'body.sides', 'body.transitions']);

/** A state's lifecycle drawn, then what its phases mean, for the ones that say it. */
function Rail({ detail }: { detail: ShowEntityDetail }) {
  const body = bodyOf(detail.entity.body);
  const phases = body.kind === 'state' ? (body.spec.phases ?? []) : [];
  const described = phases.filter((phase) => phase.statement !== undefined);
  return (
    <div className="flex flex-col gap-2 pt-1">
      <StateRail state={detail} header={false} />
      {described.length > 0 && (
        <Rows>
          <Row label="phases" field="body.phases">
            <PhaseList phases={described} />
          </Row>
        </Rows>
      )}
    </div>
  );
}

/**
 * `fields` of `detail` as rows. With `rail`, a state's phases and transitions are drawn as a rail
 * where the column is about as wide as one (640).
 */
export function FieldRows({
  detail,
  fields,
  rail = false,
}: {
  detail: ShowEntityDetail;
  fields: readonly Field[];
  rail?: boolean;
}) {
  const drawn = rail ? fields.filter(({ id }) => RAIL_FIELDS.has(id)) : [];
  const rows = (some: readonly Field[]) =>
    some.length > 0 && (
      <Rows>
        {some.map((field) => (
          <FieldRow key={field.id} detail={detail} field={field} />
        ))}
      </Rows>
    );
  const [first] = drawn;
  // The rail needs stations: transitions alone stay a row.
  if (first?.id !== 'body.phases') {
    return rows(fields);
  }
  const at = fields.indexOf(first);
  return (
    <>
      {rows(fields.slice(0, at))}
      <div className="@container min-w-0">
        <div className="@max-[599px]:hidden">
          <Rail detail={detail} />
        </div>
        <div className="@min-[600px]:hidden">{rows(drawn)}</div>
      </div>
      {rows(fields.slice(at).filter((field) => !drawn.includes(field)))}
    </>
  );
}
