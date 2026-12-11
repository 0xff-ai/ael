import { describe, expect, it } from 'vitest';
import { dedent } from './SourceSnippet';

describe('dedent', () => {
  it.each<[string, string[], string[]]>([
    [
      'strips the indent every non-blank line shares',
      ['    fn a() {', '        b();', '    }'],
      ['fn a() {', '    b();', '}'],
    ],
    [
      'ignores blank lines when measuring and keeps them',
      ['    a', '', '  ', '    b'],
      ['a', '', '', 'b'],
    ],
    ['leaves unindented lines alone', ['a', '  b'], ['a', '  b']],
  ])('%s', (_label, input, expected) => {
    expect(dedent(input)).toEqual(expected);
  });
});
