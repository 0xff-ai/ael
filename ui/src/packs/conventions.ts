// The naming conventions a pack's records are read by. A pack schema says which fields it has,
// not which of them is a lifecycle, a rank, a title or a gate; until the schema carries that
// metadata, these field names and value words are the whole of the inference, in this one file.

/** Fields naming a record's place in its lifecycle, in preference order. */
export const LIFECYCLE_FIELDS = ['status', 'state', 'lifecycle', 'phase'] as const;

/** Fields titling a record, in preference order. */
export const TITLE_FIELDS = ['title', 'name'] as const;

/** Fields stating what a record is about, in preference order. */
export const STATEMENT_FIELDS = ['statement', 'objective', 'summary', 'description'] as const;

/** Reference fields naming what a record is about, in preference order: an id-less record's name. */
export const TARGET_FIELDS = ['target', 'targets', 'subject', 'scope'] as const;

/**
 * Built-in packs that keep one mark in every repository, whatever else is installed: their slot,
 * below zero and clear of the ordinal palette. Work is the hi-vis orange diamond (`Glyph`).
 */
export const OWN_SLOTS: Readonly<Record<string, number>> = { work: -1 };

/** Most columns a footprint stripe shows before nested components roll up to their parents. */
export const AXIS_MAX = 14;

/** A rank's values: `p0`, `p1`, `s2`, `sev1`, `3`. Every value of the field must match. */
export const RANK_VALUE = /^[a-z]{0,3}\d+$/;

/** A gate: a condition or reason a record waits on (`blocked_when`, `deferred_reason`). */
export const GATE_FIELD = /_(when|reason)$/;

/** Most distinct values a short token field may have and still be an enum (a facet). */
export const ENUM_MAX = 12;

/** A token, not prose: an enum's value shape. */
export const TOKEN = /^[A-Za-z0-9_.:-]+$/;

/**
 * Where a lifecycle value sits: its glyph's fill, its colour role and its order. Words not
 * listed here keep their first-seen order and the neutral role.
 */
export type Phase = 'progress' | 'open' | 'blocked' | 'proposed' | 'deferred' | 'done' | 'other';

export const PHASE_WORDS: Record<Exclude<Phase, 'other'>, readonly string[]> = {
  progress: ['in_progress', 'doing', 'active', 'started', 'wip'],
  open: ['ready', 'open', 'todo', 'planned', 'accepted'],
  blocked: ['blocked', 'waiting', 'on_hold'],
  proposed: ['proposed', 'draft', 'idea', 'triage', 'new'],
  deferred: ['deferred', 'later', 'parked', 'someday', 'backlog'],
  done: ['done', 'closed', 'resolved', 'shipped', 'complete', 'completed', 'wontfix', 'dropped'],
};

export const PHASE_ORDER: readonly Phase[] = [
  'progress',
  'open',
  'blocked',
  'proposed',
  'deferred',
  'done',
  'other',
];

export function phaseOf(value: string | undefined): Phase {
  if (value === undefined) return 'other';
  const v = value.toLowerCase();
  for (const phase of PHASE_ORDER) {
    if (phase !== 'other' && PHASE_WORDS[phase].includes(v)) return phase;
  }
  return 'other';
}

/** A rank value's number: `p0` → 0. Lower is more urgent. */
export const rankNumber = (value: string): number => Number(/\d+/.exec(value)?.[0] ?? Number.NaN);
