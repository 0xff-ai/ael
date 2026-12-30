// Fields use run-in labels and references read as prose. Parse open values at the boundary.
import { useQuery } from '@tanstack/react-query';
import { clsx } from 'clsx';
import type { ReactNode } from 'react';
import { Fragment } from 'react';
import { match, P } from 'ts-pattern';
import { z } from 'zod';
import { historyQuery } from '../ael/api';
import type { EntityKey } from '../ael/keys';
import { keyOf } from '../ael/keys';
import type { HistoryReport, ShowEntityDetail } from '../ael/schema';
import {
  bodyOf,
  ComponentForbid,
  ComponentUse,
  forbidTarget,
  guaranteeAnswers,
  isExplained,
  Regime,
  StateGuarantees,
  usedTarget,
} from '../ael/schema';
import {
  Anchor,
  ErrorMessage,
  ForbidIcon,
  HoldsIn,
  isForbidRel,
  Mono,
  Note,
  Prose,
  Ref,
  useScope,
} from '../atoms';
import { BlastRadius, FlowLine, StateRail, TradeoffBeam } from '../diagrams';
import { FieldValue, RefValue, Scalar } from '../document/FieldValue';
import { classifyFields, fieldLabel } from '../document/fields';
import { useCodeAnchors } from '../document/Margin';
import type { CodeAnchor } from '../document/references';
import { refText } from '../document/references';
import { PhaseStatements } from '../document/SectionViews';
import { ProvenanceLedger } from '../review/ProvenanceLedger';
import type { FieldId } from './passage';
import { bodyLabel, fieldOfGroup } from './passage';
import { activeVerb, relationGroups } from './relations';

const Refs = z.array(RefValue);
const Strings = z.array(z.string());
const Named = z.record(z.string(), z.string());

/** Fields that are one short value: they read as facts, several to a line. */
export function isFact(detail: ShowEntityDetail, field: FieldId): boolean {
  if (!field.startsWith('body.') || field === 'body.holds_in') {
    return false;
  }
  const value = bodyValue(detail, field.slice(5));
  if (!Scalar.safeParse(value).success) {
    return false;
  }
  return !classifyFields(detail.entity).prose.some((p) => p.field === field.slice(5));
}

function bodyValue(detail: ShowEntityDetail, name: string): unknown {
  const { spec } = bodyOf(detail.entity.body);
  const body: Readonly<Record<string, unknown>> = spec;
  return body[name];
}

const cap = (label: string): string => label.charAt(0).toUpperCase() + label.slice(1);

/** "A, B and C" as references. */
function RefRun({ keys, tone }: { keys: readonly EntityKey[]; tone?: 'forbid' }) {
  return (
    <>
      {keys.map((entityKey, i) => (
        <Fragment key={keyOf(entityKey)}>
          {i > 0 && (i === keys.length - 1 ? ' and ' : ', ')}
          <Ref entityKey={entityKey} tone={tone} />
        </Fragment>
      ))}
    </>
  );
}

function Labelled({
  label,
  inline = true,
  children,
}: {
  label: string;
  /** Content continues the label's line (a sentence) rather than starting below it. */
  inline?: boolean;
  children: ReactNode;
}) {
  return inline ? (
    <p className="t-body">
      <span className="font-medium text-secondary">{cap(label)}.</span> {children}
    </p>
  ) : (
    <div className="flex flex-col">
      <span className="t-body font-medium text-secondary">{cap(label)}</span>
      {children}
    </div>
  );
}

function RefsField({
  name,
  keys,
  tone,
}: {
  name: string;
  keys: readonly EntityKey[];
  tone?: 'forbid';
}) {
  const verb = cap(activeLabel(name));
  return (
    <p className="t-body">
      {tone === 'forbid' && (
        <span className="inline-flex translate-y-[2px] pr-1">
          <ForbidIcon />
        </span>
      )}
      <span className={tone === 'forbid' ? 'text-forbid' : 'text-secondary'}>{verb}</span>{' '}
      <RefRun keys={keys} tone={tone} />.
    </p>
  );
}

