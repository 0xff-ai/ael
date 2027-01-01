import { clsx } from 'clsx';
import { codeSpans } from './codeSpans';

/**
 * Engine text with its backticked identifiers set in mono; `className` is its type role. Geist Mono
 * runs larger than the text faces, so code sets at 12 in 13px text, as `t-mono` does beside `t-body`.
 */
export function Prose({ text, className = 't-body' }: { text: string; className?: string }) {
  return (
    <span className={clsx(className, '[overflow-wrap:anywhere]')}>
      {codeSpans(text).map((span, i) =>
        span.code ? (
          // biome-ignore lint/suspicious/noArrayIndexKey: spans are positional and never reorder
          <code key={i} className="t-code">
            {span.text}
          </code>
        ) : (
          span.text
        ),
      )}
    </span>
  );
}
