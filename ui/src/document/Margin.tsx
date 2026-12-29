// The entity's grounding: CODE (implementation binding), REFERENCED BY and TRUST, shared between
// the inline strip under the heading (`GroundingStrip`) and the Tufte margin card (`GroundingCard`).
// The groups share one proximity scale: 4 from a sub-label to its items, 16 between sub-groups.
// A forbidden boundary wears the forbid red (`isForbidRel`). The CODE group reads the context
// envelope to resolve its anchors.
import { CaretDownIcon, CaretRightIcon, CodeIcon } from '@phosphor-icons/react';
import { useQuery } from '@tanstack/react-query';
import { clsx } from 'clsx';
import type { ReactNode } from 'react';
import { useState } from 'react';
import { contextQuery } from '../ael/api';
import type { EntityKey } from '../ael/keys';
import { keyOf } from '../ael/keys';
import type {
  CodeRef,
  Edge,
  MergedImplBinding,
  MergedSecurityBinding,
  ShowEntityDetail,
  VerifierRef,
} from '../ael/schema';
import {
  Anchor,
  CapsLabel,
  FileLink,
  ForbidIcon,
  isForbidRel,
  Mono,
  PAIR,
  PAIR_LABEL,
  PAIRS,
  useScope,
} from '../atoms';
import { RefList } from './layout';
import type { CodeAnchor } from './references';
import { codeAnchors, referencedBy, refText, verifierFile } from './references';
import { SourceSnippet } from './SourceSnippet';

/** The sub-groups of an expanded group, 16 apart. */
function Runs({ children }: { children: ReactNode }) {
  return <div className="flex flex-col gap-4">{children}</div>;
}

/** A labelled run inside a group: t-label (or t-note when compact), 4, then its content. */
function Labelled({
  label,
  tone,
  note = false,
  children,
}: {
  label: string;
  tone?: 'forbid';
  note?: boolean;
  children: ReactNode;
}) {
  return (
    <div className={note ? 'flex flex-col gap-0.5' : 'flex flex-col gap-1'}>
      <span
        className={clsx(
          note ? 't-note' : 't-label',
          'flex items-center gap-1',
          tone === 'forbid' && 'text-forbid',
        )}
      >
        {tone === 'forbid' && <ForbidIcon size={12} />}
        {label}
      </span>
      {children}
    </div>
  );
}

/**
 * An anchor's authored purpose. Read defensively: the field is new on implementation-binding
 * anchors, and older engines do not send it.
 */
export function purposeOf(ref: CodeRef | VerifierRef | undefined): string | undefined {
  if (ref === undefined || !('purpose' in ref)) {
    return undefined;
  }
  const rawPurpose: unknown = ref.purpose;
  return typeof rawPurpose === 'string' && rawPurpose.trim() !== '' ? rawPurpose : undefined;
}

function Purpose({ text }: { text: string | undefined }) {
  return text === undefined ? null : <p className="t-body text-pretty">{text}</p>;
}

/** Label for declared verification gaps alongside or without verifiers. */
export function gapsHeading(hasVerifiers: boolean, sentenceCase = false): string {
  const base = hasVerifiers ? 'unverified gaps (partial)' : 'unverified gaps';
  return sentenceCase ? base.charAt(0).toUpperCase() + base.slice(1) : base;
}

/** Render a single symbol anchor, either with an expandable toggle or an inline snippet. */
function CodeAnchorView({
  anchor,
  purpose,
  inlineSnippet,
}: {
  anchor: CodeAnchor;
  purpose?: string;
  inlineSnippet?: boolean;
}) {
  const { ws, links } = useScope();
  const [open, setOpen] = useState(false);
  if (anchor.state === 'declared' || anchor.state === 'unresolved') {
    const leaf =
      anchor.state === 'declared' ? (
        <Mono>{anchor.symbol}</Mono>
      ) : (
        <Anchor state="unresolved" symbol={anchor.symbol} />
      );
    return purpose === undefined ? (
      leaf
    ) : (
      <div className="flex flex-col gap-1">
        <Purpose text={purpose} />
        {leaf}
      </div>
    );
  }
  const expandable = inlineSnippet === undefined;
  const showSnippet = expandable ? open : inlineSnippet && links === 'workbench';
  return (
    <div
      className={clsx('flex min-w-0 flex-col', expandable ? 'gap-1' : 'gap-1.5')}
      data-anchor={expandable ? undefined : anchor.file}
    >
      <Purpose text={purpose} />
      <Anchor
        state={anchor.state}
        symbol={anchor.symbol}
        file={anchor.file}
        start={anchor.start}
        end={anchor.end}
        pinned={anchor.pinned}
      />
      {expandable && links === 'workbench' && (
        <button
          type="button"
          aria-expanded={open}
          aria-label="Source"
          title={open ? 'Hide source' : 'Show source'}
          onClick={() => setOpen((o) => !o)}
          className="touch-hit inline-flex h-5 items-center gap-1 self-start text-secondary hover:text-ink"
        >
          <CaretRightIcon
            size={10}
            aria-hidden
            className={clsx('transition-transform duration-150', open && 'rotate-90')}
          />
          <CodeIcon size={14} aria-hidden />
        </button>
      )}
      {showSnippet && (
        <div className="min-w-0 overflow-x-auto bg-panel px-2 py-1.5">
          <SourceSnippet ws={ws} file={anchor.file} start={anchor.start} end={anchor.end} />
        </div>
      )}
    </div>
  );
}

