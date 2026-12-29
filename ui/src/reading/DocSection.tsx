// A section of the reading document: its heading (or, in component order, its lead entity at
// heading size), its items, then its subsections.
import type { ReactNode } from 'react';
import { keyOf } from '../ael/keys';
import type { ShowEntityDetail } from '../ael/schema';
import { Glide } from '../atoms';
import { DOT_RULE } from '../theme/dots';
import type { ItemStyle } from './DocItem';
import { HOSTED } from './DocItem';
import type { Section } from './order';
import { tone } from './tone';

interface ItemContext {
  /** Set when the entity leads its section: the heading level it takes. */
  lead?: 2 | 3 | 4;
  /** True when the enclosing section does not already name this entity's kind. */
  showKind: boolean;
}

interface DocSectionProps {
  section: Section;
  item?: ItemStyle;
  /** A caps label at the end of this section's rule: the enclosing layer, whose own heading it replaces. */
  tag?: string;
  /** 0 for a top-level section. */
  depth?: number;
  renderItem: (detail: ShowEntityDetail, ctx: ItemContext) => ReactNode;
}

/** Element id of a section heading, for jumps. */
const sectionId = (id: string): string => `sec-${id}`;

const level = (depth: number): 2 | 3 | 4 => (depth === 0 ? 2 : depth === 1 ? 3 : 4);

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

function Heading({ section, depth, tag }: { section: Section; depth: number; tag?: string }) {
  const H = depth === 0 ? 'h2' : depth === 1 ? 'h3' : 'h4';
  const kind = section.kind !== undefined;
  return (
    <H className={kind ? 'flex items-baseline gap-3' : 'flex items-baseline gap-2.5'}>
      <Title
        section={section}
        className={depth === 0 && !kind ? 't-caps text-ink' : 't-subtitle'}
      />
      {kind && <Dots section={section} tag={tag} />}
    </H>
  );
}

const AIR_CAPS: [top: string, below: string][] = [
  ['pt-12 first:pt-0', 'gap-1'],
  ['pt-6', 'gap-3'],
  ['pt-6', 'gap-3'],
];

export function DocSection({
  section,
  tag,
  depth = 0,
  item = 'hang',
  renderItem,
}: DocSectionProps) {
  // A layer that opens on a kind heading has no heading row of its own: its
  // name rides on that kind's rule, which the layer colour already ties to it.
  const layerOnRule =
    section.kind === undefined &&
    section.layer !== undefined &&
    section.lead === undefined &&
    section.items.length === 0 &&
    section.sections[0]?.kind !== undefined;
  const [top, below] = AIR_CAPS[Math.min(depth, 2)] ?? ['pt-6', 'gap-3'];
  const items = section.items.length > 0 && (
    <Glide fill="bg-panel" className="flex flex-col gap-5">
      {section.items.map((d) => (
        <div key={keyOf(d.entity.key)}>
          {renderItem(d, {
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
      tag={layerOnRule && i === 0 ? section.title : undefined}
      depth={depth + 1}
      item={item}
      renderItem={renderItem}
    />
  ));
  const heading = layerOnRule ? null : section.lead === undefined ? (
    <Heading section={section} depth={depth} tag={tag} />
  ) : (
    <div className="flex flex-col gap-1">
      {renderItem(section.lead, { lead: level(depth), showKind: true })}
    </div>
  );

  // A lead (component order) owns what follows it: its hosted passages and nested leads sit
  // indented on a rail that drops from its icon, closer together than leads are to each other.
  if (section.lead !== undefined) {
    return (
      <section
        id={sectionId(section.id)}
        aria-label={section.title}
        className={`flex ${JUMP_MARGIN} flex-col gap-4 ${depth === 0 ? 'pt-9 first:pt-0' : 'pt-4'}`}
      >
        {heading}
        {(items !== false || subsections.length > 0) && (
          <div
            className={`relative flex flex-col gap-5 before:absolute before:inset-y-0 before:w-px before:bg-resting before:content-[''] ${HOSTED[item]}`}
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
