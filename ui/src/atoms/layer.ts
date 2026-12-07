import { type EntityKind, layerOf } from '../ael/keys';
import { TONE } from '../reading/tone';

/** `text-layer-*` for a kind's layer colour (icons draw with currentColor). */
export const layerText = (kind: EntityKind): string => TONE[layerOf(kind)].text;

/** `decoration-layer-*` for underlines in a kind's layer colour. */
export const layerDecoration = (kind: EntityKind): string => TONE[layerOf(kind)].decoration;
