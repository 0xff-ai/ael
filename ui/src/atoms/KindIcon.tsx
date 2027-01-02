import type { Icon } from '@phosphor-icons/react';
import {
  CubeIcon,
  CubeTransparentIcon,
  DatabaseIcon,
  FlowArrowIcon,
  LightningIcon,
  PlugsConnectedIcon,
  QuestionIcon,
  ScalesIcon,
  ShieldCheckIcon,
  SignpostIcon,
  TargetIcon,
} from '@phosphor-icons/react';
import { clsx } from 'clsx';
import type { EntityKind } from '../ael/keys';
import { layerText } from './layer';

const ICONS: Record<EntityKind, Icon> = {
  requirement: TargetIcon,
  invariant: ShieldCheckIcon,
  component: CubeIcon,
  extern: CubeTransparentIcon,
  interface: PlugsConnectedIcon,
  state: DatabaseIcon,
  operation: LightningIcon,
  flow: FlowArrowIcon,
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
      className={clsx('shrink-0', className ?? layerText(kind))}
      data-kind={kind}
    />
  );
}
