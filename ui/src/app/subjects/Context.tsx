import { Toggle } from '@base-ui/react/toggle';
import { keepPreviousData, useQuery } from '@tanstack/react-query';
import { useNavigate } from '@tanstack/react-router';
import { clsx } from 'clsx';
import type { ReactNode } from 'react';
import { renderedContextQuery, staticDemo } from '../../ael/api';
import type { ContextEnvelope, ContextScope } from '../../ael/schema';
import type { ShellSearch } from '../../ael/search';
import { shellSearch } from '../../ael/search';
import { ErrorMessage, SectionLabel } from '../../atoms';
import { SWITCH } from '../../chrome/controls';
import { MarkdownView } from '../../review/MarkdownView';

export function ScopeSelect({
  value,
  onChange,
}: {
  value: ContextScope;
  onChange: (scope: ContextScope) => void;
}) {
  return (
    <label className="t-label flex items-center gap-2">
      Scope
      <select
        aria-label="Context scope"
        className="border border-resting bg-ground px-2 py-1 text-ink"
        value={value}
        onChange={(event) => onChange(event.target.value as ContextScope)}
      >
        <option value="essential">Essential</option>
        <option value="full">Full</option>
      </select>
    </label>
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
  const scope = staticDemo ? 'full' : (search.contextScope ?? 'full');
  const snippets = search.snippets ?? true;
  const raw = search.raw ?? false;
  const { data, error, isPlaceholderData, isFetching } = useQuery({
    ...renderedContextQuery(ws, entityKey, scope, snippets),
    placeholderData: keepPreviousData,
  });
  const set = (patch: Partial<ShellSearch>) =>
    void navigate({
      to: '.',
      search: (prev) => ({ ...shellSearch.parse(prev), ...patch }),
      replace: true,
      hash: true,
      hashScrollIntoView: false,
      resetScroll: false,
    });

  const renderContent = (): ReactNode => {
    if (error !== null && data === undefined) {
      return <ErrorMessage error={error} />;
    }
    if (data === undefined) {
      return <p className="t-note">Building the context…</p>;
    }
    return (
      <section
        aria-label="Agent context"
        aria-busy={isFetching}
        className={clsx(
          'flex flex-col gap-3 p-4 outline-[1.5px] -outline-offset-[1.5px] outline-solid outline-ink',
          isPlaceholderData && 'opacity-60',
        )}
      >
        <div className="flex flex-wrap items-center justify-between gap-x-3 gap-y-1.5">
          <SectionLabel>Agent context</SectionLabel>
        </div>
        {raw ? (
          <pre className="t-mono-s overflow-x-auto whitespace-pre-wrap">{data.markdown}</pre>
        ) : (
          <MarkdownView markdown={data.markdown} files={groundedFiles(data.envelope)} />
        )}
      </section>
    );
  };

  return (
    <div className="flex flex-col gap-6">
      {!staticDemo && (
        <HumanOnly label="Controls">
          <div className="flex flex-wrap items-center gap-x-4 gap-y-2">
            <ScopeSelect value={scope} onChange={(value) => set({ contextScope: value })} />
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
          </div>
        </HumanOnly>
      )}
      {renderContent()}
    </div>
  );
}

/** Files the context may link: they resolve to anchors or snippets. */
function groundedFiles(envelope: ContextEnvelope): Set<string> {
  return new Set([
    ...envelope.resolved_anchors.map((anchor) => anchor.file),
    ...(envelope.snippets ?? []).map((snippet) => snippet.file),
  ]);
}

/** What only the Workbench shows, never part of the context: a dashed frame, labelled so. */
function HumanOnly({ label, children }: { label: string; children: ReactNode }) {
  return (
    <section
      aria-label={label}
      className="flex flex-col gap-2 border border-resting border-dashed px-4 py-3"
    >
      <SectionLabel>{label}</SectionLabel>
      {children}
    </section>
  );
}
