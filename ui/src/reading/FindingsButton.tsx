import { ArrowRightIcon } from '@phosphor-icons/react';
import { clsx } from 'clsx';
import type { Diagnostic, Severity } from '../ael/schema';
import { ruleWords } from './relations';
import { CHIP_TEXT } from './tone';

export interface FindingsSummary {
  /** The most severe finding's severity. */
  tone: Severity;
  /** Distinct rules, in encounter order. */
  rules: Diagnostic['rule'][];
}

export function summarizeFindings(findings: readonly Diagnostic[]): FindingsSummary | undefined {
  if (findings.length === 0) {
    return undefined;
  }
  return {
    tone: findings.some((f) => f.severity === 'error') ? 'error' : 'warning',
    rules: [...new Set(findings.map((f) => f.rule))],
  };
}

export function FindingsButton({
  findings,
  label,
  onOpen,
}: {
  findings: readonly Diagnostic[];
  label: string;
  onOpen?: () => void;
}) {
  const summary = summarizeFindings(findings);
  if (summary === undefined) {
    return null;
  }
  const error = summary.tone === 'error';
  const rules = summary.rules.map(ruleWords);
  return (
    // biome-ignore lint/a11y/useSemanticElements: this group names the entity for the findings button
    <div role="group" aria-label={label} className="flex flex-wrap items-center gap-x-4 gap-y-1.5">
      <div className="flex flex-wrap items-center gap-y-1.5 gap-1.5">
        <button
          type="button"
          aria-label={`${summary.tone}s: ${rules.join(', ')}`}
          aria-pressed={false}
          data-chip="health"
          onClick={onOpen}
          className={clsx(
            'touch-hit relative inline-flex h-5 shrink-0 cursor-pointer items-center gap-1.5 whitespace-nowrap pr-1.5',
            CHIP_TEXT,
            'text-ink transition-colors duration-100',
            error ? 'pl-0' : 'border-[1.5px] border-ink pl-1.5',
            'hover:bg-panel aria-pressed:bg-selection',
          )}
        >
          {error && <span aria-hidden className="hazard h-5 w-2.5 shrink-0" />}
          <span>{rules.length === 1 ? rules[0] : 'rules'}</span>
          <ArrowRightIcon size={12} aria-hidden className="shrink-0 opacity-70" />
        </button>
      </div>
    </div>
  );
}
