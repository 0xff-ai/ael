import type { EntityKind, Layer } from '../ael/keys';
import { layerOf } from '../ael/keys';
import { TONE } from './tone';

const KIND_TITLE: Record<EntityKind, [singular: string, plural: string]> = {
  requirement: ['Requirement', 'Requirements'],
  invariant: ['Invariant', 'Invariants'],
  component: ['Component', 'Components'],
  interface: ['Interface', 'Interfaces'],
  state: ['State', 'States'],
  operation: ['Operation', 'Operations'],
  flow: ['Flow', 'Flows'],
  decision: ['Decision', 'Decisions'],
  tradeoff: ['Tradeoff', 'Tradeoffs'],
  assumption: ['Assumption', 'Assumptions'],
};

/** Sentence-case English name of an entity kind (singular by default, plural when `count !== 1`). */
export const kindLabel = (kind: EntityKind, count = 1): string =>
  KIND_TITLE[kind][count === 1 ? 0 : 1];

/** An entity's kind as its title carries it: "Interface", "External component". */
export const kindText = (kind: EntityKind, external = false): string =>
  external ? `External ${KIND_TITLE[kind][0].toLowerCase()}` : KIND_TITLE[kind][0];

/** Sentence-case English name of a facet. */
export const layerLabel = (layer: Layer): string => layer.charAt(0).toUpperCase() + layer.slice(1);

/** `text-layer-*` for a kind's layer colour (icons draw with currentColor). */
export const layerText = (kind: EntityKind): string => TONE[layerOf(kind)].text;

/** `decoration-layer-*` for underlines in a kind's layer colour. */
export const layerDecoration = (kind: EntityKind): string => TONE[layerOf(kind)].decoration;
