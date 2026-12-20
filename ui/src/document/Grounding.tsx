// The Tufte margin's card: what grounds one entity, beside the passage being read. Its code (each
// anchor's purpose over its live source, with the pin it is recorded under), its verifiers,
// the dependencies it forbids, its extension fields, what references it and its trust. A
// reference here moves the reader's place to that entity. It fetches the context envelope to
// resolve the anchors.
import { PushPinIcon, PushPinSlashIcon, XIcon } from '@phosphor-icons/react';
import type { ReactNode } from 'react';
import { keyOf } from '../ael/keys';
import type { CodeRef, MergedImplBinding, ShowEntityDetail, VerifierRef } from '../ael/schema';
import { titleOf } from '../ael/title';
import {
  Anchor,
  FileLink,
  ForbidIcon,
  KindIcon,
  kindLabel,
  layerText,
  Mono,
  useScope,
} from '../atoms';
import { FieldValue } from './FieldValue';
import { classifyFields, fieldLabel } from './fields';
import { RefList } from './layout';
import { useCodeAnchors, VerifierTarget } from './Margin';
import { referencedBy, refText } from './references';
import { SourceSnippet } from './SourceSnippet';
import { useSections } from './sections';

/** Resolved anchors whose source the card shows; the rest list their file and lines. */
const SNIPPETS = 3;

/** "Verified by" from "verified by": a label in sentence case. */
const sentence = (s: string): string => s.charAt(0).toUpperCase() + s.slice(1);

/**
 * An anchor's authored purpose. Read defensively: the field is new on implementation-binding
 * anchors, and older engines do not send it.
 */
function purposeOf(ref: CodeRef | VerifierRef | undefined): string | undefined {
  if (ref === undefined || !('purpose' in ref)) return undefined;
  const p: unknown = ref.purpose;
  return typeof p === 'string' && p.trim() !== '' ? p : undefined;
}

function Part({ label, tone, children }: { label: string; tone?: 'forbid'; children: ReactNode }) {
  return (
    <section className="flex flex-col gap-1.5">
      <h3
        className={`t-label flex items-center gap-1 ${tone === 'forbid' ? 'text-forbid' : 'text-secondary'}`}
      >
        {tone === 'forbid' && <ForbidIcon size={12} />}
        {label}
      </h3>
      {children}
    </section>
  );
}

function Purpose({ text }: { text: string | undefined }) {
  return text === undefined ? null : <p className="t-body text-pretty">{text}</p>;
}

function Code({ detail, binding }: { detail: ShowEntityDetail; binding: MergedImplBinding }) {
  const { ws, links } = useScope();
  const code = binding.code ?? [];
  const symbols = code.filter((ref) => ref.kind === 'symbol');
  const anchors = useCodeAnchors(detail.entity.key, code);
  const refOf = (symbol: string) => symbols.find((r) => refText(r) === symbol);
  let shown = 0;
  return (
    <div className="flex flex-col gap-3">
      {anchors.map((a) => {
        const purpose = purposeOf(refOf(a.symbol));
        if (a.state === 'declared') {
          return (
            <div key={a.symbol} className="flex flex-col gap-1">
              <Purpose text={purpose} />
              <Mono>{a.symbol}</Mono>
            </div>
          );
        }
        if (a.state === 'unresolved') {
          return (
            <div key={a.symbol} className="flex flex-col gap-1">
              <Purpose text={purpose} />
              <Anchor state="unresolved" symbol={a.symbol} />
            </div>
          );
        }
        const snippet = links === 'workbench' && shown < SNIPPETS;
        if (snippet) shown += 1;
        return (
          <div key={a.symbol} className="flex min-w-0 flex-col gap-1.5" data-anchor={a.file}>
            <Purpose text={purpose} />
            <Anchor
              state={a.state}
              symbol={a.symbol}
              file={a.file}
              start={a.start}
              end={a.end}
              pinned={a.pinned}
            />
            {snippet && (
              <div className="min-w-0 overflow-x-auto bg-panel px-2 py-1.5">
                <SourceSnippet ws={ws} file={a.file} start={a.start} end={a.end} />
              </div>
            )}
          </div>
        );
      })}
      {code
        .filter((ref) => ref.kind === 'file')
        .map((ref) => (
          <div key={ref.path} className="flex flex-col gap-1">
            <Purpose text={purposeOf(ref)} />
            <FileLink path={ref.path} />
          </div>
        ))}
      {code
        .filter((ref) => ref.kind === 'label')
        .map((ref) => (
          <div key={ref.tag} className="flex flex-col gap-1">
            <Purpose text={purposeOf(ref)} />
            <Mono>{ref.tag}</Mono>
          </div>
        ))}
      {code
        .filter((ref) => ref.kind === 'glob')
        .map((ref) => (
          <div key={ref.pattern} className="flex flex-col gap-1">
            <Purpose text={purposeOf(ref)} />
            <FileLink path={ref.pattern} />
          </div>
        ))}
      {code
        .filter((ref) => ref.kind === 'package')
        .map((ref) => (
          <div key={ref.name} className="flex flex-col gap-1">
            <Purpose text={purposeOf(ref)} />
            <Mono>{ref.name}</Mono>
          </div>
        ))}
    </div>
  );
}

function Verifiers({ verifiers }: { verifiers: readonly VerifierRef[] }) {
  return (
    <div className="flex flex-col gap-1.5">
      {verifiers.map((c) => (
        <div key={`${c.kind}:${refText(c)}`} className="flex flex-col gap-0.5">
          <Purpose text={purposeOf(c)} />
          <VerifierTarget verifier={c} />
        </div>
      ))}
    </div>
  );
}

