// Every present field belongs to exactly one list, inline or folded.
import type { EntityKind } from '../ael/keys';
import type { ShowEntityDetail } from '../ael/schema';
import { bodyOf } from '../ael/schema';
import type { Density } from '../document/fields';
import {
  classifyFields,
  DENSITY,
  fieldLabel,
  inlineAt,
  isEmptyValue,
  KIND_SPEC,
} from '../document/fields';
import type { RelGroup } from './relations';
import { relationGroups } from './relations';

/** `body.<field>` or one of the generic fields in FIELD_ORDER. */
export type FieldId = string;

/** Fields every kind may have besides its body fields, in passage order around them. */
const FIELD_ORDER = [
  'statement',
  'description',
  'rationale',
  'diagram',
  'extra',
  'relations.out',
  'relations.in',
  'affected',
  'code',
  'security',
  'provenance',
  'id',
] as const;

/** Body fields a diagram draws: they are one `diagram` field, placed together. */
const DIAGRAMMED: Partial<Record<EntityKind, ReadonlySet<string>>> = {
  state: new Set(['phases', 'transitions']),
  flow: new Set(['steps', 'triggered_by', 'recovers']),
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
  affected: 'full',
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
  affected: 'decisions',
  code: 'code',
  security: 'trust',
  provenance: 'history',
  id: 'id',
};

const kindFieldCache = new Map<EntityKind, FieldDef[]>();

/** Every field an entity of `kind` can have, in passage order. */
export function kindFields(kind: EntityKind): FieldDef[] {
  const cached = kindFieldCache.get(kind);
  if (cached !== undefined) {
    return cached;
  }
  const densities: Readonly<Record<string, Density>> = DENSITY[kind];
  const body = Object.keys(KIND_SPEC[kind].shape).filter((f) => !DIAGRAMMED[kind]?.has(f));
  const bodyDefs = (keep: (f: string) => boolean): FieldDef[] =>
    body.filter(keep).map((f) => bodyDef(f, densities[f] ?? 'full'));
  // `holds_in` qualifies the statement, so it follows it.
  const qualifies = (f: string): boolean => f === 'holds_in';
  const prose: ReadonlySet<string> = new Set(PROSE);
  const def = (id: (typeof FIELD_ORDER)[number]): FieldDef => ({
    id,
    label: id === 'diagram' ? (DIAGRAM_NAME[kind] ?? 'diagram') : GENERIC_LABEL[id],
    density: GENERIC_DENSITY[id],
  });
  const fields: FieldDef[] = [
    def('statement'),
    ...bodyDefs(qualifies),
    ...PROSE.filter((f) => f !== 'statement').map(def),
    ...bodyDefs((f) => !qualifies(f)),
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

const bodyDef = (field: string, density: Density): FieldDef => ({
  id: `body.${field}`,
  label: bodyLabel(field),
  density,
});

/** The passage field an entity's relation group belongs to. */
export function fieldOfGroup(detail: ShowEntityDetail, group: RelGroup): FieldId {
  if (group.dir === 'in') {
    return group.rel === 'affects' ? 'affected' : 'relations.in';
  }
  const { kind, spec } = bodyOf(detail.entity.body);
  const body: Readonly<Record<string, unknown>> = spec;
  if (!isEmptyValue(body[group.rel])) {
    return bodyFieldId(kind, group.rel);
  }
  if (!isEmptyValue(detail.entity.extra?.[group.rel])) {
    return 'extra';
  }
  return 'relations.out';
}

/** The fields `detail` has a value for, in its kind's passage order. */
export function presentFields(detail: ShowEntityDetail): FieldId[] {
  return presentDefinitions(detail, relationGroups(detail)).map((f) => f.id);
}

function presentDefinitions(detail: ShowEntityDetail, groups: RelGroup[]): FieldDef[] {
  const { entity } = detail;
  const kind = entity.key.kind;
  const sheet = classifyFields(entity);
  const present = new Set<FieldId>(['id']);
  for (const proseField of PROSE) {
    if (!isEmptyValue(entity[proseField])) {
      present.add(proseField);
    }
  }
  for (const field of [
    ...sheet.heading,
    ...sheet.prose.map((p) => p.field),
    ...sheet.table.map((r) => r.field),
    ...sheet.section,
  ]) {
    present.add(bodyFieldId(kind, field));
  }
  if (kind === 'operation') {
    const { spec } = bodyOf(entity.body);
    const body: Readonly<Record<string, unknown>> = spec;
    if (BLAST.some((f) => !isEmptyValue(body[f]))) {
      present.add('diagram');
    }
  }
  if (sheet.extra.length > 0) {
    present.add('extra');
  }
  for (const group of groups) {
    const fieldId = fieldOfGroup(detail, group);
    if (fieldId === 'relations.out' || fieldId === 'relations.in' || fieldId === 'affected') {
      present.add(fieldId);
    }
  }
  const code = detail.impl_binding;
  if (code !== undefined && [code.code, code.verifiers, code.gaps].some((v) => !isEmptyValue(v))) {
    present.add('code');
  }
  const trust = detail.security_binding;
  if (
    trust !== undefined &&
    [trust.privilege, trust.integrity, trust.confidentiality, trust.sanitizes].some(
      (v) => !isEmptyValue(v),
    )
  ) {
    present.add('security');
  }
  if (entity.loc !== undefined) {
    present.add('provenance');
  }
  return kindFields(kind).filter((f) => present.has(f.id));
}

interface Block {
  field: FieldId;
  label: string;
}

interface FoldedGroup {
  field: FieldId;
  /** For relation fields: the relation groups folded here. */
  groups: RelGroup[];
}

function folded(detail: ShowEntityDetail, field: FieldId, groups: RelGroup[]): FoldedGroup {
  return { field, groups: groups.filter((g) => fieldOfGroup(detail, g) === field) };
}

export interface Passage {
  inline: Block[];
  folded: FoldedGroup[];
}

export function passage(detail: ShowEntityDetail, density: Density): Passage {
  const groups = relationGroups(detail);
  const out: Passage = { inline: [], folded: [] };
  for (const fieldDef of presentDefinitions(detail, groups)) {
    if (fieldDef.id !== 'id' && inlineAt(fieldDef.density, density)) {
      out.inline.push({ field: fieldDef.id, label: fieldDef.label });
    } else {
      out.folded.push(folded(detail, fieldDef.id, groups));
    }
  }
  return out;
}
