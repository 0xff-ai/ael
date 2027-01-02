// `/w/$ws/change?base&head`: a change's review dossier, the review `ael diff --fail-on=breaking`
// prints, in its tiers and order: Gate, Breaking changes, Contract text changed, Pinned changes,
// Active changes, then semantic changes, impacted invariants and decisions,
// and code reconciliation & drift. HEAD → worktree by default: what an agent hands over for
// review and pinning; the handoff check (`ael check --base`) sits beside it.
import { Toggle } from '@base-ui/react/toggle';
import { ArrowRightIcon } from '@phosphor-icons/react';
import { keepPreviousData, useQuery } from '@tanstack/react-query';
import { Link } from '@tanstack/react-router';
import { clsx } from 'clsx';
import type { ReactNode } from 'react';
import { checkQuery, renderedDiffQuery, revisionsQuery, staticDemo } from '../../ael/api';
import type { DiffReport, RenderedDiff } from '../../ael/schema';
import type { ShellSearch } from '../../ael/search';
import { carried, shellSearch } from '../../ael/search';
import { ErrorMessage, SectionLabel } from '../../atoms';
import { Choice } from '../../chrome/Choice';
import { SWITCH } from '../../chrome/controls';
import { ChangeEnvelope, StatusPlate } from '../../review';
import { MarkdownView } from '../../review/MarkdownView';
import { Document, DocumentRow, SubjectHeader, useSetSearch } from '../document';
import { revisionItems, withCurrent } from './revisions';

const WORKTREE = 'worktree';

export function ChangeSubject(props: { ws: string; search: ShellSearch }) {
  if (staticDemo) {
    return (
      <Document label="Change">
        <DocumentRow
          main={
            <div className="flex flex-col gap-3">
              <SubjectHeader title="Change" />
              <p className="t-note">Revision comparison is not available for this workspace.</p>
            </div>
          }
        />
      </Document>
    );
  }
  return <LiveChange {...props} />;
}

function LiveChange({ ws, search }: { ws: string; search: ShellSearch }) {
  const base = search.base ?? 'HEAD';
  const head = search.head ?? WORKTREE;
  const revs = useQuery(revisionsQuery(ws)).data;
  const { data, error, isPlaceholderData } = useQuery({
    ...renderedDiffQuery(ws, search.base, search.head),
    placeholderData: keepPreviousData,
  });
  const set = useSetSearch();
  const handoff = search.head === undefined;
  return (
    <Document label="Change">
      <DocumentRow
        main={
          <div className="flex flex-col gap-6">
            <SubjectHeader title={`${base} → ${head}`}>
              <div className="flex flex-wrap items-center gap-x-5 gap-y-2">
                <Choice
                  label="Base"
                  labelClass="w-10"
                  value={base}
                  items={withCurrent(revisionItems(revs, { value: 'HEAD', label: 'HEAD' }), base)}
                  onChange={(v) => set({ base: v === 'HEAD' ? undefined : v })}
                />
                <Choice
                  label="Head"
                  labelClass="w-10"
                  value={head}
                  items={withCurrent(
                    revisionItems(revs, {
                      value: WORKTREE,
                      label: 'worktree',
                      note: 'uncommitted',
                    }),
                    head,
                  )}
                  onChange={(v) => set({ head: v === WORKTREE ? undefined : v })}
                />
                <Toggle
                  pressed={search.raw ?? false}
                  onPressedChange={(on) => set({ raw: on ? true : undefined })}
                  className={SWITCH}
                >
                  Raw Markdown
                </Toggle>
              </div>
            </SubjectHeader>
            {handoff && <Handoff ws={ws} base={base} />}
            <ChangeBody
              base={base}
              head={head}
              raw={search.raw}
              data={data}
              error={error}
              isPlaceholderData={isPlaceholderData}
            />
          </div>
        }
      />
    </Document>
  );
}

