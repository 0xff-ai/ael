// The design options of the reading view: one registry per option set, and the combination the
// view opens with.
import { z } from 'zod';
import { CONTENTS } from './chips';
import { ORDERS } from './order';

const CHIP_STYLES = [
  'hairline',
  'tint',
  'solid',
  'ink',
  'ticket',
  'strip',
  'pill',
  'caps',
  'tab',
  'stamp',
  'prose',
] as const;
export type ChipStyle = (typeof CHIP_STYLES)[number];

/** What a chip ends with: an arrow toward where it leads, or nothing. */
const CHIP_ARROWS = ['right', 'dir', 'none'] as const;
export type ChipArrow = (typeof CHIP_ARROWS)[number];

const ITEM_STYLES = ['hang', 'bullet', 'hanging', 'runin', 'numbered', 'plain'] as const;
export type ItemStyle = (typeof ITEM_STYLES)[number];

const MARKS = ['band', 'invert'] as const;
export type SelectionMark = (typeof MARKS)[number];

const SECTION_STYLES = ['caps', 'sticky', 'margin', 'chapter'] as const;
export type SectionStyle = (typeof SECTION_STYLES)[number];

/** Where a kind heading's dotted rule (the sidemap's dots, in the layer colour) runs. */
const RULE_STYLES = ['run', 'under', 'over'] as const;
export type RuleStyle = (typeof RULE_STYLES)[number];

/** The design combination the view opens with. */
export const DESIGN_DEFAULTS = {
  order: 'layer',
  chip: 'tint',
  cnt: 'verb',
  arr: 'right',
  item: 'hang',
  mark: 'band',
  sec: 'caps',
  rule: 'run',
} as const;

const option = <T extends readonly [string, ...string[]]>(values: T, fallback: T[number]) =>
  z.enum(values).default(fallback).catch(fallback);

/** The design options. Unknown values fall back. */
export const Design = z.object({
  order: option(ORDERS, DESIGN_DEFAULTS.order),
  chip: option(CHIP_STYLES, DESIGN_DEFAULTS.chip),
  cnt: option(CONTENTS, DESIGN_DEFAULTS.cnt),
  arr: option(CHIP_ARROWS, DESIGN_DEFAULTS.arr),
  item: option(ITEM_STYLES, DESIGN_DEFAULTS.item),
  mark: option(MARKS, DESIGN_DEFAULTS.mark),
  sec: option(SECTION_STYLES, DESIGN_DEFAULTS.sec),
  rule: option(RULE_STYLES, DESIGN_DEFAULTS.rule),
});
export type Design = z.output<typeof Design>;
