import { describe, expect, it } from 'vitest';
import type { PackRow } from './model';
import { blockEnd, declarationLine } from './source';

const FILE = [
  '# bindings', // 1
  'security.Label(ref.component("cli").operation("serve")) {', // 2
  '    sanitizes = [ref.invariant("guard")]', // 3
  '}', // 4
  'security.Label(ref.component("cli").operation("hooks")) {', // 5
  '    sanitizes = [', // 6
  '        ref.invariant("hooks_safe"),', // 7
  '    ]', // 8
  '    note = "a } in a string"', // 9
  '}', // 10
  'work.Milestone("m1") {', // 11
  '}', // 12
];
const row = (over: Partial<PackRow>) =>
  ({ schema: 'security.Label', id: 'hooks', named: false, ...over }) as PackRow;

describe('declarationLine', () => {
  it('trusts a location that opens the record', () => {
    expect(
      declarationLine(
        FILE,
        row({ schema: 'work.Milestone', id: 'm1', named: true, loc: { file: 'f', line: 11 } }),
      ),
    ).toBe(11);
  });

  it('finds an id-less record by schema and target when its location is a file’s first line', () => {
    expect(declarationLine(FILE, row({ loc: { file: 'f', line: 1 } }))).toBe(5);
  });

  it('does not take a neighbour with the same schema for the record', () => {
    expect(declarationLine(FILE, row({ loc: { file: 'f', line: 2 } }))).toBe(5);
    expect(
      declarationLine(FILE, row({ id: 'absent', loc: { file: 'f', line: 2 } })),
    ).toBeUndefined();
  });
});

describe('blockEnd', () => {
  it('balances brackets across lines and ignores brackets in strings', () => {
    expect(blockEnd(FILE, 2)).toBe(4);
    expect(blockEnd(FILE, 5)).toBe(10);
  });
});