/** Sentences as a sub-list: square markers in tertiary. */
function Bullets({ items }: { items: readonly ReactNode[] }) {
  return (
    <ul className="flex list-[square] flex-col gap-0.5 pl-4 marker:text-tertiary">
      {items.map((item, i) => (
        // biome-ignore lint/suspicious/noArrayIndexKey: entries are positional engine data
        <li key={i} className="t-body">
          {item}
        </li>
      ))}
    </ul>
  );
}

function BodyField({ detail, name }: { detail: ShowEntityDetail; name: string }) {
  const value = bodyValue(detail, name);
  const label = bodyLabel(name);
  if (typeof value === 'string' && !isFact(detail, `body.${name}`)) {
    return (
      <Labelled label={label}>
        <Prose text={value} />
      </Labelled>
    );
  }
  if (name === 'uses') {
    const uses = z.array(ComponentUse).safeParse(value);
    if (uses.success) {
      if (uses.data.every((u) => u.purpose === undefined)) {
        return <RefsField name={name} keys={uses.data.map(usedTarget)} />;
      }
      return (
        <Labelled label={label} inline={false}>
          <FieldValue field={name} value={value} />
        </Labelled>
      );
    }
  }
  if (name === 'forbids') {
    const forbids = z.array(ComponentForbid).safeParse(value);
    if (forbids.success) {
      if (!forbids.data.some(isExplained)) {
        const keys = forbids.data.map(forbidTarget);
        return <RefsField name={name} keys={keys} tone="forbid" />;
      }
      return (
        <Labelled label={label} inline={false}>
          <FieldValue field={name} value={value} />
        </Labelled>
      );
    }
  }
  if (name === 'guarantees') {
    const guarantees = StateGuarantees.safeParse(value);
    if (guarantees.success) {
      return guaranteeAnswers(guarantees.data).map(([field, answer]) => (
        <Labelled key={field} label={field}>
          <Prose text={answer} />
        </Labelled>
      ));
    }
  }
  const refs = Refs.safeParse(value);
  const one = RefValue.safeParse(value);
  if (refs.success) {
    return <RefsField name={name} keys={refs.data} />;
  }
  if (one.success) {
    return <RefsField name={name} keys={[one.data]} />;
  }
  const strings = Strings.safeParse(value);
  if (strings.success) {
    return (
      <Labelled label={label} inline={false}>
        <Bullets items={strings.data.map((s) => <Prose key={s} text={s} />)} />
      </Labelled>
    );
  }
  const named = Named.safeParse(value);
  if (named.success) {
    return (
      <Labelled label={label} inline={false}>
        <Bullets
          items={Object.entries(named.data).map(([entryName, text]) => (
            <span key={entryName}>
              <code
                className={clsx(
                  'font-mono text-[12px]',
                  name === 'rejected_alternatives' && 'text-secondary line-through',
                )}
              >
                {entryName}
              </code>{' '}
              <span className="text-secondary">—</span> <Prose text={text} />
            </span>
          ))}
        />
      </Labelled>
    );
  }
  if (name === 'holds_in') {
    const regimes = z.array(Regime).safeParse(value);
    if (regimes.success) {
      return <HoldsIn regimes={regimes.data} />;
    }
  }
  return (
    <Labelled label={label} inline={false}>
      <FieldValue field={name} value={value} />
    </Labelled>
  );
}

/** Fields that read differently from the relation of the same name. */
const FIELD_VERB: Readonly<Record<string, string>> = { scope: 'scoped to' };

/** "reads", "owned by": the verb a reference field reads with. */
const activeLabel = (name: string): string => FIELD_VERB[name] ?? activeVerb(name);

