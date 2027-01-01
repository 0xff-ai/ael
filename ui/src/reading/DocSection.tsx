// A section of the reading document: its heading (or, in component order, its lead entity at
// heading size), its items, then its subsections.
import { clsx } from 'clsx';
import type { ReactNode } from 'react';
import { keyOf } from '../ael/keys';
import type { ShowEntityDetail } from '../ael/schema';
import { Glide } from '../atoms';
import { DOT_RULE } from '../theme/dots';
import type { ItemStyle } from './DocItem';
import { HOSTED, JUMP_MARGIN } from './DocItem';
import type { Section } from './order';
import { tone } from './tone';

interface ItemContext {
  /** Set when the entity leads its section: the heading level it takes. */
  lead?: 2 | 3 | 4;
  /** True when neither its section nor its place as a component names this entity's kind. */
  showKind: boolean;
}

interface DocSectionProps {
  section: Section;
  item?: ItemStyle;
  /** A section label at the end of this section's rule: the enclosing layer, whose own heading it replaces. */
  tag?: string;
  /** 0 for a top-level section. */
  depth?: number;
  renderItem: (detail: ShowEntityDetail, ctx: ItemContext) => ReactNode;
}

/** Element id of a section, for jumps. */
export const sectionId = (id: string): string => `sec-${id}`;

const level = (depth: number): 2 | 3 | 4 => ([2, 3] as const)[depth] ?? 4;

function Title({ section, className }: { section: Section; className: string }) {
  return (
    <span className={section.file === undefined ? className : 't-subtitle-mono'}>
      {section.title}
    </span>
  );
}

/** The dotted rule in the section's layer colour, with the tag (a layer name) at its end. */
function Dots({ section, tag }: { section: Section; tag?: string }) {
  const color = tone(section.layer).text;
  return (
    <span className="flex min-w-0 flex-1 items-baseline gap-2">
      <span aria-hidden style={DOT_RULE} className={clsx('min-w-4 flex-1', color)} />
      {tag !== undefined && <span className={clsx('t-section shrink-0', color)}>{tag}</span>}
    </span>
  );
}

function Heading({ section, depth, tag }: { section: Section; depth: number; tag?: string }) {
  const HeadingTag = `h${level(depth)}` as const;
  const kind = section.kind !== undefined;
  return (
    <HeadingTag className={kind ? 'flex items-baseline gap-3' : 'flex items-baseline gap-2.5'}>
      <Title
        section={section}
        className={depth === 0 && !kind ? 't-section text-ink' : 't-subtitle'}
      />
      {kind && <Dots section={section} tag={tag} />}
    </HeadingTag>
  );
}

/** The heading row of a section: its title row, or for a lead its entity at heading size. */
function sectionHeading(
  section: Section,
  depth: number,
  tag: string | undefined,
  renderItem: DocSectionProps['renderItem'],
): ReactNode {
  if (section.lead === undefined) {
    return <Heading section={section} depth={depth} tag={tag} />;
  }
  return (
    <div className="flex flex-col gap-1">
      {renderItem(section.lead, { lead: level(depth), showKind: false })}
    </div>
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
  const [air, below] = AIR_CAPS[Math.min(depth, 2)] ?? ['pt-6', 'gap-3'];
  // The heading a layer's name rides on stands where the layer's own would.
  const top = tag === undefined ? air : '';
  const items = section.items.length > 0 && (
    <Glide fill="bg-panel" className="flex flex-col gap-5">
      {section.items.map((detail) => (
        <div key={keyOf(detail.entity.key)}>
          {renderItem(detail, {
            showKind: section.kind !== detail.entity.key.kind,
          })}
        </div>
      ))}
    </Glide>
  );
  const subsections = section.sections.map((subsection, i) => (
    <DocSection
      key={subsection.id}
      section={subsection}
      tag={layerOnRule && i === 0 ? section.title : undefined}
      depth={depth + 1}
      item={item}
      renderItem={renderItem}
    />
  ));
  const heading = layerOnRule ? null : sectionHeading(section, depth, tag, renderItem);

  // A lead (component order) owns what follows it: its hosted passages and nested leads sit
  // indented on a rail that drops from its icon, closer together than leads are to each other.
  if (section.lead !== undefined) {
    return (
      <section
        id={sectionId(section.id)}
        aria-label={section.title}
        className={clsx(
          'flex',
          JUMP_MARGIN,
          'flex-col gap-4',
          depth === 0 ? 'pt-9 first:pt-0' : 'pt-4',
        )}
      >
        {heading}
        {(items !== false || subsections.length > 0) && (
          <div
            className={clsx(
              "relative flex flex-col gap-5 before:absolute before:inset-y-0 before:w-px before:bg-resting before:content-['']",
              HOSTED[item],
            )}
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
      className={clsx('flex', JUMP_MARGIN, 'flex-col', top, below)}
    >
      {heading}
      {items}
      {subsections.length > 0 && <div className="flex flex-col">{subsections}</div>}
    </section>
  );
}
