import {
  BarricadeIcon,
  CubeIcon,
  DatabaseIcon,
  FlowArrowIcon,
  GaugeIcon,
  type Icon,
  LightningIcon,
  PlugsConnectedIcon,
  QuestionIcon,
  ScalesIcon,
  ShieldCheckIcon,
  SignpostIcon,
  SlidersHorizontalIcon,
  TargetIcon,
} from '@phosphor-icons/react';
import type { EntityKind } from '../ael/keys';
import { layerText } from './layer';

const ICONS: Record<EntityKind, Icon> = {
  requirement: TargetIcon,
  constraint: BarricadeIcon,
  invariant: ShieldCheckIcon,
  measure: GaugeIcon,
  component: CubeIcon,
  interface: PlugsConnectedIcon,
  state: DatabaseIcon,
  operation: LightningIcon,
  flow: FlowArrowIcon,
  config: SlidersHorizontalIcon,
  decision: SignpostIcon,
  tradeoff: ScalesIcon,
  assumption: QuestionIcon,
};

interface KindIconProps {
  kind: EntityKind;
  size?: 14 | 18 | 22;
  /** Overrides the layer colour (e.g. `text-on-invert` on a current row). */
  className?: string;
}

/** Decorative: the kind is always named in adjacent text, so the icon is aria-hidden. */
export function KindIcon({ kind, size = 14, className }: KindIconProps) {
  const Glyph = ICONS[kind];
  return (
    <Glyph
      size={size}
      weight="regular"
      aria-hidden
      className={`shrink-0 ${className ?? layerText(kind)}`}
      data-kind={kind}
    />
  );
}
