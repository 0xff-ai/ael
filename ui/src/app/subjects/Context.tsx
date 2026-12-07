// The agent context of an entity (`ael inspect <key>`): the payload the agent receives, typeset
// (or raw), framed apart from what only a human sees (the budget slider, the command, what the
// budget left out). The budget defaults to the CLI's 2,500 tokens; the slider commits on release
// and the previous context stays up meanwhile.
import { Slider } from '@base-ui/react/slider';
import { Toggle } from '@base-ui/react/toggle';
import { keepPreviousData, useQuery } from '@tanstack/react-query';
import { useNavigate } from '@tanstack/react-router';
import { type ReactNode, useState } from 'react';
import { renderedContextQuery, staticDemo } from '../../ael/api';
import type { ContextEnvelope } from '../../ael/schema';
import { DEFAULT_BUDGET, type ShellSearch, shellSearch } from '../../ael/search';
import { CapsLabel, Stamp } from '../../atoms';
import { SWITCH } from '../../chrome/controls';
import { MarkdownView } from '../../review/MarkdownView';
import { MeterBar } from '../../review/parts';
import { ErrorMessage } from '../states';

const SLIDER_MAX = 8000;
const SLIDER_STEP = 250;

/** The token budget's track; 0 is "unlimited", a separate control, so it runs from one step up. */
export function BudgetSlider({
  budget,
  onDraft,
  onCommit,
}: {
  budget: number;
  onDraft: (budget: number | undefined) => void;
  onCommit: (budget: number) => void;
}) {
  return (
    <Slider.Root
      value={Math.min(budget === 0 ? SLIDER_MAX : budget, SLIDER_MAX)}
      min={SLIDER_STEP}
      max={SLIDER_MAX}
      step={SLIDER_STEP}
      onValueChange={(v) => onDraft(typeof v === 'number' ? v : v[0])}
      onValueCommitted={(v) => {
        onDraft(undefined);
        onCommit(typeof v === 'number' ? v : (v[0] ?? DEFAULT_BUDGET));
      }}
      className="min-w-0 flex-1"
    >
      <Slider.Control className="flex h-5 w-full items-center pointer-coarse:h-10">
        <Slider.Track className="h-[3px] w-full bg-resting">
          <Slider.Indicator className="bg-ink" />
          <Slider.Thumb
            aria-label="Token budget"
            className="size-3.5 bg-ink outline-offset-2 pointer-coarse:size-5 focus-visible:outline-2 focus-visible:outline-accent"
          />
        </Slider.Track>
      </Slider.Control>
    </Slider.Root>
  );
}

