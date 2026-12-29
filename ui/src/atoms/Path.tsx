import { clsx } from 'clsx';
import { Fragment } from 'react';
import { pathSegments } from './pathSegments';

/**
 * A file path, glob or Rust item path that wraps only after a separator, never inside a
 * segment (hyphens included); `suffix` (`:12-40`) stays with the last segment. With `soft`, a
 * segment may also wrap after an underscore (long snake_case identifiers). A segment wider
 * than the whole line is the one case that breaks anywhere inside itself. Inherits its type
 * role; `segmentClassName` reaches each segment (underlines do not cross inline blocks).
 */
export function Path({
  path,
  suffix,
  className,
  segmentClassName = '',
  soft = false,
}: {
  path: string;
  suffix?: string;
  className?: string;
  segmentClassName?: string;
  soft?: boolean;
}) {
  const segments = pathSegments(path, suffix);
  const last = segments.length - 1;
  return (
    <span className={className}>
      {segments.map((segment, i) => (
        // biome-ignore lint/suspicious/noArrayIndexKey: segments of one path, in order
        <Fragment key={i}>
          {i > 0 && <wbr />}
          {i === last ? (
            <Tail segment={segment} soft={soft} className={segmentClassName} />
          ) : (
            <span className={clsx(BLOCK, segmentClassName)}>
              {soft ? softBreaks(segment) : segment}
            </span>
          )}
        </Fragment>
      ))}
    </span>
  );
}

/** A segment that wraps only when it is wider than the line. */
const BLOCK = 'inline-block max-w-full [overflow-wrap:anywhere]';

/** Longest run kept inline and unbroken; longer ones are blocks so they can still wrap. */
const TAIL_RUN = 32;

/**
 * The last segment, inline: a line may break after an inline block even before a comma, so
 * the tail is no-wrap runs (split where `soft` allows) that keep what follows on their line.
 */
function Tail({ segment, soft, className }: { segment: string; soft: boolean; className: string }) {
  const runs = soft ? segment.split(/(?<=_)/) : [segment];
  return runs.map((run, i) => (
    // biome-ignore lint/suspicious/noArrayIndexKey: runs of one segment, in order
    <Fragment key={i}>
      {i > 0 && <wbr />}
      <span className={clsx(run.length > TAIL_RUN ? BLOCK : 'whitespace-nowrap', className)}>
        {run}
      </span>
    </Fragment>
  ));
}

/** `a_b_c` with a wrap opportunity after each underscore. */
function softBreaks(segment: string) {
  return segment.split(/(?<=_)/).map((part, i) => (
    // biome-ignore lint/suspicious/noArrayIndexKey: parts of one segment, in order
    <Fragment key={i}>
      {i > 0 && <wbr />}
      {part}
    </Fragment>
  ));
}

/** Tokens at least this long get wrap opportunities; shorter ones never need them. */
const LONG_TOKEN = 20;

/**
 * Prose-like text (a title) whose long identifiers (`SQLITE_DBCONFIG_ENABLE_LOAD_EXTENSION`,
 * `ael_engine::run_check`) may wrap after `_`, `::`, `/` or `.`, so a narrow column never
 * scrolls sideways; spaces wrap as ever.
 */
export function Breakable({ text }: { text: string }) {
  if (!text.split(/\s+/).some((t) => t.length >= LONG_TOKEN)) {
    return text;
  }
  return text.split(/(\s+)/).map((token, i) =>
    token.length < LONG_TOKEN ? (
      token
    ) : (
      // biome-ignore lint/suspicious/noArrayIndexKey: tokens of one text, in order
      <Fragment key={i}>
        {token.split(/(?<=_|::|\/|\.)/).map((part, j) => (
          // biome-ignore lint/suspicious/noArrayIndexKey: parts of one token, in order
          <Fragment key={j}>
            {j > 0 && <wbr />}
            {part}
          </Fragment>
        ))}
      </Fragment>
    ),
  );
}
