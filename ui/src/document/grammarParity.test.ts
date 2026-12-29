import { readdirSync, readFileSync } from 'node:fs';
import { join, relative } from 'node:path';
import { describe, expect, it } from 'vitest';
import { tokenizeAel } from './aelHighlight';

const repoRoot = join(import.meta.dirname, '../../..');
const schemaRoot = join(repoRoot, 'schema');
const tmLanguage = JSON.parse(
  readFileSync(join(repoRoot, 'editors/textmate/ael.tmLanguage.json'), 'utf8'),
) as {
  repository: Record<string, { match?: string; patterns?: { match?: string }[] }>;
};

function collectSchemaFiles(dir: string): string[] {
  const out: string[] = [];
  for (const entry of readdirSync(dir, { withFileTypes: true })) {
    const full = join(dir, entry.name);
    if (entry.isDirectory()) out.push(...collectSchemaFiles(full));
    else if (entry.name.endsWith('.k')) out.push(full);
  }
  return out.sort();
}

function tmMatches(sample: string, groups: readonly string[]): boolean {
  for (const group of groups) {
    const entry = tmLanguage.repository[group];
    if (entry === undefined) continue;
    const patterns = [
      ...(entry.match === undefined ? [] : [entry.match]),
      ...(entry.patterns ?? []).flatMap((p) => (p.match === undefined ? [] : [p.match])),
    ];
    if (patterns.some((pat) => new RegExp(pat).test(sample))) return true;
  }
  return false;
}

function namespaceForSchemaFile(relPath: string): string {
  if (relPath.startsWith('ael/change/')) return 'change';
  if (relPath.startsWith('ael/impl/')) return 'impl';
  if (relPath.startsWith('packs/security/')) return 'security';
  return 'ael';
}

const files = collectSchemaFiles(schemaRoot);

describe('dual grammar schema parity', () => {
  it('covers every public schema declared under schema/**/*.k in both grammars', () => {
    const missingTm: string[] = [];
    const missingHighlight: string[] = [];

    for (const file of files) {
      const rel = relative(schemaRoot, file).replaceAll('\\', '/');
      // `ael/base.k` declares abstract/type-annotation base schemas (`Ref`, `*Ref`, `Entity`, `Bind`, `Documented`).
      if (rel === 'ael/base.k' || rel === 'ael/ref/ref.k') continue;
      const ns = namespaceForSchemaFile(rel);
      const src = readFileSync(file, 'utf8');
      for (const m of src.matchAll(/^schema ([A-Z][A-Za-z0-9_]*)\b/gm)) {
        const name = m[1] as string;
        const qualified = `${ns}.${name}`;
        if (!tmMatches(qualified, ['declarations', 'relations', 'impl-anchors'])) {
          missingTm.push(qualified);
        }
        const tokens = tokenizeAel(`${qualified} {}`)[0] ?? [];
        const nameTok = tokens.find((t) => t.content === name);
        if (nameTok === undefined || nameTok.color === 'var(--ael-secondary)') {
          missingHighlight.push(qualified);
        }
      }
    }

    expect(missingTm, 'missing in editors/textmate/ael.tmLanguage.json').toEqual([]);
    expect(missingHighlight, 'missing in ui/src/document/aelHighlight.ts').toEqual([]);
  });

  it('covers every ref.* constructor declared in schema/ael/ref/ref.k in both grammars', () => {
    const refSrc = readFileSync(join(schemaRoot, 'ael/ref/ref.k'), 'utf8');
    const missingTm: string[] = [];
    const missingHighlight: string[] = [];

    for (const m of refSrc.matchAll(/^([A-Z][A-Za-z0-9_]*)\s*=\s*lambda\b/gm)) {
      const name = m[1] as string;
      const sample = `ref.${name}("x")`;
      if (!tmMatches(sample, ['refs'])) {
        missingTm.push(`ref.${name}`);
      }
      const tokens = tokenizeAel(sample)[0] ?? [];
      const nameTok = tokens.find((t) => t.content === name);
      if (nameTok === undefined || nameTok.color === 'var(--ael-secondary)') {
        missingHighlight.push(`ref.${name}`);
      }
    }

    expect(missingTm, 'missing ref constructor in TextMate grammar').toEqual([]);
    expect(missingHighlight, 'missing ref constructor in aelHighlight.ts').toEqual([]);
  });

  it('covers all KCL keywords and constants used across schema/**/*.k', () => {
    const kclKeywords = [
      'import',
      'as',
      'schema',
      'rule',
      'check',
      'if',
      'elif',
      'else',
      'for',
      'in',
      'not',
      'and',
      'or',
      'is',
      'lambda',
      'type',
      'all',
      'any',
      'filter',
      'map',
      'mixin',
      'protocol',
      'assert',
    ];
    const kclConstants = ['True', 'False', 'None', 'Undefined'];
    const allSchemaText = files.map((f) => readFileSync(f, 'utf8')).join('\n');

    for (const kw of kclKeywords) {
      if (!new RegExp(`\\b${kw}\\b`).test(allSchemaText)) continue;
      expect(tmMatches(kw, ['imports']), `TextMate missing keyword ${kw}`).toBe(true);
      const tok = tokenizeAel(kw)[0]?.[0];
      expect(tok?.fontStyle, `aelHighlight missing keyword ${kw}`).toBe(2);
    }

    for (const c of kclConstants) {
      if (!new RegExp(`\\b${c}\\b`).test(allSchemaText)) continue;
      expect(tmMatches(c, ['constants']), `TextMate missing constant ${c}`).toBe(true);
      const tok = tokenizeAel(c)[0]?.[0];
      expect(tok?.color, `aelHighlight missing constant ${c}`).toBe(
        'var(--ael-layer-architecture)',
      );
    }
  });

  it('drops retired or nonexistent constructors from the TextMate grammar', () => {
    expect(tmMatches('ael.Side', ['declarations', 'relations'])).toBe(false);
    expect(tmMatches('ael.Change', ['declarations', 'relations'])).toBe(false);
    expect(tmMatches('.state("x")', ['refs'])).toBe(false);
    expect(tmMatches('.operation("x")', ['refs'])).toBe(false);
  });
});
