// Source lines with line numbers, highlighted once the file's grammar has loaded (plain mono
// until then, and for languages the engine does not index). A long range opens at its first 24.
import type { ThemedToken } from '@pierre/highlights/core';
import { useQuery } from '@tanstack/react-query';
import type { CSSProperties } from 'react';
import { Fragment, useEffect, useState } from 'react';
import { sourceQuery } from '../ael/api';
import { Note } from '../atoms';
import type { Grammar } from './highlight';
import { grammarOf, tokenize } from './highlight';

/** The lines a long range opens at. */
export const MAX_LINES = 24;
/** A line, `t-mono`. */
const LINE = 20;

// Shiki font-style flags.
const ITALIC = 1;
const BOLD = 2;

export const tokenStyle = (token: ThemedToken): CSSProperties => ({
  color: token.color,
  fontStyle: (token.fontStyle ?? 0) & ITALIC ? 'italic' : undefined,
  fontWeight: (token.fontStyle ?? 0) & BOLD ? 600 : undefined,
});

/** Whether the lines of `a` are the first lines of `b`. */
const opens = (a: string, b: string): boolean => a === b || b.startsWith(`${a}\n`);

/**
 * Tokens for `code`, or undefined while loading. Showing more or fewer lines of the same code keeps
 * the tokens its lines have; results for other code are dropped.
 */
export function useTokens(grammar: Grammar | undefined, code: string): ThemedToken[][] | undefined {
  const [result, setResult] = useState<{ code: string; tokens: ThemedToken[][] }>();
  useEffect(() => {
    if (grammar === undefined) {
      return;
    }
    let live = true;
    void tokenize(grammar, code)
      .then((tokens) => {
        if (live) {
          setResult({ code, tokens });
        }
      })
      .catch(() => {});
    return () => {
      live = false;
    };
  }, [grammar, code]);
  return result !== undefined && (opens(result.code, code) || opens(code, result.code))
    ? result.tokens
    : undefined;
}

interface SourceLinesProps {
  /** Workspace-relative path; its extension picks the grammar. */
  file: string;
  /** 1-based number of the first line. */
  start: number;
  lines: readonly string[];
}

/** `lines` without the leading whitespace they all share (blank lines aside). */
export function dedent(lines: readonly string[]): string[] {
  const indents = lines.filter((l) => l.trim() !== '').map((l) => l.length - l.trimStart().length);
  const common = indents.length === 0 ? 0 : Math.min(...indents);
  return lines.map((l) => l.slice(Math.min(common, l.length - l.trimStart().length)));
}

/** Lines as given, dedented and numbered from `start`; past the first 24 a control shows the rest. */
export function SourceLines({ file, start, lines }: SourceLinesProps) {
  const [all, setAll] = useState(false);
  const long = lines.length > MAX_LINES;
  const dedented = dedent(lines);
  const shown = long && !all ? dedented.slice(0, MAX_LINES) : dedented;
  const numbered = shown.map((text, i) => ({ n: start + i, text }));
  const tokens = useTokens(grammarOf(file), shown.join('\n'));
  return (
    <figure className="flex min-w-0 flex-col gap-1.5">
      <pre className="overflow-x-auto">
        <code
          data-highlighted={tokens === undefined ? undefined : 'true'}
          className="grid grid-cols-[auto_1fr] gap-x-4"
        >
          {numbered.map(({ n: lineNumber, text }) => (
            <Fragment key={lineNumber}>
              <span className="t-mono-s select-none row-code text-right">{lineNumber}</span>
              <span className="t-mono min-h-5 whitespace-pre">
                {tokens?.[lineNumber - start]?.map((token) => (
                  <span key={token.offset} style={tokenStyle(token)}>
                    {token.content}
                  </span>
                )) ?? text}
              </span>
            </Fragment>
          ))}
        </code>
      </pre>
      {long && <FoldButton all={all} onToggle={() => setAll((on) => !on)} />}
    </figure>
  );
}

/** Shows a long range whole, or its first lines again. */
export function FoldButton({ all, onToggle }: { all: boolean; onToggle: () => void }) {
  return (
    <button
      type="button"
      aria-expanded={all}
      onClick={onToggle}
      className="touch-hit t-label self-start text-secondary underline decoration-resting underline-offset-[3px] hover:text-ink"
    >
      {all ? 'Show fewer lines' : 'Show all lines'}
    </button>
  );
}

/** Fetches `file` lines `start`..`end` (1-based, inclusive) from the workspace, their room kept. */
export function SourceSnippet({
  ws,
  file,
  start,
  end,
}: {
  ws: string;
  file: string;
  start: number;
  end: number;
}) {
  const { data, error } = useQuery(sourceQuery(ws, file, start, end));
  if (error !== null) {
    return <Note>{error.message}</Note>;
  }
  if (data === undefined) {
    return <div style={{ height: Math.min(end - start + 1, MAX_LINES) * LINE }} />;
  }
  return <SourceLines file={data.file} start={data.start} lines={data.lines} />;
}
