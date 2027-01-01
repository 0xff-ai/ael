// An entity's own `.ael` declaration: its lines and no others, wrapped to the host's width, with its
// references as links and its place in the file over it. A long one opens at its first lines.
import { useQuery } from '@tanstack/react-query';
import { Fragment, useMemo, useState } from 'react';
import { fullSourceQuery } from '../ael/api';
import type { Entity } from '../ael/schema';
import { FileLink, Note, SectionLabel } from '../atoms';
import { useRefHandler } from '../atoms/refContext';
import { analyzeAelLines } from './aelHighlight';
import { grammarOf } from './highlight';
import { useFollowLink, WrappedLine } from './SourceLine';
import { FoldButton, MAX_LINES, useTokens } from './SourceSnippet';
import { declarationRange, lineHash } from './sourceModel';

const ignore = () => {};

/** `loc`: where the declaration starts. */
export function Declaration({ ws, loc }: { ws: string; loc: NonNullable<Entity['loc']> }) {
  const { data, error } = useQuery(fullSourceQuery(ws, loc.file));
  const range = declarationRange(loc.line, data?.lines);
  return (
    <section aria-label=".ael" data-section=".ael" className="flex min-w-0 flex-col gap-2">
      <h3 className="flex flex-wrap items-baseline justify-between gap-x-3">
        <SectionLabel className="first-letter:normal-case">.ael</SectionLabel>
        <FileLink path={loc.file} suffix={`:${loc.line}`} hash={lineHash(range)} />
      </h3>
      {error !== null && <Note>{error.message}</Note>}
      {data !== undefined && (
        <Lines
          ws={ws}
          file={loc.file}
          start={range.start}
          lines={data.lines.slice(range.start - 1, range.end)}
        />
      )}
    </section>
  );
}

function Lines({
  ws,
  file,
  start,
  lines,
}: {
  ws: string;
  file: string;
  start: number;
  lines: readonly string[];
}) {
  const [all, setAll] = useState(false);
  const code = lines.join('\n');
  const tokens = useTokens(grammarOf(file), code);
  const meta = useMemo(() => analyzeAelLines(code.split('\n')), [code]);
  const onLink = useFollowLink(ws, useRefHandler().open ?? ignore);
  const shown = all ? lines : lines.slice(0, MAX_LINES);
  return (
    <div className="flex min-w-0 flex-col gap-1.5">
      <code
        data-highlighted={tokens === undefined ? undefined : 'true'}
        className="t-mono grid grid-cols-[auto_minmax(0,1fr)] gap-x-3 bg-panel px-2 py-1.5"
      >
        {shown.map((text, i) => (
          // biome-ignore lint/suspicious/noArrayIndexKey: a line has no identity but its number
          <Fragment key={i}>
            <span className="t-mono-s select-none row-code text-right">{start + i}</span>
            <span className="min-h-5 min-w-0">
              <WrappedLine text={text} tokens={tokens?.[i]} meta={meta[i]} onLink={onLink} />
            </span>
          </Fragment>
        ))}
      </code>
      {lines.length > MAX_LINES && <FoldButton all={all} onToggle={() => setAll((on) => !on)} />}
    </div>
  );
}
