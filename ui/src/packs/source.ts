// Where a record is declared in its `.ael` file. The engine's location is trusted when its line
// opens the record's declaration; otherwise (an id-less record compiled from an expression) the
// declaration is found by its schema and target, so the source shown is the record's own.
import type { PackRow } from './model';

const opens = (line: string, row: PackRow): boolean =>
  line.includes(`${row.schema}(`) ||
  line.includes(`${row.schema} (`) ||
  (line.includes(row.schema) && line.includes(row.id));

/** The 1-based line `row` is declared on in `lines`, or undefined when it cannot be told. */
export function declarationLine(lines: readonly string[], row: PackRow): number | undefined {
  const at = row.loc?.line;
  if (at !== undefined && opens(lines[at - 1] ?? '', row)) {
    // An id-less record shares its schema with its neighbours: the target must be on the line.
    if (row.named || (lines[at - 1] ?? '').includes(row.id)) return at;
  }
  const quoted = (l: string) => l.includes(`"${row.id}"`) || l.includes(`'${row.id}'`);
  const i = lines.findIndex((l) => l.includes(row.schema) && quoted(l));
  return i < 0 ? undefined : i + 1;
}

/** The last line of the block opening at `start` (1-based): its brackets balanced. */
export function blockEnd(lines: readonly string[], start: number, max = 80): number {
  let depth = 0;
  let opened = false;
  for (let i = start - 1; i < Math.min(lines.length, start - 1 + max); i++) {
    for (const ch of (lines[i] ?? '').replace(/"(?:[^"\\]|\\.)*"/g, '""')) {
      if (ch === '{' || ch === '(' || ch === '[') {
        depth++;
        opened = true;
      } else if (ch === '}' || ch === ')' || ch === ']') depth--;
    }
    if (opened && depth <= 0) return i + 1;
  }
  return Math.min(lines.length, start + max - 1);
}
