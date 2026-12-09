// A section of the reading document: its heading (or, in component order, its lead entity at
// heading size), its items, then its subsections, in one of the SECTION options.
import type { ReactNode } from 'react';
import { keyOf } from '../ael/keys';
import type { ShowEntityDetail } from '../ael/schema';
import { Glide, KindIcon } from '../atoms';
import { DOT_RULE } from '../theme/dots';
import { HOSTED } from './DocItem';
import type { RuleStyle, SectionStyle } from './options';
import type { Section } from './order';
import { tone } from './tone';

interface ItemContext {
  /** Outline number of the entity ("2.1.3"). */
  number: string;
  /** Set when the entity leads its section: the heading level it takes. */
  lead?: 2 | 3 | 4;
  /** True when the enclosing section does not already name this entity's kind. */
  showKind: boolean;
}

interface DocSectionProps {
  section: Section;
  style: SectionStyle;
  rule: RuleStyle;
  /** A caps label at the end of this section's rule: the enclosing layer, whose own heading it replaces. */
  tag?: string;
  /** 0 for a top-level section. */
  depth?: number;
  /** Outline number of the section ("2", "2.1"). */
  number: string;
  /** Row gap between items (the item style's ITEM_GAP). */
  itemGap: string;
  /** Where a lead's hosted passages sit (the item style's HOSTED): indent and rail. */
  hosted?: string;
  renderItem: (detail: ShowEntityDetail, ctx: ItemContext) => ReactNode;
}

/** Element id of a section heading, for jumps. */
const sectionId = (id: string): string => `sec-${id}`;

const level = (depth: number): 2 | 3 | 4 => (depth === 0 ? 2 : depth === 1 ? 3 : 4);

/** Under the breadcrumb: where sticky headings stop. */
const STICKY_TOP = 'top-[calc(var(--page-top)+40px)]';
/** A jump to a section leaves the breadcrumb and a little air above it. */
const JUMP_MARGIN = 'scroll-mt-[calc(var(--page-top)+56px)]';

function Title({ section, className }: { section: Section; className: string }) {
  return (
    <span
      className={`${section.file !== undefined ? 'font-mono! text-[0.8em]!' : ''} ${className}`}
    >
      {section.title}
    </span>
  );
}

/** The dotted rule in the section's layer colour, with the caps tag (a layer name) at its end. */
function Dots({ section, tag }: { section: Section; tag?: string }) {
  const color = tone(section.layer).text;
  return (
    <span className="flex min-w-0 flex-1 items-baseline gap-2">
      <span aria-hidden style={DOT_RULE} className={`min-w-4 flex-1 ${color}`} />
      {tag !== undefined && <span className={`t-caps shrink-0 ${color}`}>{tag}</span>}
    </span>
  );
}

function Heading({
  section,
  style,
  rule,
  depth,
  number,
  tag,
}: {
  section: Section;
  style: SectionStyle;
  rule: RuleStyle;
  depth: number;
  number: string;
  tag?: string;
}) {
  const H = depth === 0 ? 'h2' : depth === 1 ? 'h3' : 'h4';
  const icon = section.kind !== undefined && (
    <KindIcon kind={section.kind} size={depth === 0 ? 18 : 14} />
  );
  // A kind heading carries the rule; the text itself sits in one baseline row.
  const ruled = (className: string, text: ReactNode) => {
    if (section.kind === undefined)
      return <H className={`flex items-baseline gap-2.5 ${className}`}>{text}</H>;
    if (rule === 'run')
      return (
        <H className={`flex items-baseline gap-3 ${className}`}>
          {text}
          <Dots section={section} tag={tag} />
        </H>
      );
    return (
      <H className={`flex flex-col gap-2 ${className}`}>
        {rule === 'over' && <Dots section={section} tag={tag} />}
        <span className="flex items-baseline gap-2.5">{text}</span>
        {rule === 'under' && <Dots section={section} tag={tag} />}
      </H>
    );
  };
  switch (style) {
    case 'caps':
      return depth === 0 && section.kind === undefined
        ? ruled('', <Title section={section} className="t-caps text-ink" />)
        : ruled('', <Title section={section} className="t-subtitle" />);
    case 'sticky':
      return depth === 0
        ? ruled('', <Title section={section} className="t-title" />)
        : ruled(
            `sticky ${STICKY_TOP} z-[5] -mx-10 min-h-9 justify-center bg-ground px-10 py-1.5 max-lg:-mr-4 max-lg:-ml-8 max-lg:pr-4 max-lg:pl-8`,
            <span className="relative flex items-center">
              <span className="absolute right-full mr-2 flex">{icon}</span>
              <Title section={section} className="t-strong" />
            </span>,
          );
    case 'margin':
      return ruled(
        'gap-1.5',
        <span className="flex items-center gap-1.5">
          {depth === 0
            ? section.layer !== undefined && (
                <span aria-hidden className={`size-2 shrink-0 ${tone(section.layer).bg}`} />
              )
            : icon}
          <Title section={section} className="t-caps text-ink" />
        </span>,
      );
    case 'chapter': {
      const type = depth === 0 ? 't-title' : depth === 1 ? 't-subtitle' : 't-strong';
      return ruled(
        '',
        <>
          <span className={`${type} text-tertiary tabular-nums`}>{number}</span>
          <Title section={section} className={type} />
        </>,
      );
    }
  }
}

