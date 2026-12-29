// The Tufte margin's card: what grounds one entity, beside the passage being read. Its code (each
// anchor's purpose over its live source, with the pin it is recorded under), its verifiers,
// the dependencies it forbids, its extension fields, what references it and its trust. A
// reference here moves the reader's place to that entity. It fetches the context envelope to
// resolve the anchors.
import { PushPinIcon, PushPinSlashIcon, XIcon } from '@phosphor-icons/react';
import { clsx } from 'clsx';
import type { ReactNode } from 'react';
import type { EntityKey } from '../ael/keys';
import { keyOf } from '../ael/keys';
import type { ShowEntityDetail, VerifierRef } from '../ael/schema';
import { titleOf } from '../ael/title';
import { ForbidIcon, isForbidRel, KindIcon, kindLabel, layerText } from '../atoms';
import { FieldValue } from './FieldValue';
import { classifyFields, fieldLabel } from './fields';
import { RefList } from './layout';
import {
  GroundingCode,
  GroundingReferencedBy,
  GroundingTrust,
  gapsHeading,
  purposeOf,
  useVerifierFiles,
  VerifierTarget,
} from './Margin';
import { referencedBy, refText } from './references';
import { useSections } from './sections';

/** Resolved anchors whose source the card shows; the rest list their file and lines. */
const SNIPPETS = 3;

/** "Verified by" from "verified by": a label in sentence case. */
const sentence = (text: string): string => text.charAt(0).toUpperCase() + text.slice(1);

function Part({ label, tone, children }: { label: string; tone?: 'forbid'; children: ReactNode }) {
  return (
    <section className="flex flex-col gap-1.5">
      <h3
        className={clsx(
          't-label flex items-center gap-1',
          tone === 'forbid' ? 'text-forbid' : 'text-secondary',
        )}
      >
        {tone === 'forbid' && <ForbidIcon size={12} />}
        {label}
      </h3>
      {children}
    </section>
  );
}

function Verifiers({
  entity,
  verifiers,
}: {
  entity: EntityKey;
  verifiers: readonly VerifierRef[];
}) {
  const files = useVerifierFiles(entity, verifiers);
  return (
    <div className="flex flex-col gap-1.5">
      {verifiers.map((verifier, i) => {
        const purpose = purposeOf(verifier);
        return (
          <div key={`${verifier.kind}:${refText(verifier)}`} className="flex flex-col gap-0.5">
            {purpose !== undefined && <p className="t-body text-pretty">{purpose}</p>}
            <VerifierTarget verifier={verifier} file={files[i]} />
          </div>
        );
      })}
    </div>
  );
}

/**
 * The control at the end of the card's header: a close button when `onClose` is given (a sheet),
 * else a pin toggle when `onPin` is given, else nothing. Only one of the two is rendered.
 */
function headerAction(
  pinned: boolean,
  onPin: ((pin: boolean) => void) | undefined,
  onClose: (() => void) | undefined,
): ReactNode {
  if (onClose !== undefined) {
    return (
      <button
        type="button"
        aria-label="Close"
        title="Close"
        onClick={onClose}
        className="touch-hit flex size-7 shrink-0 items-center justify-center border border-resting text-secondary hover:text-ink"
      >
        <XIcon size={14} aria-hidden />
      </button>
    );
  }
  if (onPin !== undefined) {
    return (
      <button
        type="button"
        aria-pressed={pinned}
        aria-label={pinned ? 'Unpin' : 'Pin'}
        title={pinned ? 'Unpin' : 'Pin'}
        onClick={() => onPin(!pinned)}
        className={clsx(
          'touch-hit flex size-7 shrink-0 items-center justify-center border',
          pinned
            ? 'border-ink bg-invert text-on-invert'
            : 'border-resting text-secondary hover:text-ink',
        )}
      >
        {pinned ? (
          <PushPinSlashIcon size={14} aria-hidden />
        ) : (
          <PushPinIcon size={14} aria-hidden />
        )}
      </button>
    );
  }
  return null;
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
  const forbids = (detail.outgoing ?? []).filter((edge) => isForbidRel(edge.rel));
  const extra = classifyFields(entity, section?.owns).extra;
  const incoming = detail.incoming ?? [];
  const hasIncoming = referencedBy(incoming).length > 0;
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
          <span className={clsx('t-note leading-none', layerText(entity.key.kind))}>
            {kindLabel(entity.key.kind)}
          </span>
          <h2 className={clsx(title.mono ? 't-mono font-medium' : 't-strong', 'break-words')}>
            {title.text}
          </h2>
          <span className="t-mono-s break-all text-tertiary">{key}</span>
        </div>
        {headerAction(pinned, onPin, onClose)}
      </header>
      {hasCode && binding !== undefined && (
        <Part label="Code">
          <GroundingCode entity={entity.key} binding={binding} inlineSnippets={SNIPPETS} />
        </Part>
      )}
      {verifiers.length > 0 && (
        <Part label="Verified by">
          <Verifiers entity={entity.key} verifiers={verifiers} />
        </Part>
      )}
      {gaps.length > 0 && (
        <Part label={gapsHeading(verifiers.length > 0, true)}>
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
          <RefList keys={forbids.map((edge) => edge.dst)} tone="forbid" />
        </Part>
      )}
      {extra.length > 0 && (
        <Part label={sentence(fieldLabel(entity.subtype ?? 'extension fields'))}>
          <dl className="flex flex-col gap-2">
            {extra.map((row) => (
              <div key={row.field} className="flex min-w-0 flex-col">
                <dt className="t-label text-secondary">{fieldLabel(row.field)}</dt>
                <dd className="min-w-0 break-words">
                  <FieldValue field={row.field} value={row.value} />
                </dd>
              </div>
            ))}
          </dl>
        </Part>
      )}
      {hasIncoming && (
        <Part label="Referenced by">
          <GroundingReferencedBy incoming={incoming} grouped />
        </Part>
      )}
      {trust !== undefined && (
        <Part label="Trust">
          <GroundingTrust binding={trust} compact />
        </Part>
      )}
    </article>
  );
}
