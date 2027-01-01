import { clsx } from 'clsx';
import type { Layer } from '../ael/keys';
import { TONE } from './tone';

/** A facet's colour, beside its name. */
export const FacetSwatch = ({ facet }: { facet: Layer }) => (
  <span aria-hidden className={clsx('size-[7px] shrink-0', TONE[facet].bg)} />
);