function CodeRefTarget({ item }: { item: Exclude<CodeRef, { kind: 'symbol' }> }) {
  switch (item.kind) {
    case 'file':
      return <FileLink path={item.path} />;
    case 'glob':
      return <FileLink path={item.pattern} pattern />;
    case 'package':
      return <Mono>{item.name}</Mono>;
  }
}

const NON_SYMBOL_GROUPS = [
  ['file', 'files'],
  ['glob', 'globs'],
  ['package', 'packages'],
] as const;

/** An entity's code anchors. Non-suspending: declared symbols show at once and resolve when
 *  the context envelope arrives. */
export function useCodeAnchors(entity: EntityKey, code: readonly CodeRef[]): CodeAnchor[] {
  const { ws } = useScope();
  const { data } = useQuery({
    ...contextQuery(ws, keyOf(entity)),
    enabled: code.some((ref) => ref.kind === 'symbol'),
  });
  return codeAnchors(entity, code, data);
}

/** The file of each of an entity's verifiers, in order. A symbol has none until the context
 *  envelope arrives. */
export function useVerifierFiles(
  entity: EntityKey,
  verifiers: readonly VerifierRef[],
): (string | undefined)[] {
  const { ws } = useScope();
  const { data } = useQuery({
    ...contextQuery(ws, keyOf(entity)),
    enabled: verifiers.some((ref) => ref.kind === 'symbol'),
  });
  return verifiers.map((ref) => verifierFile(entity, ref, data));
}

/** Shared implementation-binding code renderer for both `GroundingStrip` and `GroundingCard`. */
export function GroundingCode({
  entity,
  binding,
  inlineSnippets,
}: {
  entity: EntityKey;
  binding: MergedImplBinding;
  inlineSnippets?: number;
}) {
  const code = binding.code ?? [];
  const anchors = useCodeAnchors(entity, code);
  const verifiers = binding.verifiers ?? [];
  const verifierFiles = useVerifierFiles(entity, verifiers);
  const nonSymbols = code.filter(
    (ref): ref is Exclude<CodeRef, { kind: 'symbol' }> => ref.kind !== 'symbol',
  );

  if (inlineSnippets !== undefined) {
    const symbols = code.filter((ref) => ref.kind === 'symbol');
    const inline = new Set(
      anchors
        .filter((a) => a.state !== 'declared' && a.state !== 'unresolved')
        .slice(0, inlineSnippets)
        .map((a) => a.symbol),
    );
    return (
      <div className="flex flex-col gap-3">
        {anchors.map((anchor) => (
          <CodeAnchorView
            key={anchor.symbol}
            anchor={anchor}
            purpose={purposeOf(symbols.find((r) => refText(r) === anchor.symbol))}
            inlineSnippet={inline.has(anchor.symbol)}
          />
        ))}
        {NON_SYMBOL_GROUPS.flatMap(([kind]) =>
          nonSymbols
            .filter((ref) => ref.kind === kind)
            .map((ref) => (
              <div key={`${ref.kind}:${refText(ref)}`} className="flex flex-col gap-1">
                <Purpose text={purposeOf(ref)} />
                <CodeRefTarget item={ref} />
              </div>
            )),
        )}
      </div>
    );
  }

  const gaps = binding.gaps ?? [];
  return (
    <Runs>
      {anchors.length > 0 && (
        <div className="flex flex-col gap-2">
          {anchors.map((anchor) => (
            <CodeAnchorView key={anchor.symbol} anchor={anchor} />
          ))}
        </div>
      )}
      {NON_SYMBOL_GROUPS.map(([kind, label]) => {
        const items = nonSymbols.filter((ref) => ref.kind === kind);
        return (
          items.length > 0 && (
            <Labelled key={kind} label={label}>
              {items.map((ref) => (
                <CodeRefTarget key={refText(ref)} item={ref} />
              ))}
            </Labelled>
          )
        );
      })}
      {verifiers.length > 0 && (
        <Labelled label="verified by">
          {verifiers.map((verifier, i) => (
            <VerifierTarget
              key={`${verifier.kind}:${refText(verifier)}`}
              verifier={verifier}
              file={verifierFiles[i]}
            />
          ))}
        </Labelled>
      )}
      {gaps.length > 0 && (
        <Labelled label={gapsHeading(verifiers.length > 0)}>
          {gaps.map((gap) => (
            <span key={gap.reason} className="t-note break-words text-secondary">
              {gap.reason}
            </span>
          ))}
        </Labelled>
      )}
    </Runs>
  );
}

/** A verifier: its file linked when `file` is known, else its name or tag in mono. */
export function VerifierTarget({ verifier, file }: { verifier: VerifierRef; file?: string }) {
  if (file === undefined) {
    return <Mono>{refText(verifier)}</Mono>;
  }
  return (
    <FileLink path={file} suffix={verifier.kind === 'symbol' ? `#${verifier.name}` : undefined} />
  );
}

