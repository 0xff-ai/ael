// One field of an entity, typeset. The same renderer writes a field into the document (`doc`:
// run-in labels, references as running text) and into the inspector (`sheet`: caps label
// above). Values are read from the entity and parsed where their shape is open; never cast.
import { useQuery } from '@tanstack/react-query';
import { Fragment, type ReactNode } from 'react';
import { z } from 'zod';
import { historyQuery } from '../ael/api';
import { type EntityKey, type EntityKind, keyOf } from '../ael/keys';
import {
  Bound,
  bodyOf,
  ComponentForbid,
  ComponentUse,
  ConfigGate,
  EffectSpec,
  forbidTarget,
  type ShowEntityDetail,
  useTarget,
} from '../ael/schema';
import {
  Anchor,
  BoundExpr,
  ForbidIcon,
  Gate,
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
import { EffectStamps } from '../document/layout';
import { useCodeAnchors } from '../document/Margin';
import { refText } from '../document/references';
import { ProvenanceLedger } from '../review/ProvenanceLedger';
import { bodyLabel, type FieldId, fieldOfGroup } from './passage';
import { activeVerb, relationGroups } from './relations';

type FieldMode = 'doc' | 'sheet';

const Refs = z.array(RefValue);
const Strings = z.array(z.string());
const Named = z.record(z.string(), z.string());

/** Fields that are one short value: they read as facts, several to a line. */
export function isFact(d: ShowEntityDetail, field: FieldId): boolean {
  if (!field.startsWith('body.') || field === 'body.when' || field === 'body.bounds') return false;
  const value = bodyValue(d, field.slice(5));
  if (!Scalar.safeParse(value).success) return false;
  return !classifyFields(d.entity).prose.some((p) => p.field === field.slice(5));
}

function bodyValue(d: ShowEntityDetail, name: string): unknown {
  const { spec } = bodyOf(d.entity.body);
  const body: Readonly<Record<string, unknown>> = spec;
  return body[name];
}

const cap = (s: string): string => s.charAt(0).toUpperCase() + s.slice(1);

/** "A, B and C" as references. */
function RefRun({ keys, tone }: { keys: readonly EntityKey[]; tone?: 'forbid' }) {
  return (
    <>
      {keys.map((k, i) => (
        <Fragment key={keyOf(k)}>
          {i > 0 && (i === keys.length - 1 ? ' and ' : ', ')}
          <Ref entityKey={k} tone={tone} />
        </Fragment>
      ))}
    </>
  );
}

/** A run-in label (doc) or a caps label above (sheet) around a field's content. */
function Labelled({
  mode,
  label,
  inline = true,
  children,
}: {
  mode: FieldMode;
  label: string;
  /** Doc mode: content continues the label's line (a sentence) rather than starting below it. */
  inline?: boolean;
  children: ReactNode;
}) {
  if (mode === 'sheet') {
    return (
      <div className="flex flex-col gap-1">
        <span className="t-caps">{label}</span>
        <div className="t-body">{children}</div>
      </div>
    );
  }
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

/** A reference field: a sentence led by its verb (doc), or the refs under a caps label (sheet). */
function RefsField({
  d,
  name,
  mode,
  keys,
  tone,
}: {
  d: ShowEntityDetail;
  name: string;
  mode: FieldMode;
  keys: readonly EntityKey[];
  tone?: 'forbid';
}) {
  const verb = cap(activeLabel(name, d.entity.key.kind));
  return mode === 'doc' ? (
    <p className="t-body">
      {tone === 'forbid' && (
        <span className="inline-flex translate-y-[2px] pr-1">
          <ForbidIcon />
        </span>
      )}
      <span className={tone === 'forbid' ? 'text-forbid' : 'text-secondary'}>{verb}</span>{' '}
      <RefRun keys={keys} tone={tone} />.
    </p>
  ) : (
    <Labelled mode={mode} label={bodyLabel(name)}>
      <span className="flex flex-wrap gap-x-3 gap-y-0.5">
        {keys.map((k) => (
          <Ref key={keyOf(k)} entityKey={k} tone={tone} />
        ))}
      </span>
    </Labelled>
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

function BodyField({ d, name, mode }: { d: ShowEntityDetail; name: string; mode: FieldMode }) {
  const value = bodyValue(d, name);
  const label = bodyLabel(name);
  if (typeof value === 'string' && !isFact(d, `body.${name}`)) {
    return (
      <Labelled mode={mode} label={label}>
        <Prose text={value} />
      </Labelled>
    );
  }
  if (name === 'uses') {
    const uses = z.array(ComponentUse).safeParse(value);
    if (uses.success) {
      if (uses.data.every((u) => !('target' in u))) {
        return <RefsField d={d} name={name} mode={mode} keys={uses.data.map(useTarget)} />;
      }
      return (
        <Labelled mode={mode} label={label} inline={false}>
          <FieldValue field={name} value={value} />
        </Labelled>
      );
    }
  }
  if (name === 'forbids') {
    const forbids = z.array(ComponentForbid).safeParse(value);
    if (forbids.success) {
      if (forbids.data.every((f) => !('target' in f))) {
        const keys = forbids.data.map(forbidTarget);
        return <RefsField d={d} name={name} mode={mode} keys={keys} tone="forbid" />;
      }
      return (
        <Labelled mode={mode} label={label} inline={false}>
          <FieldValue field={name} value={value} />
        </Labelled>
      );
    }
  }
  const refs = Refs.safeParse(value);
  const one = RefValue.safeParse(value);
  if (refs.success || one.success) {
    const keys = refs.success ? refs.data : one.success ? [one.data] : [];
    return <RefsField d={d} name={name} mode={mode} keys={keys} />;
  }
  const strings = Strings.safeParse(value);
  if (strings.success) {
    const mono = name === 'values' || name === 'phases';
    return (
      <Labelled mode={mode} label={label} inline={false}>
        {mono ? (
          <span className="flex flex-wrap gap-x-3">
            {strings.data.map((s) => (
              <Mono key={s}>{s}</Mono>
            ))}
          </span>
        ) : (
          <Bullets items={strings.data.map((s) => <Prose key={s} text={s} />)} />
        )}
      </Labelled>
    );
  }
  const named = Named.safeParse(value);
  if (named.success) {
    return (
      <Labelled mode={mode} label={label} inline={false}>
        <Bullets
          items={Object.entries(named.data).map(([k, text]) => (
            <span key={k}>
              <code
                className={`font-mono text-[12px] ${name === 'rejected_alternatives' ? 'text-secondary line-through' : ''}`}
              >
                {k}
              </code>{' '}
              <span className="text-secondary">—</span> <Prose text={text} />
            </span>
          ))}
        />
      </Labelled>
    );
  }
  if (name === 'effects') {
    const effects = EffectSpec.safeParse(value);
    if (effects.success) {
      return (
        <Labelled mode={mode} label="effects">
          <span className="inline-flex translate-y-[-1px] align-middle">
            <EffectStamps effects={effects.data} />
          </span>
        </Labelled>
      );
    }
  }
  if (name === 'when') {
    const gates = z.array(ConfigGate).safeParse(value);
    if (gates.success) {
      return (
        <div className="flex flex-col gap-0.5">
          {gates.data.map((g) => (
            <Gate key={g.config.id} gate={g} />
          ))}
        </div>
      );
    }
  }
  if (name === 'bounds') {
    const bounds = z.array(Bound).safeParse(value);
    if (bounds.success) {
      return (
        <div className="flex flex-col gap-0.5">
          {bounds.data.map((b) => (
            <BoundExpr key={`${b.measure.id}${b.op}${b.limit}`} bound={b} />
          ))}
        </div>
      );
    }
  }
  return (
    <Labelled mode={mode} label={label} inline={false}>
      <FieldValue field={name} value={value} />
    </Labelled>
  );
}

/** Fields that read differently from the relation of the same name. */
const FIELD_VERB: Readonly<Record<string, string>> = { scope: 'scoped to' };

/** "reads", "runs in": the verb a reference field reads with. */
const activeLabel = (name: string, kind: EntityKind): string =>
  FIELD_VERB[name] ?? activeVerb(name, kind);

/** Facts: several one-value fields on one line, label then value. */
export function Facts({ d, fields }: { d: ShowEntityDetail; fields: readonly FieldId[] }) {
  return (
    <p className="t-body flex flex-wrap gap-x-4">
      {fields.map((f) => (
        <span key={f} data-target={f} className="inline-flex items-baseline gap-1.5">
          <span className="t-label">{fieldLabel(f.slice(5))}</span>
          <Mono>{String(bodyValue(d, f.slice(5)))}</Mono>
        </span>
      ))}
    </p>
  );
}

function Diagram({ d }: { d: ShowEntityDetail }) {
  switch (d.entity.key.kind) {
    case 'state':
      return <StateRail state={d} header={false} />;
    case 'flow':
      return <FlowLine flow={d} header={false} />;
    case 'operation':
      return <BlastRadius operation={d} header={false} />;
    case 'tradeoff': {
      const t = d.tradeoffs?.find((x) => keyOf(x.key) === keyOf(d.entity.key));
      return t === undefined ? null : <TradeoffBeam tradeoff={t} header={false} />;
    }
    default:
      return null;
  }
}

function Relations({ d, field, mode }: { d: ShowEntityDetail; field: FieldId; mode: FieldMode }) {
  const groups = relationGroups(d).filter((g) => fieldOfGroup(d, g) === field);
  if (mode === 'sheet') {
    return (
      <div className="flex flex-col gap-1.5">
        {groups.map((g) => (
          <Labelled key={g.id} mode={mode} label={g.verb}>
            <span className="flex flex-wrap gap-x-3 gap-y-0.5">
              {g.refs.map((k) => (
                <Ref
                  key={keyOf(k)}
                  entityKey={k}
                  tone={isForbidRel(g.rel) ? 'forbid' : undefined}
                />
              ))}
            </span>
          </Labelled>
        ))}
      </div>
    );
  }
  return (
    <p className="t-body">
      {groups.map((g, i) => (
        <Fragment key={g.id}>
          {i > 0 && '; '}
          <span className={isForbidRel(g.rel) ? 'text-forbid' : 'text-secondary'}>
            {i === 0 ? cap(g.verb) : g.verb}
          </span>{' '}
          <RefRun keys={g.refs} tone={isForbidRel(g.rel) ? 'forbid' : undefined} />
        </Fragment>
      ))}
      .
    </p>
  );
}

function Governed({ d, mode }: { d: ShowEntityDetail; mode: FieldMode }) {
  const { graph } = useScope();
  const decisions = (d.incoming ?? []).filter((e) => e.rel === 'governs').map((e) => e.src);
  return (
    <div className="flex flex-col gap-1">
      {decisions.map((k) => {
        const statement = graph.get(k)?.entity.statement;
        return (
          <p key={keyOf(k)} className="t-body">
            <span className="text-secondary">{mode === 'doc' ? 'Decision' : ''}</span>{' '}
            <Ref entityKey={k} />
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

function Code({ d, mode }: { d: ShowEntityDetail; mode: FieldMode }) {
  const binding = d.impl_binding ?? {};
  const code = binding.code ?? [];
  const targets = code.filter((ref) => ref.kind !== 'symbol');
  const anchors = useCodeAnchors(d.entity.key, code);
  return (
    <CodeFrame mode={mode}>
      <div className="flex flex-col gap-1.5 pt-0.5">
        {anchors.map((a) =>
          a.state === 'declared' ? (
            <Mono key={a.symbol}>{a.symbol}</Mono>
          ) : a.state === 'unresolved' ? (
            <Anchor key={a.symbol} state="unresolved" symbol={a.symbol} />
          ) : (
            <Anchor
              key={a.symbol}
              state={a.state}
              symbol={a.symbol}
              file={a.file}
              start={a.start}
              end={a.end}
            />
          ),
        )}
        {targets.map((t) => (
          <span key={`${t.kind}:${refText(t)}`} className="t-mono-s break-all">
            {t.kind} {refText(t)}
          </span>
        ))}
        {(binding.owns ?? []).map((g) => (
          <span key={g} className="t-mono-s break-all">
            owns {g}
          </span>
        ))}
        {(binding.verified_by ?? []).map((c) => (
          <span key={`${c.kind}:${refText(c)}`} className="t-mono-s break-all">
            verified by {refText(c)}
          </span>
        ))}
      </div>
    </CodeFrame>
  );
}

/** In the inspector the Code facet already names it; the document labels it. */
function CodeFrame({ mode, children }: { mode: FieldMode; children: ReactNode }) {
  return mode === 'sheet' ? (
    children
  ) : (
    <Labelled mode={mode} label="code" inline={false}>
      {children}
    </Labelled>
  );
}

function Provenance({ d, mode }: { d: ShowEntityDetail; mode: FieldMode }) {
  const { ws } = useScope();
  const key = keyOf(d.entity.key);
  const { data } = useQuery(historyQuery(ws, key));
  return (
    <Labelled mode={mode} label="history" inline={false}>
      {data === undefined ? (
        <Note>{d.entity.loc === undefined ? '' : `${d.entity.loc.file}:${d.entity.loc.line}`}</Note>
      ) : (
        <ProvenanceLedger git={data.git} id={d.entity.key.id} />
      )}
    </Labelled>
  );
}

export function FieldView({
  d,
  field,
  mode,
}: {
  d: ShowEntityDetail;
  field: FieldId;
  mode: FieldMode;
}) {
  const { entity } = d;
  switch (field) {
    case 'statement':
      return mode === 'doc' ? (
        <p className="t-body">
          <Prose text={entity.statement} />
        </p>
      ) : (
        <p className="t-lead">
          <Prose text={entity.statement} className="t-lead" />
        </p>
      );
    case 'description':
    case 'rationale':
      return (
        <Labelled mode={mode} label={field}>
          <Prose text={entity[field] ?? ''} />
        </Labelled>
      );
    case 'diagram':
      // The diagrams are 640 wide and scroll in less. An operation's blast radius only redraws
      // fields it keeps (reads, writes, calls), so there it is left out instead.
      return (
        <div className="@container">
          <figure
            className={`max-w-full overflow-x-auto py-1 ${d.entity.key.kind === 'operation' ? '@max-[639px]:hidden' : ''}`}
          >
            <Diagram d={d} />
          </figure>
        </div>
      );
    case 'extra': {
      const rows = classifyFields(entity).extra;
      return (
        <Labelled
          mode={mode}
          label={entity.subtype?.replaceAll('_', ' ') ?? 'extension'}
          inline={false}
        >
          <div className="flex flex-col gap-0.5">
            {rows.map((r) => (
              <div key={r.field} className="flex items-baseline gap-2">
                <span className="t-label">{fieldLabel(r.field)}</span>
                <FieldValue field={r.field} value={r.value} />
              </div>
            ))}
          </div>
        </Labelled>
      );
    }
    case 'relations.out':
    case 'relations.in':
      return <Relations d={d} field={field} mode={mode} />;
    case 'governed':
      return <Governed d={d} mode={mode} />;
    case 'code':
      return <Code d={d} mode={mode} />;
    case 'security': {
      const s = d.security_binding;
      return (
        <Labelled mode={mode} label="trust">
          <span className="inline-flex flex-wrap gap-x-2">
            {[s?.privilege, s?.integrity, s?.confidentiality]
              .filter((v) => v !== undefined)
              .map((v) => (
                <span key={v}>{v}</span>
              ))}
          </span>
          {(s?.sanitizes ?? []).length > 0 && (
            <>
              {' '}
              <span className="text-secondary">sanitizes</span> <RefRun keys={s?.sanitizes ?? []} />
            </>
          )}
        </Labelled>
      );
    }
    case 'provenance':
      return <Provenance d={d} mode={mode} />;
    case 'id':
      return (
        <p className="flex flex-wrap gap-x-2">
          <span className="t-mono-s">{keyOf(entity.key)}</span>
          {entity.subtype !== undefined && <span className="t-mono-s">{entity.subtype}</span>}
          {(entity.aliases ?? []).length > 0 && (
            <span className="t-note">formerly {(entity.aliases ?? []).join(', ')}</span>
          )}
        </p>
      );
    default:
      return <BodyField d={d} name={field.slice(5)} mode={mode} />;
  }
}