/** Facts: several one-value fields on one line, label then value. */
export function Facts({
  detail,
  fields,
}: {
  detail: ShowEntityDetail;
  fields: readonly FieldId[];
}) {
  return (
    <p className="t-body flex flex-wrap gap-x-4">
      {fields.map((fieldId) => (
        <span key={fieldId} data-target={fieldId} className="inline-flex items-baseline gap-1.5">
          <span className="t-label">{fieldLabel(fieldId.slice(5))}</span>
          <Mono>{String(bodyValue(detail, fieldId.slice(5)))}</Mono>
        </span>
      ))}
    </p>
  );
}

function Diagram({ detail }: { detail: ShowEntityDetail }) {
  switch (detail.entity.key.kind) {
    case 'state':
      return (
        <>
          <StateRail state={detail} header={false} />
          <PhaseStatements detail={detail} />
        </>
      );
    case 'flow':
      return <FlowLine flow={detail} header={false} />;
    case 'operation':
      return <BlastRadius operation={detail} header={false} />;
    case 'tradeoff': {
      const tradeoff = detail.tradeoffs?.find((x) => keyOf(x.key) === keyOf(detail.entity.key));
      return tradeoff === undefined ? null : <TradeoffBeam tradeoff={tradeoff} header={false} />;
    }
    default:
      return null;
  }
}

function Relations({ detail, field }: { detail: ShowEntityDetail; field: FieldId }) {
  const groups = relationGroups(detail).filter((g) => fieldOfGroup(detail, g) === field);
  return (
    <p className="t-body">
      {groups.map((group, i) => (
        <Fragment key={group.id}>
          {i > 0 && '; '}
          <span className={isForbidRel(group.rel) ? 'text-forbid' : 'text-secondary'}>
            {i === 0 ? cap(group.verb) : group.verb}
          </span>{' '}
          <RefRun keys={group.refs} tone={isForbidRel(group.rel) ? 'forbid' : undefined} />
        </Fragment>
      ))}
      .
    </p>
  );
}

function Affected({ detail }: { detail: ShowEntityDetail }) {
  const { graph } = useScope();
  const decisions = (detail.incoming ?? []).filter((e) => e.rel === 'affects').map((e) => e.src);
  return (
    <div className="flex flex-col gap-1">
      {decisions.map((decisionKey) => {
        const statement = graph.get(decisionKey)?.entity.statement;
        return (
          <p key={keyOf(decisionKey)} className="t-body">
            <span className="text-secondary">Decision</span> <Ref entityKey={decisionKey} />
            {statement !== undefined && (
              <>
                <span className="text-secondary">: </span>
                <Prose text={statement} />
              </>
            )}
          </p>
        );
      })}
    </div>
  );
}

/** One implementation anchor: a declared symbol, an unresolved symbol, or a resolved file span. */
function codeAnchorLine(anchor: CodeAnchor) {
  return match(anchor)
    .with({ state: 'declared' }, ({ symbol }) => <Mono key={symbol}>{symbol}</Mono>)
    .with({ state: 'unresolved' }, ({ symbol }) => (
      <Anchor key={symbol} state="unresolved" symbol={symbol} />
    ))
    .with({ state: P.union('clean', 'dirty') }, ({ state, symbol, file, start, end }) => (
      <Anchor key={symbol} state={state} symbol={symbol} file={file} start={start} end={end} />
    ))
    .exhaustive();
}

function Code({ detail }: { detail: ShowEntityDetail }) {
  const binding = detail.impl_binding ?? {};
  const code = binding.code ?? [];
  const targets = code.filter((ref) => ref.kind !== 'symbol');
  const anchors = useCodeAnchors(detail.entity.key, code);
  return (
    <Labelled label="code" inline={false}>
      <div className="flex flex-col gap-1.5 pt-0.5">
        {anchors.map((anchor) => codeAnchorLine(anchor))}
        {targets.map((target) => (
          <span key={`${target.kind}:${refText(target)}`} className="t-mono-s break-all">
            {target.kind} {refText(target)}
          </span>
        ))}
        {(binding.verifiers ?? []).map((verifier) => (
          <span key={`${verifier.kind}:${refText(verifier)}`} className="t-mono-s break-all">
            verified by {refText(verifier)}
          </span>
        ))}
      </div>
    </Labelled>
  );
}