/** The class of one `GroundingTrust` row: a stacked list when compact, else a label and value pair. */
function trustRowClass(compact: boolean, list: boolean | undefined): string {
  if (!compact) {
    return PAIR;
  }
  return list ? 'flex flex-col' : 'flex flex-wrap items-baseline gap-x-2';
}

export function GroundingTrust({
  binding,
  compact = false,
}: {
  binding: MergedSecurityBinding;
  compact?: boolean;
}) {
  const rows: { label: string; list?: boolean; value: ReactNode }[] = (
    [
      ['privilege', binding.privilege],
      ['integrity', binding.integrity],
      ['confidentiality', binding.confidentiality],
    ] as const
  ).flatMap(([label, v]) => (v === undefined ? [] : [{ label, value: <Mono>{v}</Mono> }]));
  if (binding.sanitizes !== undefined && binding.sanitizes.length > 0) {
    rows.push({ label: 'sanitizes', list: true, value: <RefList keys={binding.sanitizes} /> });
  }
  const dl = (
    <dl className={compact ? 'flex flex-col gap-1' : clsx(PAIRS, 'flex flex-col gap-1.5')}>
      {rows.map(({ label, list, value }) => (
        <div key={label} className={trustRowClass(compact, list)}>
          <dt className={clsx('t-label', compact ? 'text-secondary' : PAIR_LABEL)}>{label}</dt>
          <dd className={compact ? undefined : 'min-w-0 flex-1'}>{value}</dd>
        </div>
      ))}
    </dl>
  );
  return compact ? dl : <Runs>{dl}</Runs>;
}

export function GroundingReferencedBy({
  incoming,
  grouped = false,
}: {
  incoming: Edge[];
  grouped?: boolean;
}) {
  return (
    <div className={grouped ? 'flex flex-col gap-1.5' : 'flex flex-col gap-4'}>
      {referencedBy(incoming).map((referenceGroup) => {
        const tone = isForbidRel(referenceGroup.rel) ? 'forbid' : undefined;
        return (
          <Labelled
            key={referenceGroup.rel}
            label={referenceGroup.phrase}
            tone={tone}
            note={grouped}
          >
            <RefList keys={referenceGroup.refs} tone={tone} grouped={grouped} />
          </Labelled>
        );
      })}
    </div>
  );
}

type GroundingId = 'code' | 'referenced' | 'trust';

export interface Grounding {
  id: GroundingId;
  label: string;
  render: () => ReactNode;
}

/** The entity's grounding groups, in strip order; groups with nothing to show are left out. */
function groundingOf(detail: ShowEntityDetail): Grounding[] {
  const { entity, impl_binding, security_binding } = detail;
  const incoming = detail.incoming ?? [];
  const groups = referencedBy(incoming);
  const out: Grounding[] = [];
  const codeCount =
    impl_binding === undefined
      ? 0
      : (impl_binding.code?.length ?? 0) +
        (impl_binding.verifiers?.length ?? 0) +
        (impl_binding.gaps?.length ?? 0);
  if (impl_binding !== undefined && codeCount > 0) {
    out.push({
      id: 'code',
      label: 'code',
      render: () => <GroundingCode entity={entity.key} binding={impl_binding} />,
    });
  }
  if (groups.length > 0) {
    out.push({
      id: 'referenced',
      label: 'referenced by',
      render: () => <GroundingReferencedBy incoming={incoming} />,
    });
  }
  if (security_binding !== undefined) {
    out.push({
      id: 'trust',
      label: 'trust',
      render: () => <GroundingTrust binding={security_binding} />,
    });
  }
  return out;
}

/**
 * The grounding as one row under the heading: a segment per group, each expanding its group
 * below the row, one at a time.
 */
export function GroundingStrip({ detail }: { detail: ShowEntityDetail }) {
  const groups = groundingOf(detail);
  const [open, setOpen] = useState<GroundingId>();
  if (groups.length === 0) {
    return null;
  }
  const shown = groups.find((g) => g.id === open);
  return (
    <section
      aria-label="Grounding"
      className="mt-4 flex flex-col gap-3 border-resting border-y py-2"
    >
      <div className="flex flex-wrap items-center gap-x-5 gap-y-1">
        {groups.map((grounding) => (
          <button
            key={grounding.id}
            type="button"
            aria-expanded={open === grounding.id}
            onClick={() => setOpen((o) => (o === grounding.id ? undefined : grounding.id))}
            className={clsx(
              'flex items-center gap-1.5 focus-inset pointer-coarse:h-10',
              open === grounding.id ? 'text-ink' : 'text-secondary hover:text-ink',
            )}
          >
            <CapsLabel>{grounding.label}</CapsLabel>
            {open === grounding.id ? (
              <CaretDownIcon size={10} aria-hidden className="shrink-0" />
            ) : (
              <CaretRightIcon size={10} aria-hidden className="shrink-0" />
            )}
          </button>
        ))}
      </div>
      {shown !== undefined && <div className="pb-2">{shown.render()}</div>}
    </section>
  );
}
