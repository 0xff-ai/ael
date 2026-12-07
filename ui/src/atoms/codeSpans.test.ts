import { describe, expect, it } from 'vitest';
import { CheckReport } from '../ael/schema';
import { fixture } from '../testing/live';
import { codeSpans } from './codeSpans';

describe('codeSpans', () => {
  it('splits engine prose on backticks into text and code', () => {
    const r = fixture('scenarios/readonly-spec/check.json', CheckReport);
    const message = r.diagnostics.find((d) => d.rule === 'model/readonly-spec')?.message ?? '';
    expect(codeSpans(message)).toEqual([
      { code: false, text: 'read-only ' },
      { code: true, text: '.ael/' },
      { code: false, text: ' specification violated by ' },
      { code: true, text: '.ael/arch.k' },
      { code: false, text: ' (relative to ' },
      { code: true, text: 'HEAD' },
      { code: false, text: ')' },
    ]);
  });

  it('leaves an unpaired backtick as text', () => {
    expect(codeSpans('a `b')).toEqual([{ code: false, text: 'a `b' }]);
  });
});
