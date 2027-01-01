// `/w/$ws/check?strict&base&rule`: `ael check` as a subject. Strict and the base are controls;
// the verdict, coverage, findings (filterable to one rule, as Jump's rule results land here),
// the active changes and their unused waivers.
import { Toggle } from '@base-ui/react/toggle';
import { keepPreviousData, useQuery } from '@tanstack/react-query';
import { Link } from '@tanstack/react-router';
import { clsx } from 'clsx';
import { checkQuery, revisionsQuery, staticDemo } from '../../ael/api';
import type { CheckReport } from '../../ael/schema';
import type { ShellSearch } from '../../ael/search';
import { shellSearch } from '../../ael/search';
import { ErrorMessage, Mono, SectionLabel } from '../../atoms';
import { Choice } from '../../chrome/Choice';
import { SWITCH } from '../../chrome/controls';
import { ChangeEnvelope, CoverageMeter, DiagnosticList, StatusPlate } from '../../review';
import { Document, DocumentRow, SubjectHeader, useSetSearch } from '../document';
import { revisionItems, withCurrent } from './revisions';

export function CheckSubject({ ws, search }: { ws: string; search: ShellSearch }) {
  const strict = search.strict ?? false;
  const run = staticDemo ? {} : { strict, base: search.base };
  const revs = useQuery({ ...revisionsQuery(ws), enabled: !staticDemo }).data;
  const {
    data: check,
    error,
    isPlaceholderData,
  } = useQuery({
    ...checkQuery(ws, run),
    placeholderData: keepPreviousData,
  });
  const set = useSetSearch();
  return (
    <Document label="Check">
      <DocumentRow
        main={
          <div className="flex flex-col gap-6">
            <SubjectHeader title="Check">
              {!staticDemo && (
                <div className="flex flex-wrap items-center gap-x-5 gap-y-2">
                  <span className="flex items-center">
                    <Toggle
                      pressed={strict}
                      onPressedChange={(on) => set({ strict: on ? true : undefined })}
                      className={SWITCH}
                    >
                      Strict
                    </Toggle>
                  </span>
                  <Choice
                    label="Base"
                    value={search.base ?? ''}
                    items={withCurrent(
                      revisionItems(revs, { value: '', label: 'HEAD' }),
                      search.base ?? '',
                    )}
                    onChange={(v) => set({ base: v === '' ? undefined : v })}
                  />
                </div>
              )}
            </SubjectHeader>
            <CheckBody
              ws={ws}
              check={check}
              error={error}
              isPlaceholderData={isPlaceholderData}
              rule={search.rule}
            />
          </div>
        }
      />
    </Document>
  );
}

function CheckBody({
  ws,
  check,
  error,
  isPlaceholderData,
  rule,
}: {
  ws: string;
  check: CheckReport | undefined;
  error: Error | null;
  isPlaceholderData: boolean;
  rule: string | undefined;
}) {
  if (error !== null && check === undefined) {
    return <ErrorMessage error={error} />;
  }
  if (check === undefined) {
    return <p className="t-note">Running the check…</p>;
  }
  return (
    <div className={clsx('flex flex-col gap-6', isPlaceholderData && 'opacity-60')}>
      <Verdict check={check} />
      <Findings ws={ws} check={check} rule={rule} />
      {check.status === 'evaluated' && check.active_changes.length > 0 && (
        <section className="flex flex-col gap-3">
          <SectionLabel>Active changes</SectionLabel>
          {check.active_changes.map((activeChange) => (
            <ChangeEnvelope
              key={activeChange.id}
              change={activeChange}
              unused={check.unused_waivers}
            />
          ))}
        </section>
      )}
    </div>
  );
}

function Verdict({ check }: { check: CheckReport }) {
  return (
    <section className="flex flex-col gap-3">
      <StatusPlate check={check} />
      {check.status === 'evaluated' && (
        <>
          <CoverageMeter coverage={check.coverage} label={check.coverage_label} />
          {check.total_verifiers !== undefined && (
            <p className="t-body">
              <Mono>
                {check.resolved_verifiers ?? 0}/{check.total_verifiers}
              </Mono>{' '}
              verifiers resolved to code
            </p>
          )}
        </>
      )}
    </section>
  );
}

/** `check` with its diagnostics, and its waivers when evaluated, limited to `rule`. */
function filterCheckByRule(check: CheckReport, rule: string): CheckReport {
  const diagnostics = check.diagnostics.filter((d) => d.rule === rule);
  if (check.status === 'evaluated') {
    return {
      ...check,
      diagnostics,
      waived: check.waived?.filter((w) => w.diagnostic.rule === rule),
    };
  }
  return { ...check, diagnostics };
}

function Findings({ ws, check, rule }: { ws: string; check: CheckReport; rule?: string }) {
  const shown: CheckReport = rule === undefined ? check : filterCheckByRule(check, rule);
  const empty =
    shown.diagnostics.length === 0 &&
    (shown.status !== 'evaluated' || (shown.waived ?? []).length === 0);
  return (
    <section className="flex flex-col gap-3">
      {rule !== undefined && (
        <p className="flex items-center gap-3">
          <span className="t-label">Rule</span>
          <Mono>{rule}</Mono>
          <Link
            to="/w/$ws/check"
            params={{ ws }}
            search={(prev) => ({ ...shellSearch.parse(prev), rule: undefined })}
            className="t-label text-secondary hover:text-ink"
          >
            All rules
          </Link>
        </p>
      )}
      {empty ? (
        <p className="t-body">
          {rule === undefined ? 'No findings.' : 'No findings for this rule.'}
        </p>
      ) : (
        <DiagnosticList check={shown} />
      )}
    </section>
  );
}
