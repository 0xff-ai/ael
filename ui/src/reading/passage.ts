// An entity as a passage of the reading document. Every piece of an entity's content is a
// FIELD; a placement says, per kind, which fields are written into the document (`inline`) and
// which the passage leaves to its chips and the inspector (`folded`). The inspector always shows
// every field. `passage` is total: each field the entity has lands in exactly one list.
import type { EntityKind } from '../ael/keys';
import { bodyOf, type ShowEntityDetail } from '../ael/schema';
import {
  classifyFields,
  DENSITY,
  type Density,
  fieldLabel,
  inlineAt,
  isEmptyValue,
  KIND_SPEC,
} from '../document/fields';
import { type RelGroup, relationGroups } from './relations';

/** `body.<field>` or one of the generic fields in FIELD_ORDER. */
export type FieldId = string;
export type Place = 'inline' | 'folded';
/** Per kind, the place of each of the kind's fields. */
export type Placement = Readonly<Record<EntityKind, Readonly<Record<FieldId, Place>>>>;

/** Fields every kind may have besides its body fields, in passage order around them. */
export const FIELD_ORDER = [
  'statement',
  'description',
  'rationale',
  'diagram',
  'extra',
  'relations.out',
  'relations.in',
  'governed',
  'code',
  'security',
  'provenance',
  'id',
] as const;

/** Body fields a diagram draws: they are one `diagram` field, placed together. */
const DIAGRAMMED: Partial<Record<EntityKind, ReadonlySet<string>>> = {
  state: new Set(['phases', 'transitions']),
  flow: new Set(['steps', 'trigger', 'watches', 'recovers']),
  tradeoff: new Set(['sides', 'via']),
};

/** Operations get a blast radius drawn from these fields (which stay fields of their own). */
const BLAST = ['reads', 'writes', 'calls'] as const;

const DIAGRAM_NAME: Partial<Record<EntityKind, string>> = {
  state: 'state rail',
  flow: 'flow line',
  tradeoff: 'tradeoff beam',
  operation: 'blast radius',
};

/** The prose every entity carries: written in words, before its body fields. */
const PROSE = ['statement', 'description', 'rationale'] as const;

/** The density of each generic field: the statement is the headline, the prose is words. */
const GENERIC_DENSITY: Record<(typeof FIELD_ORDER)[number], Density> = {
  statement: 'headline',
  description: 'prose',
  rationale: 'prose',
  diagram: 'full',
  extra: 'full',
  'relations.out': 'full',
  'relations.in': 'full',
  governed: 'full',
  code: 'full',
  security: 'full',
  provenance: 'full',
  id: 'full',
};

/** The passage field a body field belongs to. */
export const bodyFieldId = (kind: EntityKind, field: string): FieldId =>
  DIAGRAMMED[kind]?.has(field) ? 'diagram' : `body.${field}`;

interface FieldDef {
  id: FieldId;
  label: string;
  /** The least density that writes the field inline (`DENSITY` for body fields). */
  density: Density;
}

const GENERIC_LABEL: Record<(typeof FIELD_ORDER)[number], string> = {
  statement: 'statement',
  description: 'description',
  rationale: 'rationale',
  diagram: 'diagram',
  extra: 'extension fields',
  'relations.out': 'other relations',
  'relations.in': 'referenced by',
  governed: 'decisions',
  code: 'code',
  security: 'trust',
  provenance: 'history',
  id: 'id and aliases',
};

const kindFieldCache = new Map<EntityKind, FieldDef[]>();

/** Every field an entity of `kind` can have, in passage order. */
export function kindFields(kind: EntityKind): FieldDef[] {
  const cached = kindFieldCache.get(kind);
  if (cached !== undefined) return cached;
  const densities: Readonly<Record<string, Density>> = DENSITY[kind];
  const body = Object.keys(KIND_SPEC[kind].shape).filter((f) => !DIAGRAMMED[kind]?.has(f));
  const prose: ReadonlySet<string> = new Set(PROSE);
  const def = (id: (typeof FIELD_ORDER)[number]): FieldDef => ({
    id,
    label: id === 'diagram' ? (DIAGRAM_NAME[kind] ?? 'diagram') : GENERIC_LABEL[id],
    density: GENERIC_DENSITY[id],
  });
  const fields: FieldDef[] = [
    ...PROSE.map(def),
    ...body.map((f) => bodyDef(f, densities[f] ?? 'full')),
    ...(DIAGRAM_NAME[kind] === undefined ? [] : [def('diagram')]),
    ...FIELD_ORDER.filter((f) => !prose.has(f) && f !== 'diagram').map(def),
  ];
  kindFieldCache.set(kind, fields);
  return fields;
}