/** Space above a section's heading and between heading and body, per style and depth. */
const AIR: Record<SectionStyle, [top: string, below: string][]> = {
  caps: [
    ['pt-12 first:pt-0', 'gap-1'],
    ['pt-6', 'gap-3'],
    ['pt-6', 'gap-3'],
  ],
  sticky: [
    ['pt-10 first:pt-6', 'gap-2'],
    ['pt-4', 'gap-2'],
    ['pt-3', 'gap-2'],
  ],
  margin: [
    ['pt-12 first:pt-6', 'gap-3'],
    ['pt-6', 'gap-0'],
    ['pt-4', 'gap-0'],
  ],
  chapter: [
    ['pt-14 first:pt-6', 'gap-2'],
    ['pt-10', 'gap-4'],
    ['pt-6', 'gap-3'],
  ],
};

export function DocSection({
  section,
  style,
  rule,
  tag,
  depth = 0,
  number,
  itemGap,
  hosted = HOSTED.hang,
  renderItem,
}: DocSectionProps) {
  // In the caps style a layer that opens on a kind heading has no heading row of its own: its
  // name rides on that kind's rule, which the layer colour already ties to it.
  const layerOnRule =
    style === 'caps' &&
    section.kind === undefined &&
    section.layer !== undefined &&
    section.lead === undefined &&
    section.items.length === 0 &&
    section.sections[0]?.kind !== undefined;
  const [top, below] = AIR[style][Math.min(depth, 2)] ?? ['pt-6', 'gap-3'];
  const offset = section.lead === undefined ? 1 : 2;
  const items = section.items.length > 0 && (
    <Glide fill="bg-panel" className={`flex flex-col ${itemGap}`}>
      {section.items.map((d, i) => (
        <div key={keyOf(d.entity.key)}>
          {renderItem(d, {
            number: `${number}.${i + offset}`,
            showKind: section.kind !== d.entity.key.kind,
          })}
        </div>
      ))}
    </Glide>
  );
  const subsections = section.sections.map((s, i) => (
    <DocSection
      key={s.id}
      section={s}
      style={style}
      rule={rule}
      tag={layerOnRule && i === 0 ? section.title : undefined}
      depth={depth + 1}
      number={`${number}.${i + 1 + (section.lead === undefined ? 0 : section.items.length + 1)}`}
      itemGap={itemGap}
      hosted={hosted}
      renderItem={renderItem}
    />
  ));
  const heading = layerOnRule ? null : section.lead === undefined ? (
    <Heading section={section} style={style} rule={rule} depth={depth} number={number} tag={tag} />
  ) : (
    <div className="flex flex-col gap-1">
      {style === 'chapter' && <span className="t-caps tabular-nums">{number}</span>}
      {renderItem(section.lead, { number: `${number}.1`, lead: level(depth), showKind: true })}
    </div>
  );

  if (style === 'margin' && (depth > 0 || section.sections.length === 0)) {
    return (
      <section
        id={sectionId(section.id)}
        aria-label={section.title}
        className={`grid ${JUMP_MARGIN} grid-cols-[128px_minmax(0,1fr)] gap-x-6 max-lg:grid-cols-1 max-lg:gap-y-3 ${top}`}
      >
        <div className={`sticky ${STICKY_TOP} self-start pt-1 max-lg:static`}>
          {section.lead === undefined ? (
            <Heading
              section={section}
              style={style}
              rule={rule}
              depth={depth}
              number={number}
              tag={tag}
            />
          ) : (
            <span className="t-caps">{section.lead.entity.key.kind}</span>
          )}
        </div>
        <div className="flex min-w-0 flex-col gap-5">
          {section.lead !== undefined &&
            renderItem(section.lead, {
              number: `${number}.1`,
              lead: level(depth),
              showKind: true,
            })}
          {items}
          {subsections}
        </div>
      </section>
    );
  }

  // A lead (component order) owns what follows it: its hosted passages and nested leads sit
  // indented on a rail that drops from its icon, closer together than leads are to each other.
  if (section.lead !== undefined && style !== 'chapter') {
    return (
      <section
        id={sectionId(section.id)}
        aria-label={section.title}
        className={`flex ${JUMP_MARGIN} flex-col gap-4 ${depth === 0 ? 'pt-9 first:pt-0' : 'pt-4'}`}
      >
        {heading}
        {(items !== false || subsections.length > 0) && (
          <div
            className={`relative flex flex-col gap-5 before:absolute before:inset-y-0 before:w-px before:bg-resting before:content-[''] ${hosted}`}
          >
            {items}
            {subsections}
          </div>
        )}
      </section>
    );
  }

  return (
    <section
      id={sectionId(section.id)}
      aria-label={section.title}
      className={`flex ${JUMP_MARGIN} flex-col ${top} ${below}`}
    >
      {heading}
      {items}
      {subsections.length > 0 && <div className="flex flex-col">{subsections}</div>}
    </section>
  );
}