/** The history block's content: the ledger once read, the read error, or else the source location. */
function ProvenanceBody({
  detail,
  data,
  error,
}: {
  detail: ShowEntityDetail;
  data: HistoryReport | undefined;
  error: Error | null;
}) {
  if (data !== undefined) {
    return <ProvenanceLedger git={data.git} id={detail.entity.key.id} />;
  }
  if (error !== null) {
    return (
      <div className="flex flex-col gap-1">
        <p className="t-note">Could not read the history.</p>
        <ErrorMessage error={error} />
      </div>
    );
  }
  return (
    <Note>
      {detail.entity.loc === undefined ? '' : `${detail.entity.loc.file}:${detail.entity.loc.line}`}
    </Note>
  );
}

function Provenance({ detail }: { detail: ShowEntityDetail }) {
  const { ws } = useScope();
  const key = keyOf(detail.entity.key);
  const { data, error } = useQuery(historyQuery(ws, key));
  return (
    <Labelled label="history" inline={false}>
      <ProvenanceBody detail={detail} data={data} error={error} />
    </Labelled>
  );
}

export function FieldView({ detail, field }: { detail: ShowEntityDetail; field: FieldId }) {
  const { entity } = detail;
  switch (field) {
    case 'statement':
      return (
        <p className="t-body">
          <Prose text={entity.statement} />
        </p>
      );
    case 'description':
    case 'rationale':
      return (
        <Labelled label={field}>
          <Prose text={entity[field] ?? ''} />
        </Labelled>
      );
    case 'diagram':
      // The diagrams are 640 wide and scroll in less. An operation's blast radius only redraws
      // fields it keeps (reads, writes, calls), so there it is left out instead.
      return (
        <div className="@container">
          <figure
            className={clsx(
              'max-w-full overflow-x-auto py-1',
              detail.entity.key.kind === 'operation' && '@max-[639px]:hidden',
            )}
          >
            <Diagram detail={detail} />
          </figure>
        </div>
      );
    case 'extra': {
      const rows = classifyFields(entity).extra;
      return (
        <Labelled label={entity.subtype?.replaceAll('_', ' ') ?? 'extension'} inline={false}>
          <div className="flex flex-col gap-0.5">
            {rows.map((row) => (
              <div key={row.field} className="flex items-baseline gap-2">
                <span className="t-label">{fieldLabel(row.field)}</span>
                <FieldValue field={row.field} value={row.value} />
              </div>
            ))}
          </div>
        </Labelled>
      );
    }
    case 'relations.out':
    case 'relations.in':
      return <Relations detail={detail} field={field} />;
    case 'affected':
      return <Affected detail={detail} />;
    case 'code':
      return <Code detail={detail} />;
    case 'security': {
      const securityBinding = detail.security_binding;
      return (
        <Labelled label="trust">
          <span className="inline-flex flex-wrap gap-x-2">
            {[
              securityBinding?.privilege,
              securityBinding?.integrity,
              securityBinding?.confidentiality,
            ]
              .filter((v) => v !== undefined)
              .map((trustLevel) => (
                <span key={trustLevel}>{trustLevel}</span>
              ))}
          </span>
          {(securityBinding?.sanitizes ?? []).length > 0 && (
            <>
              {' '}
              <span className="text-secondary">sanitizes</span>{' '}
              <RefRun keys={securityBinding?.sanitizes ?? []} />
            </>
          )}
        </Labelled>
      );
    }
    case 'provenance':
      return <Provenance detail={detail} />;
    case 'id':
      return (
        <p className="flex flex-wrap gap-x-2">
          <span className="t-mono-s">{keyOf(entity.key)}</span>
          {entity.subtype !== undefined && <span className="t-mono-s">{entity.subtype}</span>}
        </p>
      );
    default:
      return <BodyField detail={detail} name={field.slice(5)} />;
  }
}
