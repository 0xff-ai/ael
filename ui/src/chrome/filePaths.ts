// The File explorer's rows and their marks, pure: every file the architecture knows (where its
// entities are declared, what `impl.Bind` anchors and names as verifiers, what the scan read), each
// path once and sorted; which of them Git or the diff has changed; how many findings each has.
import type { GitStatusEntry } from '@pierre/trees';
import { keyOf } from '../ael/keys';
import type { DiffMark } from '../ael/marks';
import type { AgentDiagnostic, RepoScan, ResolvedAnchor, ShowEntityDetail } from '../ael/schema';

/** Characters that make an `impl.Glob` pattern name many files, so it is no row of its own. */
const GLOB_PATTERN = /[*?[\]{}]/;

/** Whether `path` contains glob metacharacters (`*`, `?`, `[`, `]`, `{`, `}`). */
export function isGlobPattern(path: string): boolean {
  return GLOB_PATTERN.test(path);
}

/** Static prefix before the first glob metacharacter, without a trailing slash. */
export function globPrefix(pattern: string): string {
  const at = pattern.search(GLOB_PATTERN);
  return (at === -1 ? pattern : pattern.slice(0, at)).replace(/\/$/, '');
}

/**
 * An exact workspace-relative file path, or null for a directory or an absolute path. Brackets are
 * ordinary characters in one (`app/[id]/page.tsx`): only the caller knows a path from a pattern.
 */
export function filePath(raw: string): string | null {
  const path = raw.trim().replace(/^(\.\/)+/, '');
  if (path === '' || path.endsWith('/') || path.startsWith('/')) return null;
  // A qualified symbol (`crate::module::test`) names code, not a file.
  if (path.includes('::')) return null;
  if (path.split('/').some((part) => part === '' || part === '.' || part === '..')) return null;
  return path;
}

/** A file named by a binding target, or none when the target names symbols or packages. */
function refFiles(r: { kind: string; path?: string; pattern?: string }): string[] {
  if (r.kind === 'file') return r.path === undefined ? [] : [r.path];
  if (r.kind === 'glob') {
    return r.pattern === undefined || isGlobPattern(r.pattern) ? [] : [r.pattern];
  }
  return [];
}

/** The files the graph names: declarations, and the bindings' code and verifiers. */
function graphFiles(details: readonly ShowEntityDetail[]): string[] {
  return details.flatMap((d) => {
    const b = d.impl_binding;
    return [
      ...(d.entity.loc === undefined ? [] : [d.entity.loc.file]),
      ...[...(b?.code ?? []), ...(b?.verifiers ?? [])].flatMap(refFiles),
    ];
  });
}

/** The files the scan read. */
function scanFiles(scan: RepoScan): string[] {
  return [
    ...scan.hotspots.items.map((h) => h.file),
    ...scan.one_way_edges.items.flatMap((e) => e.samples),
    ...(scan.symbols?.items ?? []).map((s) => s.file),
    ...(scan.tests?.items ?? []).flatMap((t) => [t.test_file, ...t.imports_prod]),
  ];
}

/** Every file once, sorted: the graph's, the scan's when it has run, and any `extra`. */
export function workspaceFiles(
  details: readonly ShowEntityDetail[],
  scan?: RepoScan,
  extra: readonly string[] = [],
): string[] {
  const all = [...graphFiles(details), ...(scan === undefined ? [] : scanFiles(scan)), ...extra];
  const out = new Set<string>();
  for (const raw of all) {
    const path = filePath(raw);
    if (path !== null) out.add(path);
  }
  return [...out].sort();
}

/**
 * Status per file: an anchor modified against HEAD marks its file modified; with the diff on, a
 * spec file declaring an added entity is added, one declaring a changed one modified. Only
 * files in `paths` are marked.
 */
export function fileStatuses(
  paths: readonly string[],
  anchors: readonly Pick<ResolvedAnchor, 'file' | 'dirty'>[],
  details: readonly ShowEntityDetail[],
  diff?: ReadonlyMap<string, DiffMark>,
): GitStatusEntry[] {
  const known = new Set(paths);
  const status = new Map<string, GitStatusEntry['status']>();
  for (const a of anchors) if (a.dirty && known.has(a.file)) status.set(a.file, 'modified');
  if (diff !== undefined) {
    for (const d of details) {
      const change = diff.get(keyOf(d.entity.key));
      const file = d.entity.loc?.file;
      if (change === undefined || file === undefined || !known.has(file)) continue;
      if (change === 'added' && !status.has(file)) status.set(file, 'added');
      else status.set(file, 'modified');
    }
  }
  return [...status]
    .sort(([a], [b]) => a.localeCompare(b))
    .map(([path, s]) => ({ path, status: s }));
}

/** Located findings per file. */
export function findingsByFile(
  diagnostics: readonly Pick<AgentDiagnostic, 'loc'>[],
): Map<string, number> {
  const out = new Map<string, number>();
  for (const d of diagnostics) {
    if (d.loc === null) continue;
    out.set(d.loc.file, (out.get(d.loc.file) ?? 0) + 1);
  }
  return out;
}

/** The directories above `path`, outermost first: `a/b/c.rs` has `a` and `a/b`. */
export function ancestorsOf(path: string): string[] {
  const parts = path.split('/').slice(0, -1);
  return parts.map((_, i) => parts.slice(0, i + 1).join('/'));
}
