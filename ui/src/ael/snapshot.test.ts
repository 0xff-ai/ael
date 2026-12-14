import { expect, it } from 'vitest';
import { EntitySnapshot, FileSnapshot, SnapshotIndex } from './snapshot';
import { WasmBundle } from './wasm';

const entry = { index: 0, hasSource: true };
const index = { entities: { 'component.queue': 0 }, files: { 'queue.rs': entry } };
const entity = {
  context: {
    markdown: '',
    envelope: {
      entities: [],
      resolved_anchors: [],
      roots: [],
      scope: 'full',
      unresolved_anchors: [],
    },
  },
  essential: [],
  history: {
    entity: { kind: 'component', id: 'queue' },
    git: { status: 'disabled' },
    title: 'Queue',
  },
};
const file = { contract: { corpus_status: 'complete', items: [] } };
const empty = { items: [], limit: 10, offset: 0, total: 0 };
const bundle = {
  graph: { matches: [], query: '', view: 'query' },
  map: {
    components: [],
    corpus_status: 'complete',
    facets: {
      architecture: 0,
      behavior: 0,
      decisions: { ids: [], omitted: 0 },
      flows: { ids: [], omitted: 0 },
      intent: 0,
      reasoning: 0,
      requirements: { ids: [], omitted: 0 },
    },
    local_invariants: 0,
    lock_status: 'missing',
    system: 'Queue',
    total_entities: 0,
    unverified_gaps: 0,
  },
  check: { status: 'readonly_spec_blocked', strict: false, diagnostics: [] },
  scan: {
    build_units: empty,
    cochanges: empty,
    external_imports: empty,
    file_count: 0,
    git: { commits_scanned: 0, disabled: true, git_available: false, shallow: false },
    group_by: 'dir',
    groups: empty,
    has_c_files: false,
    hotspots: empty,
    languages: [],
    manifests: {},
    one_way_edges: empty,
    public_fn_count: 0,
    public_type_count: 0,
    total_lines: 0,
  },
  revisions: { branches: [], commits: [], tags: [] },
  git: { branch: null, dirty: false, head: null },
  anchors: [],
  index,
  entities: [entity],
  files: [file],
  sources: { 'queue.rs': [''] },
};
for (const [name, schema, valid] of [
  ['index', SnapshotIndex, index],
  ['entity', EntitySnapshot, entity],
  ['file', FileSnapshot, file],
  ['bundle', WasmBundle, bundle],
] as const) {
  it(`accepts only known ${name} fields`, () => {
    expect(schema.parse(valid)).toEqual(valid);
    expect(schema.safeParse({ ...valid, extraneous: 42 }).success).toBe(false);
  });
}
it('rejects unknown fields inside file entries', () => {
  expect(
    SnapshotIndex.safeParse({ ...index, files: { 'queue.rs': { ...entry, extraneous: 42 } } })
      .success,
  ).toBe(false);
});
