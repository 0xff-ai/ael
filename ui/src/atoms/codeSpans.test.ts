import { describe, expect, it } from 'vitest';
import { codeSpans } from './codeSpans';

describe('codeSpans', () => {
  it.each<[string, string, ReturnType<typeof codeSpans>]>([
    [
      'splits backtick-delimited code spans from surrounding text',
      'path `.ael/` changed by `.ael/arch.k` (vs `HEAD`)',
      [
        { code: false, text: 'path ' },
        { code: true, text: '.ael/' },
        { code: false, text: ' changed by ' },
        { code: true, text: '.ael/arch.k' },
        { code: false, text: ' (vs ' },
        { code: true, text: 'HEAD' },
        { code: false, text: ')' },
      ],
    ],
    ['leaves an unpaired backtick as plain text', 'a `b', [{ code: false, text: 'a `b' }]],
    [
      'preserves plain text without backticks',
      'no code here',
      [{ code: false, text: 'no code here' }],
    ],
    [
      'handles leading and trailing code spans',
      '`first` and `last`',
      [
        { code: true, text: 'first' },
        { code: false, text: ' and ' },
        { code: true, text: 'last' },
      ],
    ],
  ])('%s', (_label, input, expected) => {
    expect(codeSpans(input)).toEqual(expected);
  });
});