export function ContextPanel({
  ws,
  entityKey,
  search,
}: {
  ws: string;
  entityKey: string;
  search: ShellSearch;
}) {
  const navigate = useNavigate();
  const budget = search.budget ?? DEFAULT_BUDGET;
  const snippets = search.snippets ?? true;
  const raw = search.raw ?? false;
  const { data, error, isPlaceholderData, isFetching } = useQuery({
    ...renderedContextQuery(ws, entityKey, budget, snippets),
    placeholderData: keepPreviousData,
  });
  const [draft, setDraft] = useState<number>();
  const set = (patch: Partial<ShellSearch>) =>
    void navigate({
      to: '.',
      search: (prev) => ({ ...shellSearch.parse(prev), ...patch }),
      replace: true,
      hash: true,
      hashScrollIntoView: false,
      resetScroll: false,
    });
  const shownBudget = draft ?? budget;

  return (
    <div className="flex flex-col gap-6">
      {!staticDemo && (
        <HumanOnly label="Controls">
          <div className="flex flex-col gap-3">
            <div className="flex items-center gap-4">
              <span className="t-label w-16 shrink-0">Budget</span>
              <BudgetSlider
                budget={shownBudget}
                onDraft={setDraft}
                onCommit={(next) => set({ budget: next === DEFAULT_BUDGET ? undefined : next })}
              />
              <span className="t-mono w-20 shrink-0 text-right">
                {shownBudget === 0 ? 'unlimited' : `${shownBudget.toLocaleString()} tok`}
              </span>
            </div>
            <div className="flex flex-wrap items-center gap-x-4 gap-y-2">
              <Toggle
                pressed={snippets}
                onPressedChange={(on) => set({ snippets: on ? undefined : false })}
                className={SWITCH}
              >
                Snippets
              </Toggle>
              <Toggle
                pressed={raw}
                onPressedChange={(on) => set({ raw: on ? true : undefined })}
                className={SWITCH}
              >
                Raw Markdown
              </Toggle>
              <button
                type="button"
                onClick={() => set({ budget: 0 })}
                className="t-label text-secondary hover:text-ink"
              >
                Unlimited
              </button>
              {search.budget !== undefined && (
                <button
                  type="button"
                  onClick={() => set({ budget: undefined })}
                  className="t-label text-secondary hover:text-ink"
                >
                  Reset to {DEFAULT_BUDGET.toLocaleString()}
                </button>
              )}
            </div>
          </div>
        </HumanOnly>
      )}
      {error !== null && data === undefined ? (
        <ErrorMessage error={error} />
      ) : data === undefined ? (
        <p className="t-note">Building the context…</p>
      ) : (
        <>
          <section
            aria-label="Agent context"
            aria-busy={isFetching}
            className={`flex flex-col gap-3 p-4 outline-[1.5px] -outline-offset-[1.5px] outline-solid outline-ink ${isPlaceholderData ? 'opacity-60' : ''}`}
          >
            <div className="flex flex-wrap items-center justify-between gap-x-3 gap-y-1.5">
              <CapsLabel>Agent context</CapsLabel>
              <TokenMeter envelope={data.envelope} />
            </div>
            {raw ? (
              <pre className="t-mono-s overflow-x-auto whitespace-pre-wrap">{data.markdown}</pre>
            ) : (
              <MarkdownView markdown={data.markdown} files={groundedFiles(data.envelope)} />
            )}
          </section>
          <Omitted envelope={data.envelope} />
        </>
      )}
    </div>
  );
}

/** Files the context may link: they resolve to anchors or snippets. */
function groundedFiles(envelope: ContextEnvelope): Set<string> {
  return new Set([
    ...envelope.resolved_anchors.map((a) => a.file),
    ...(envelope.snippets ?? []).map((s) => s.file),
  ]);
}

/**
 * The context's estimated size against its budget: a fill bar with the figures beside it, and a
 * stamp when the budget cut the context short (at a section's end, or in the middle of one).
 */
function TokenMeter({ envelope }: { envelope: ContextEnvelope }) {
  const used = envelope.estimated_tokens;
  if (envelope.budget.kind !== 'max') {
    return <span className="t-mono-s shrink-0">≈{used.toLocaleString()} tok</span>;
  }
  const budget = envelope.budget.tokens;
  return (
    <span className="flex shrink-0 items-center gap-2">
      <span className="w-20">
        <MeterBar fraction={budget > 0 ? Math.min(1, used / budget) : 1} />
      </span>
      <span className="t-mono-s whitespace-nowrap">
        ≈{used.toLocaleString()} / {budget.toLocaleString()} tok
      </span>
      {envelope.truncated && (
        <Stamp tone="inherited">{envelope.hard_clamped ? 'cut mid-section' : 'clamped'}</Stamp>
      )}
    </span>
  );
}

/** What the budget left out, by kind: none when the context is whole. */
function Omitted({ envelope }: { envelope: ContextEnvelope }) {
  const omitted = (envelope.omitted ?? []).filter((o) => o.count > 0);
  if (omitted.length === 0) return null;
  return (
    <section aria-label="Omitted" className="flex flex-col gap-1.5">
      <CapsLabel>Omitted</CapsLabel>
      <ul className="flex flex-col gap-0.5">
        {omitted.map((o) => (
          <li key={o.kind} className="flex items-baseline gap-3">
            <span className="t-mono w-10 shrink-0 text-right">{o.count}</span>
            <span className="t-body min-w-0 flex-1">{o.kind.replaceAll('_', ' ')}</span>
          </li>
        ))}
      </ul>
    </section>
  );
}

/** What only the Workbench shows, never part of the context: a dashed frame, labelled so. */
function HumanOnly({ label, children }: { label: string; children: ReactNode }) {
  return (
    <section
      aria-label={label}
      className="flex flex-col gap-2 border border-resting border-dashed px-4 py-3"
    >
      <CapsLabel>{label}</CapsLabel>
      {children}
    </section>
  );
}
