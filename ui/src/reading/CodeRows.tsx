// An entity's code and its verifiers, a symbol over the file that holds it. Where a symbol is comes
// with the context envelope, so its second line keeps its room until then.
import { CaretRightIcon } from '@phosphor-icons/react';
import { useQuery } from '@tanstack/react-query';
import { clsx } from 'clsx';
import type { ReactNode } from 'react';
import { useState } from 'react';
import { contextQuery } from '../ael/api';
import { keyOf } from '../ael/keys';
import type { CodeRef, ShowEntityDetail, VerifierRef } from '../ael/schema';
import { Anchor, FileLink, Mono, Path, Prose, useScope } from '../atoms';
import type { CodeAnchor } from '../document/references';
import { codeAnchors, refText, verifierFile } from '../document/references';
import { SourceSnippet } from '../document/SourceSnippet';

/** Symbols whose lines are open from the start; the rest open on demand. */
const OPEN = 3;

/**
 * An anchor's authored purpose. Read defensively: the field is new on implementation-binding
 * anchors, and older engines do not send it.
 */
function purposeOf(ref: CodeRef | VerifierRef): string | undefined {
  const purpose: unknown = 'purpose' in ref ? ref.purpose : undefined;
  return typeof purpose === 'string' && purpose.trim() !== '' ? purpose : undefined;
}

/** The entity's context envelope, which says where symbols are: asked for when `refs` has one. */
function useEnvelope(detail: ShowEntityDetail, refs: readonly (CodeRef | VerifierRef)[]) {
  const { ws } = useScope();
  return useQuery({
    ...contextQuery(ws, keyOf(detail.entity.key)),
    enabled: refs.some((ref) => ref.kind === 'symbol'),
  });
}

/** A symbol over its file. While `pending` which file, it keeps the room of two lines. */
const Target = ({ pending, children }: { pending: boolean; children: ReactNode }) => (
  <div className={clsx('flex min-w-0 flex-col items-start', pending && 'min-h-9')}>{children}</div>
);

function SymbolLines({ anchor }: { anchor: CodeAnchor }) {
  switch (anchor.state) {
    case 'declared':
      return <Path path={anchor.symbol} soft className="t-mono" />;
    case 'unresolved':
      return <Anchor state="unresolved" symbol={anchor.symbol} />;
    default: {
      const { state, symbol, file, start, end, pinned } = anchor;
      return (
        <Anchor state={state} symbol={symbol} file={file} start={start} end={end} pinned={pinned} />
      );
    }
  }
}

/** The lines of a resolved symbol, in a block that runs to the card's right edge. */
function Source({ anchor, open }: { anchor: CodeAnchor; open: boolean }) {
  const { ws, links } = useScope();
  const [shown, setShown] = useState(open);
  if (links !== 'workbench' || anchor.state === 'declared' || anchor.state === 'unresolved') {
    return null;
  }
  const { file, start, end } = anchor;
  return (
    <>
      {!open && (
        <button
          type="button"
          aria-expanded={shown}
          onClick={() => setShown((on) => !on)}
          className="touch-hit t-label inline-flex items-center gap-1 self-start text-secondary hover:text-ink"
        >
          <CaretRightIcon size={10} aria-hidden className={clsx(shown && 'rotate-90')} />
          Lines
        </button>
      )}
      {shown && (
        <div className="-mr-5 min-w-0 self-stretch bg-panel py-1.5 pr-0 pl-2">
          <SourceSnippet ws={ws} file={file} start={start} end={end} />
        </div>
      )}
    </>
  );
}

/** Each symbol, then files, globs and packages. With `source`, the symbols' lines under them. */
export function CodeTargets({ detail, source }: { detail: ShowEntityDetail; source: boolean }) {
  const code = detail.impl_binding?.code ?? [];
  const { data, isPending } = useEnvelope(detail, code);
  const anchors = codeAnchors(detail.entity.key, code, data);
  const purposes = new Map(code.map((ref) => [refText(ref), purposeOf(ref)]));
  const said = (text: string): ReactNode => {
    const purpose = purposes.get(text);
    return purpose === undefined ? null : <Prose text={purpose} />;
  };
  const paths = code.filter((ref) => ref.kind !== 'symbol');
  return (
    <div className={clsx('flex w-full min-w-0 flex-col', source ? 'gap-4' : 'gap-1.5')}>
      {anchors.map((anchor, i) => (
        <div
          key={anchor.symbol}
          data-anchor={'file' in anchor ? anchor.file : undefined}
          className="flex min-w-0 flex-col gap-1.5"
        >
          {said(anchor.symbol)}
          <Target pending={isPending}>
            <SymbolLines anchor={anchor} />
          </Target>
          {source && <Source anchor={anchor} open={i < OPEN} />}
        </div>
      ))}
      {paths.length > 0 && (
        <ul className="flex min-w-0 flex-col gap-1.5">
          {paths.map((ref) => {
            const text = refText(ref);
            return (
              <li key={`${ref.kind}:${text}`} className="flex min-w-0 flex-col items-start">
                {said(text)}
                {ref.kind === 'package' ? (
                  <Mono>{text}</Mono>
                ) : (
                  <FileLink path={text} pattern={ref.kind === 'glob'} className="t-mono" />
                )}
              </li>
            );
          })}
        </ul>
      )}
    </div>
  );
}

/** What verifies an entity: each test over the file that holds it, or the file itself. */
export function VerifierTargets({ detail }: { detail: ShowEntityDetail }) {
  const verifiers = detail.impl_binding?.verifiers ?? [];
  const { data, isPending } = useEnvelope(detail, verifiers);
  return (
    <div className="flex w-full min-w-0 flex-col gap-1.5">
      {verifiers.map((verifier) => {
        const purpose = purposeOf(verifier);
        const file = verifierFile(detail.entity.key, verifier, data);
        return (
          <div
            key={`${verifier.kind}:${refText(verifier)}`}
            className="flex min-w-0 flex-col items-start"
          >
            {purpose !== undefined && <Prose text={purpose} />}
            {verifier.kind === 'symbol' ? (
              <Target pending={isPending}>
                <Path path={verifier.name} soft className="t-mono" />
                {file !== undefined && <FileLink path={file} />}
              </Target>
            ) : (
              <FileLink path={refText(verifier)} className="t-mono" />
            )}
          </div>
        );
      })}
    </div>
  );
}
