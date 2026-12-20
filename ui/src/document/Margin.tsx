// The entity's grounding: CODE (implementation binding), REFERENCED BY and TRUST, as a strip
// under the heading in the page's one column, its segments expanding one group at a time below
// it. The groups share one proximity scale: 4 from a sub-label to its items, 16 between
// sub-groups. A forbidden boundary wears the forbid red. Its decisions read in full in the page's
// Why. It is the one document component that fetches: the CODE group reads the context envelope
// to resolve its anchors.
import { CaretDownIcon, CaretRightIcon, CodeIcon } from '@phosphor-icons/react';
import { useQuery } from '@tanstack/react-query';
import { type ReactNode, useState } from 'react';
import { contextQuery } from '../ael/api';
import { type EntityKey, keyOf } from '../ael/keys';
import type {
  CodeRef,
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
import { type CodeAnchor, codeAnchors, referencedBy, refText } from './references';
import { SourceSnippet } from './SourceSnippet';

/** The sub-groups of an expanded group, 16 apart. */
function Runs({ children }: { children: ReactNode }) {
  return <div className="flex flex-col gap-4">{children}</div>;
}

/** A labelled run inside a group: t-label, 4, then its content. */
function Labelled({
  label,
  tone,
  children,
}: {
  label: string;
  tone?: 'forbid';
  children: ReactNode;
}) {
  return (
    <div className="flex flex-col gap-1">
      <span className={`t-label flex items-center gap-1 ${tone === 'forbid' ? 'text-forbid' : ''}`}>
        {tone === 'forbid' && <ForbidIcon size={12} />}
        {label}
      </span>
      {children}
    </div>
  );
}

/** A resolved anchor expands to its source lines in place. */
function CodeAnchorView({ anchor }: { anchor: CodeAnchor }) {
  const { ws, links } = useScope();
  const [open, setOpen] = useState(false);
  switch (anchor.state) {
    case 'declared':
      return <Mono>{anchor.symbol}</Mono>;
    case 'unresolved':
      return <Anchor state="unresolved" symbol={anchor.symbol} />;
    default:
      return (
        <div className="flex flex-col gap-1">
          <Anchor
            state={anchor.state}
            symbol={anchor.symbol}
            file={anchor.file}
            start={anchor.start}
            end={anchor.end}
            pinned={anchor.pinned}
          />
          {links === 'workbench' && (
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
                className={`transition-transform duration-150 ${open ? 'rotate-90' : ''}`}
              />
              <CodeIcon size={14} aria-hidden />
            </button>
          )}
          {open && (
            <div className="bg-panel px-2 py-1.5">
              <SourceSnippet ws={ws} file={anchor.file} start={anchor.start} end={anchor.end} />
            </div>
          )}
        </div>
      );
  }
}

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

function Code({ entity, binding }: { entity: EntityKey; binding: MergedImplBinding }) {
  const code = binding.code ?? [];
  const files = code.flatMap((ref) => (ref.kind === 'file' ? [ref.path] : []));
  const globs = code.flatMap((ref) => (ref.kind === 'glob' ? [ref.pattern] : []));
  const labels = code.flatMap((ref) => (ref.kind === 'label' ? [ref.tag] : []));
  const packages = code.flatMap((ref) => (ref.kind === 'package' ? [ref.name] : []));
  const anchors = useCodeAnchors(entity, code);
  const verifiers = binding.verifiers ?? [];
  const gaps = binding.gaps ?? [];
  return (
    <Runs>
      {anchors.length > 0 && (
        <div className="flex flex-col gap-2">
          {anchors.map((a) => (
            <CodeAnchorView key={a.symbol} anchor={a} />
          ))}
        </div>
      )}
      {files.length > 0 && (
        <Labelled label="files">
          {files.map((file) => (
            <FileLink key={file} path={file} />
          ))}
        </Labelled>
      )}
      {labels.length > 0 && (
        <Labelled label="labels">
          {labels.map((tag) => (
            <Mono key={tag}>{tag}</Mono>
          ))}
        </Labelled>
      )}
      {globs.length > 0 && (
        <Labelled label="globs">
          {globs.map((glob) => (
            <FileLink key={glob} path={glob} />
          ))}
        </Labelled>
      )}
      {packages.length > 0 && (
        <Labelled label="packages">
          {packages.map((pkg) => (
            <Mono key={pkg}>{pkg}</Mono>
          ))}
        </Labelled>
      )}
      {verifiers.length > 0 && (
        <Labelled label="verified by">
          {verifiers.map((c) => (
            <VerifierTarget key={`${c.kind}:${refText(c)}`} verifier={c} />
          ))}
        </Labelled>
      )}
      {gaps.length > 0 && (
        <Labelled label={verifiers.length > 0 ? 'unverified gaps (partial)' : 'unverified gaps'}>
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

/** A verifier as its binding names it: a label or a bare symbol in mono, else its file linked. */
export function VerifierTarget({ verifier: c }: { verifier: VerifierRef }) {
  if (c.kind === 'label') return <Mono>{c.tag}</Mono>;
  if (c.kind === 'symbol' && c.file === undefined) return <Mono>{c.name}</Mono>;
  return (
    <FileLink
      path={c.kind === 'file' ? c.path : (c.file ?? '')}
      suffix={c.kind === 'symbol' ? `#${c.name}` : undefined}
    />
  );
}

function Trust({ binding }: { binding: MergedSecurityBinding }) {
  const rows: [string, ReactNode][] = [];
  if (binding.privilege !== undefined) {
    rows.push(['privilege', <Mono key="privilege">{binding.privilege}</Mono>]);
  }
  if (binding.integrity !== undefined) {
    rows.push(['integrity', <Mono key="integrity">{binding.integrity}</Mono>]);
  }
  if (binding.confidentiality !== undefined) {
    rows.push(['confidentiality', <Mono key="confidentiality">{binding.confidentiality}</Mono>]);
  }
  if (binding.sanitizes !== undefined && binding.sanitizes.length > 0) {
    rows.push(['sanitizes', <RefList key="sanitizes" keys={binding.sanitizes} />]);
  }
  return (
    <Runs>
      <dl className={`${PAIRS} flex flex-col gap-1.5`}>
        {rows.map(([label, value]) => (
          <div key={label} className={PAIR}>
            <dt className={`t-label ${PAIR_LABEL}`}>{label}</dt>
            <dd className="min-w-0 flex-1">{value}</dd>
          </div>
        ))}
      </dl>
    </Runs>
  );
}

function Referenced({ detail }: { detail: ShowEntityDetail }) {
  const groups = referencedBy(detail.incoming ?? []);
  return (
    <Runs>
      {groups.map((g) => {
        const tone = isForbidRel(g.rel) ? 'forbid' : undefined;
        return (
          <Labelled key={g.rel} label={g.phrase} tone={tone}>
            <RefList keys={g.refs} tone={tone} />
          </Labelled>
        );
      })}
    </Runs>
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
      render: () => <Code entity={entity.key} binding={impl_binding} />,
    });
  }
  if (groups.length > 0) {
    out.push({
      id: 'referenced',
      label: 'referenced by',
      render: () => <Referenced detail={detail} />,
    });
  }
  if (security_binding !== undefined) {
    out.push({
      id: 'trust',
      label: 'trust',
      render: () => <Trust binding={security_binding} />,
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
  if (groups.length === 0) return null;
  const shown = groups.find((g) => g.id === open);
  return (
    <section
      aria-label="Grounding"
      className="mt-4 flex flex-col gap-3 border-resting border-y py-2"
    >
      <div className="flex flex-wrap items-center gap-x-5 gap-y-1">
        {groups.map((g) => (
          <button
            key={g.id}
            type="button"
            aria-expanded={open === g.id}
            onClick={() => setOpen((o) => (o === g.id ? undefined : g.id))}
            className={`flex items-center gap-1.5 focus-inset pointer-coarse:h-10 ${open === g.id ? 'text-ink' : 'text-secondary hover:text-ink'}`}
          >
            <CapsLabel>{g.label}</CapsLabel>
            {open === g.id ? (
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