export function GroundingCard({
  detail,
  pinned,
  onPin,
  onClose,
}: {
  detail: ShowEntityDetail;
  pinned: boolean;
  /** Pin this entity (true) or let the margin follow the reader again (false). */
  onPin?: (pin: boolean) => void;
  /** In a sheet: a close control in place of the pin. */
  onClose?: () => void;
}) {
  const { entity, impl_binding: binding, security_binding: trust } = detail;
  const section = useSections()[entity.key.kind];
  const title = titleOf(entity);
  const key = keyOf(entity.key);
  const forbids = (detail.outgoing ?? []).filter(
    (e) => e.rel === 'forbids' || e.rel === 'forbids_per',
  );
  const extra = classifyFields(entity, section?.owns).extra;
  const incoming = referencedBy(detail.incoming ?? []);
  const hasCode = binding !== undefined && (binding.code?.length ?? 0) > 0;
  const verifiers = binding?.verifiers ?? [];
  const gaps = binding?.gaps ?? [];
  return (
    <article
      aria-label={`Grounding of ${title.text}`}
      data-grounding={key}
      className="flex flex-col gap-4"
    >
      <header className="flex items-start gap-2">
        <KindIcon kind={entity.key.kind} size={18} className="mt-[14px] shrink-0" />
        <div className="flex min-w-0 flex-1 flex-col gap-0.5">
          <span className={`t-note leading-none ${layerText(entity.key.kind)}`}>
            {kindLabel(entity.key.kind)}
          </span>
          <h2 className={`${title.mono ? 't-mono font-medium' : 't-strong'} break-words`}>
            {title.text}
          </h2>
          <span className="t-mono-s break-all text-tertiary">{key}</span>
        </div>
        {onClose !== undefined ? (
          <button
            type="button"
            aria-label="Close"
            title="Close"
            onClick={onClose}
            className="touch-hit flex size-7 shrink-0 items-center justify-center border border-resting text-secondary hover:text-ink"
          >
            <XIcon size={14} aria-hidden />
          </button>
        ) : onPin !== undefined ? (
          <button
            type="button"
            aria-pressed={pinned}
            aria-label={pinned ? 'Unpin' : 'Pin'}
            title={pinned ? 'Unpin' : 'Pin'}
            onClick={() => onPin(!pinned)}
            className={`touch-hit flex size-7 shrink-0 items-center justify-center border ${pinned ? 'border-ink bg-invert text-on-invert' : 'border-resting text-secondary hover:text-ink'}`}
          >
            {pinned ? (
              <PushPinSlashIcon size={14} aria-hidden />
            ) : (
              <PushPinIcon size={14} aria-hidden />
            )}
          </button>
        ) : null}
      </header>
      {hasCode && binding !== undefined && (
        <Part label="Code">
          <Code detail={detail} binding={binding} />
        </Part>
      )}
      {verifiers.length > 0 && (
        <Part label="Verified by">
          <Verifiers verifiers={verifiers} />
        </Part>
      )}
      {gaps.length > 0 && (
        <Part label={verifiers.length > 0 ? 'Unverified gaps (partial)' : 'Unverified gaps'}>
          <ul className="flex flex-col gap-1.5">
            {gaps.map((gap) => (
              <li key={gap.reason} className="t-note break-words text-secondary">
                {gap.reason}
              </li>
            ))}
          </ul>
        </Part>
      )}
      {forbids.length > 0 && (
        <Part label="Forbidden dependencies" tone="forbid">
          <RefList keys={forbids.map((e) => e.dst)} tone="forbid" />
        </Part>
      )}
      {extra.length > 0 && (
        <Part label={sentence(fieldLabel(entity.subtype ?? 'extension fields'))}>
          <dl className="flex flex-col gap-2">
            {extra.map((r) => (
              <div key={r.field} className="flex min-w-0 flex-col">
                <dt className="t-label text-secondary">{fieldLabel(r.field)}</dt>
                <dd className="min-w-0 break-words">
                  <FieldValue field={r.field} value={r.value} />
                </dd>
              </div>
            ))}
          </dl>
        </Part>
      )}
      {incoming.length > 0 && (
        <Part label="Referenced by">
          <div className="flex flex-col gap-1.5">
            {incoming.map((g) => (
              <div key={g.rel} className="flex flex-col gap-0.5">
                <span className="t-note">{g.phrase}</span>
                <RefList keys={g.refs} tone={g.rel === 'forbids' ? 'forbid' : undefined} grouped />
              </div>
            ))}
          </div>
        </Part>
      )}
      {trust !== undefined && (
        <Part label="Trust">
          <dl className="flex flex-col gap-1">
            {(
              [
                ['privilege', trust.privilege],
                ['integrity', trust.integrity],
                ['confidentiality', trust.confidentiality],
              ] as const
            )
              .filter(([, v]) => v !== undefined)
              .map(([label, v]) => (
                <div key={label} className="flex flex-wrap items-baseline gap-x-2">
                  <dt className="t-label text-secondary">{label}</dt>
                  <dd>
                    <Mono>{v}</Mono>
                  </dd>
                </div>
              ))}
            {(trust.sanitizes ?? []).length > 0 && (
              <div className="flex flex-col">
                <dt className="t-label text-secondary">sanitizes</dt>
                <dd>
                  <RefList keys={trust.sanitizes ?? []} />
                </dd>
              </div>
            )}
          </dl>
        </Part>
      )}
    </article>
  );
}