/** The comparison's review, or its failure or pending state while it loads. */
function ChangeBody({
  base,
  head,
  raw,
  data,
  error,
  isPlaceholderData,
}: {
  base: string;
  head: string;
  raw: boolean | undefined;
  data: RenderedDiff | undefined;
  error: Error | null;
  isPlaceholderData: boolean;
}) {
  if (error !== null && data === undefined) {
    return (
      <section className="flex flex-col gap-1.5">
        <p className="t-body">
          Could not compare {base} with {head}.
        </p>
        <ErrorMessage error={error} />
      </section>
    );
  }
  if (data === undefined) {
    return (
      <p className="t-note">
        Comparing {base} with {head}…
      </p>
    );
  }
  return (
    <>
      <Tiers diff={data.report} />
      <section
        aria-label="Review"
        className={clsx(
          'flex flex-col gap-3 p-4 outline-[1.5px] -outline-offset-[1.5px] outline-solid outline-ink',
          isPlaceholderData && 'opacity-60',
        )}
      >
        {raw === true ? (
          <pre className="t-mono-s overflow-x-auto whitespace-pre-wrap">{data.markdown}</pre>
        ) : (
          <MarkdownView markdown={data.markdown} files={driftFiles(data.report)} />
        )}
      </section>
      {(data.report.active_changes ?? []).length > 0 && (
        <section className="flex flex-col gap-3">
          <SectionLabel>Active changes</SectionLabel>
          {(data.report.active_changes ?? []).map((activeChange) => (
            <ChangeEnvelope
              key={activeChange.id}
              change={activeChange}
              unused={data.report.unmatched_waivers}
            />
          ))}
        </section>
      )}
    </>
  );
}

/** Files the drift findings name: the review links them to their edit contract. */
function driftFiles(diff: DiffReport): Set<string> {
  return new Set(diff.drift_findings.flatMap((d) => (d.loc === null ? [] : [d.loc.file])));
}

/** The tiers in review order that have something in them, with their counts: where to look first. */
function Tiers({ diff }: { diff: DiffReport }) {
  const tiers: [string, number][] = [
    ['Breaking', diff.breaking_changes?.length ?? 0],
    ['Contract text', diff.contract_text_changes?.length ?? 0],
    ['Pinned changes', diff.pinned_changes?.length ?? 0],
    ['Active changes', diff.active_changes?.length ?? 0],
    ['Context', diff.context_changes?.length ?? 0],
    ['Semantic', diff.changes.length],
    ['Impacted', diff.impacted_invariants.length + diff.impacted_decisions.length],
    ['Drift', diff.drift_findings.length],
    ['Waived', diff.waived_drift?.length ?? 0],
    ['Unmatched waivers', diff.unmatched_waivers?.length ?? 0],
  ];
  const shown = tiers.filter(([, count]) => count > 0);
  if (shown.length === 0) {
    return null;
  }
  return (
    <Ruled label="Tiers">
      <ul className="flex flex-wrap gap-x-5 gap-y-1">
        {shown.map(([label, count]) => (
          <li key={label} className="flex items-baseline gap-1.5">
            <span className="t-mono">{count}</span>
            <span className="t-label">{label}</span>
          </li>
        ))}
      </ul>
    </Ruled>
  );
}

/** A section set off by a hairline above its label, not a box. */
function Ruled({ label, children }: { label: string; children: ReactNode }) {
  return (
    <section aria-label={label} className="flex flex-col gap-2 border-resting border-t pt-3">
      <SectionLabel>{label}</SectionLabel>
      {children}
    </section>
  );
}

/** The handoff: the check against the same base, its verdict and link. */
function Handoff({ ws, base }: { ws: string; base: string }) {
  const run = { base: base === 'HEAD' ? undefined : base };
  const { data: check, error } = useQuery(checkQuery(ws, run));
  return (
    <Ruled label="Handoff">
      <div className="flex flex-col gap-2">
        {check === undefined ? (
          error !== null && (
            <div className="flex flex-col gap-1.5">
              <p className="t-body">Could not run the check.</p>
              <ErrorMessage error={error} />
            </div>
          )
        ) : (
          <StatusPlate check={check} />
        )}
        <Link
          to="/w/$ws/check"
          params={{ ws }}
          search={(prev) => ({
            ...carried(shellSearch.parse(prev)),
            base: run.base,
          })}
          className="t-strong inline-flex items-center gap-1.5 self-start underline decoration-accent decoration-[1.5px] underline-offset-[3px]"
        >
          Check
          <ArrowRightIcon size={14} aria-hidden />
        </Link>
      </div>
    </Ruled>
  );
}