/** Engine field names that read badly as labels. */
const BODY_LABEL: Readonly<Record<string, string>> = {
  pre: 'preconditions',
  post: 'postconditions',
  if_broken: 'if broken',
};

/** The label of a body field in the document, the inspector and the settings. */
export const bodyLabel = (field: string): string => BODY_LABEL[field] ?? fieldLabel(field);

const bodyDef = (f: string, density: Density): FieldDef => ({
  id: `body.${f}`,
  label: bodyLabel(f),
  density,
});

/** The passage field an entity's relation group belongs to. */
export function fieldOfGroup(d: ShowEntityDetail, g: RelGroup): FieldId {
  if (g.dir === 'in') return g.rel === 'governs' ? 'governed' : 'relations.in';
  const { kind, spec } = bodyOf(d.entity.body);
  const body: Readonly<Record<string, unknown>> = spec;
  if (!isEmptyValue(body[g.rel])) return bodyFieldId(kind, g.rel);
  if (!isEmptyValue(d.entity.extra?.[g.rel])) return 'extra';
  return 'relations.out';
}

/** The fields `d` has a value for, in its kind's passage order. */
export function presentFields(d: ShowEntityDetail): FieldId[] {
  const { entity } = d;
  const kind = entity.key.kind;
  const sheet = classifyFields(entity);
  const present = new Set<FieldId>(['id']);
  for (const f of PROSE) if (!isEmptyValue(entity[f])) present.add(f);
  for (const f of [
    ...sheet.prose.map((p) => p.field),
    ...sheet.table.map((r) => r.field),
    ...sheet.section,
  ]) {
    present.add(bodyFieldId(kind, f));
  }
  if (kind === 'operation') {
    const { spec } = bodyOf(entity.body);
    const body: Readonly<Record<string, unknown>> = spec;
    if (BLAST.some((f) => !isEmptyValue(body[f]))) present.add('diagram');
  }
  if (sheet.extra.length > 0) present.add('extra');
  for (const g of relationGroups(d)) {
    const f = fieldOfGroup(d, g);
    if (f === 'relations.out' || f === 'relations.in' || f === 'governed') present.add(f);
  }
  const code = d.impl_binding;
  if (
    code !== undefined &&
    [code.code, code.owns, code.verified_by].some((v) => !isEmptyValue(v))
  ) {
    present.add('code');
  }
  const trust = d.security_binding;
  if (
    trust !== undefined &&
    [trust.privilege, trust.integrity, trust.confidentiality, trust.sanitizes].some(
      (v) => !isEmptyValue(v),
    )
  ) {
    present.add('security');
  }
  if (entity.loc !== undefined) present.add('provenance');
  return kindFields(kind)
    .map((f) => f.id)
    .filter((id) => present.has(id));
}

interface Block {
  field: FieldId;
  label: string;
}

interface FoldedGroup {
  field: FieldId;
  /** For relation fields: the relation groups folded here (the chips). */
  groups: RelGroup[];
}

function folded(d: ShowEntityDetail, field: FieldId, groups: RelGroup[]): FoldedGroup {
  return { field, groups: groups.filter((g) => fieldOfGroup(d, g) === field) };
}

export interface Passage {
  inline: Block[];
  folded: FoldedGroup[];
}

export function passage(d: ShowEntityDetail, placement: Placement): Passage {
  const kind = d.entity.key.kind;
  const places = placement[kind];
  const labels = new Map(kindFields(kind).map((f) => [f.id, f.label]));
  const groups = relationGroups(d);
  const out: Passage = { inline: [], folded: [] };
  for (const field of presentFields(d)) {
    if ((places[field] ?? 'folded') === 'inline')
      out.inline.push({ field, label: labels.get(field) ?? field });
    else out.folded.push(folded(d, field, groups));
  }
  return out;
}

export function placementOf(preset: Density): Placement {
  const place = (f: FieldDef): Place => {
    // Ids are for the inspector; a preset never puts them in the document (an edit can).
    if (f.id === 'id') return 'folded';
    return inlineAt(f.density, preset) ? 'inline' : 'folded';
  };
  return perKind((kind) => Object.fromEntries(kindFields(kind).map((f) => [f.id, place(f)])));
}

/** A value for every kind. */
const perKind = <T>(f: (kind: EntityKind) => T): Record<EntityKind, T> => ({
  requirement: f('requirement'),
  constraint: f('constraint'),
  invariant: f('invariant'),
  measure: f('measure'),
  component: f('component'),
  interface: f('interface'),
  state: f('state'),
  operation: f('operation'),
  flow: f('flow'),
  config: f('config'),
  decision: f('decision'),
  tradeoff: f('tradeoff'),
  assumption: f('assumption'),
});
