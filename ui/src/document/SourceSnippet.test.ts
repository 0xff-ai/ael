import { describe, expect, it } from 'vitest';
import { dedent } from './SourceSnippet';

describe('dedent', () => {
  it('strips the indent every non-blank line shares', () => {
    expect(dedent(['    fn a() {', '        b();', '    }'])).toEqual([
      'fn a() {',
      '    b();',
      '}',
    ]);
  });

  it('ignores blank lines when measuring and keeps them', () => {
    expect(dedent(['    a', '', '  ', '    b'])).toEqual(['a', '', '', 'b']);
  });

  it('leaves unindented lines alone', () => {
    expect(dedent(['a', '  b'])).toEqual(['a', '  b']);
  });
});
