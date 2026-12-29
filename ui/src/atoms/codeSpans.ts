export interface Span {
  code: boolean;
  text: string;
}

/**
 * Engine messages mark identifiers with Markdown backticks. Paired backticks become code
 * spans; an unpaired one stays literal text.
 */
export function codeSpans(text: string): Span[] {
  const parts = text.split('`');
  if (parts.length % 2 === 0) {
    return [{ code: false, text }];
  }
  return parts.map((part, i) => ({ code: i % 2 === 1, text: part })).filter((s) => s.text !== '');
}
