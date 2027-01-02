// What the app calls a field and a relation. Every view that shows one takes its name from here, so
// an entity reads the same in the document, the pane beside it, a hover card and on its own page.
import type { CoreEdgeRel } from './schema';

/** A relation from its source's side: "BGSAVE reads Keyspace". */
const OUTGOING: Record<CoreEdgeRel, string> = {
  scope: 'scoped to',
  assumes: 'assumes',
  parent: 'part of',
  uses: 'uses',
  forbids: 'forbids',
  forbids_per: 'forbids per',
  implements: 'implements',
  satisfies: 'satisfies',
  preserves: 'preserves',
  derived_from: 'derived from',
  transitions: 'transitions',
  owner: 'owned by',
  exposed_on: 'exposed on',
  calls: 'calls',
  reads: 'reads',
  writes: 'writes',
  sanitizes: 'sanitizes',
  triggered_by: 'triggered by',
  recovers: 'recovers',
  steps: 'steps through',
  motivated_by: 'motivated by',
  affects: 'affects',
  through: 'through',
  sides: 'weighs',
};

/** The same relation from its target's side: "Keyspace read by BGSAVE". */
const INCOMING: Record<CoreEdgeRel, string> = {
  scope: 'in scope of',
  assumes: 'assumed by',
  parent: 'parent of',
  uses: 'used by',
  forbids: 'forbidden to',
  forbids_per: 'forbid basis for',
  implements: 'implemented by',
  satisfies: 'satisfied by',
  preserves: 'preserved by',
  derived_from: 'derived into',
  transitions: 'drives',
  owner: 'owns',
  exposed_on: 'exposes',
  calls: 'called by',
  reads: 'read by',
  writes: 'written by',
  sanitizes: 'sanitized by',
  triggered_by: 'triggers',
  recovers: 'recovered by',
  steps: 'step of',
  motivated_by: 'motivates',
  affects: 'affected by',
  through: 'mediates',
  sides: 'traded off in',
};

/** Fields the schema abbreviates. */
const FIELD: Readonly<Record<string, string>> = {
  pre: 'preconditions',
  post: 'postconditions',
};

const isCore = (rel: string): rel is CoreEdgeRel => Object.hasOwn(OUTGOING, rel);

/** An engine name as words: `min_reader_version` is "min reader version". */
export const words = (name: string): string => name.replaceAll('_', ' ');

/** An outgoing relation: "reads", "owned by". An extension's relation keeps the engine's name. */
export const outgoingLabel = (rel: string): string => (isCore(rel) ? OUTGOING[rel] : words(rel));

/** An incoming relation: "read by", "owns". */
export const incomingLabel = (rel: string): string => (isCore(rel) ? INCOMING[rel] : words(rel));

/** A field of an entity's body. One that holds a relation is named as the relation is. */
export const fieldLabel = (field: string): string => FIELD[field] ?? outgoingLabel(field);

/** A label as it is set: "Owned by" for "owned by". */
export const sentenceCase = (label: string): string =>
  label.charAt(0).toUpperCase() + label.slice(1);
