import { readdirSync, readFileSync } from 'node:fs';
import { join } from 'node:path';
import { describe, expect, it } from 'vitest';
import { tokenizeAel } from './aelHighlight';

const repoRoot = join(import.meta.dirname, '../../..');
const schemaRoot = join(repoRoot, 'schema');

function namespaceForSchemaFile(relPath: string): string {
  if (relPath.startsWith('ael/change/')) {
    return 'change';
  }
  if (relPath.startsWith('ael/impl/')) {
    return 'impl';
  }
  if (relPath.startsWith('packs/security/')) {
    return 'security';
  }
  return 'ael';
}

function isHighlighted(sample: string, tokenContent: string): boolean {
  const tokens = tokenizeAel(sample)[0] ?? [];
  const tok = tokens.find((t) => t.content === tokenContent);
  return tok !== undefined && tok.color !== 'var(--ael-secondary)';
}

const files = readdirSync(schemaRoot, { recursive: true, encoding: 'utf8' })
  .filter((rel) => rel.endsWith('.k'))
  .map((rel) => rel.replaceAll('\\', '/'))
  .sort();

describe('AEL TextMate grammar schema coverage', () => {
  it('highlights every public schema declared under schema/**/*.k', () => {
    const missing: string[] = [];

    for (const rel of files) {
      // `ael/base.k` declares abstract/type-annotation base schemas (`Ref`, `*Ref`, `Entity`, `Bind`, `Documented`).
      if (rel === 'ael/base.k' || rel === 'ael/ref/ref.k') {
        continue;
      }
      const ns = namespaceForSchemaFile(rel);
      const src = readFileSync(join(schemaRoot, rel), 'utf8');
      for (const match of src.matchAll(/^schema ([A-Z][A-Za-z0-9_]*)\b/gm)) {
        const name = match[1] as string;
        const qualified = `${ns}.${name}`;
        if (!isHighlighted(`${qualified} {}`, name)) {
          missing.push(qualified);
        }
      }
    }

    expect(missing, 'missing in editors/textmate/ael.tmLanguage.json').toEqual([]);
  });

  it('highlights every ref.* constructor declared in schema/ael/ref/ref.k', () => {
    const refSrc = readFileSync(join(schemaRoot, 'ael/ref/ref.k'), 'utf8');
    const missing: string[] = [];

    for (const match of refSrc.matchAll(/^([A-Z][A-Za-z0-9_]*)\s*=\s*lambda\b/gm)) {
      const name = match[1] as string;
      if (!isHighlighted(`ref.${name}("x")`, name)) {
        missing.push(`ref.${name}`);
      }
    }

    expect(missing, 'missing ref constructor in editors/textmate/ael.tmLanguage.json').toEqual([]);
  });

  it('does not highlight retired or nonexistent constructors', () => {
    expect(isHighlighted('ael.Side {}', 'Side')).toBe(false);
    expect(isHighlighted('ael.Change {}', 'Change')).toBe(false);
    expect(isHighlighted('ref.state("x")', 'state')).toBe(false);
    expect(isHighlighted('ref.operation("x")', 'operation')).toBe(false);
  });
});
