// One entity as a passage of the reading document: its title, then its inline fields flowing
// as prose (the `body`), then the digest of what is folded. No id, no box. The title is the
// button that selects the entity; its hit area stretches over the passage, and everything
// interactive inside the passage (references, digest parts) sits above that area.
import type { ReactNode } from 'react';
import { keyOf, layerOf } from '../ael/keys';
import type { ShowEntityDetail } from '../ael/schema';
import { titleOf } from '../ael/title';
import { Breakable, KindIcon, kindLabel, layerText } from '../atoms';
import type { ItemStyle, SelectionMark } from './options';
import { ITEM_TITLE, ITEM_TITLE_MONO, tone } from './tone';

/** Element id of a passage, for jumps and scrolling. */
export const itemId = (key: string): string => `item-${key}`;

/** Where a jump to a passage leaves it: below the sticky headings, a little air under it. */
export const ITEM_SCROLL = 'scroll-mt-[calc(var(--page-top)+92px)] scroll-mb-6';

/** Space between passages, per style: the section uses it as its row gap. */
export const ITEM_GAP: Record<ItemStyle, string> = {
  hang: 'gap-5',
  bullet: 'gap-5',
  hanging: 'gap-6',
  runin: 'gap-4',
  numbered: 'gap-5',
  plain: 'gap-4',
};

interface DocItemProps {
  detail: ShowEntityDetail;
  style: ItemStyle;
  mark: SelectionMark;
  selected: boolean;
  /** The inline fields, typeset. Its first paragraph runs in after the title in `runin`. */
  body?: ReactNode;
  /** The digest line under the passage. */
  digest?: ReactNode;
  /** Outline number ("2.1.3") for the numbered style. */
  number?: string;
  /** Heading level when the passage leads its section (component order). */
  lead?: 2 | 3 | 4;
  /** Show a quiet facet-coloured kind label on the left above the title (mixed-kind sections). */
  showKind?: boolean;
  onOpen?: () => void;
}

/** A lead's title by heading level: serif, then mono (a file or symbol title). */
const LEAD_TITLE: Record<2 | 3 | 4, [string, string]> = {
  2: ['t-title', 'font-mono text-[21px] leading-[32px] font-medium'],
  3: ['t-subtitle', 'font-mono text-[17px] leading-[26px] font-medium'],
  4: ['t-subtitle', 'font-mono text-[17px] leading-[26px] font-medium'],
};
const LEAD_LINE: Record<2 | 3 | 4, string> = { 2: 'h-[32px]', 3: 'h-[26px]', 4: 'h-[26px]' };

/**
 * Where a lead's hosted passages sit: indented past the rail, which drops from the centre of
 * the lead's icon (hanging in the gutter, or in the bullet column).
 */
export const HOSTED: Record<ItemStyle, string> = {
  hang: 'pl-6 before:left-[-17px]',
  bullet: 'pl-6 before:left-[9px]',
  hanging: 'pl-5 before:left-0',
  runin: 'pl-5 before:left-0',
  numbered: 'pl-5 before:left-0',
  plain: 'pl-5 before:left-0',
};

/**
 * The passage's box bleeds past the text column so the hover glide and the selection band
 * frame it with air: 12px each side, and on the left past a hanging icon (22px) as well.
 */
const BLEED: Record<ItemStyle, string> = {
  hang: '-my-1.5 -mr-3 -ml-[34px] py-1.5 pr-3 pl-[34px]',
  bullet: '-mx-3 -my-1.5 px-3 py-1.5',
  hanging: '-mx-3 -my-1.5 px-3 py-1.5',
  runin: '-mx-3 -my-1.5 px-3 py-1.5',
  numbered: '-mx-3 -my-1.5 px-3 py-1.5',
  plain: '-mx-3 -my-1.5 px-3 py-1.5',
};

export function DocItem({
  detail,
  style,
  mark,
  selected,
  body,
  digest,
  number,
  lead,
  showKind = false,
  onOpen,
}: DocItemProps) {
  const { entity } = detail;
  const key = keyOf(entity.key);
  const title = titleOf(entity);
  const inverted = mark === 'invert' && selected;
  const titleType =
    lead !== undefined
      ? LEAD_TITLE[lead][title.mono ? 1 : 0]
      : style === 'plain'
        ? title.mono
          ? 't-mono font-medium'
          : 't-strong'
        : title.mono
          ? ITEM_TITLE_MONO
          : ITEM_TITLE;

  const titleButton = (
    <button
      type="button"
      onClick={onOpen}
      aria-current={selected ? 'true' : undefined}
      className={`cursor-pointer text-left after:absolute after:inset-0 after:content-[''] focus-visible:outline-none focus-visible:after:outline-2 focus-visible:after:outline-accent focus-visible:after:outline-offset-2 ${titleType}`}
    >
      <span
        className={`box-decoration-clone ${inverted ? '-mx-1 bg-invert px-1 text-on-invert' : ''}`}
      >
        <Breakable text={title.text} />
      </span>
    </button>
  );
  const heading =
    lead === 2 ? (
      <h2 className="inline">{titleButton}</h2>
    ) : lead === 3 ? (
      <h3 className="inline">{titleButton}</h3>
    ) : lead === 4 ? (
      <h4 className="inline">{titleButton}</h4>
    ) : (
      titleButton
    );

  // References and digest parts stay clickable above the stretched title area.
  const bodyEl =
    body === undefined ? null : (
      <div data-body className="relative z-[1] flex flex-col gap-1.5">
        {body}
      </div>
    );
  const digestEl =
    digest === undefined ? null : <div className="relative z-[1] mt-1">{digest}</div>;
  const icon = (
    <KindIcon
      kind={entity.key.kind}
      size={lead !== undefined ? 18 : 14}
      className={inverted ? 'text-accent' : undefined}
    />
  );
  const kindKicker = showKind ? (
    <span className={`t-note leading-none ${layerText(entity.key.kind)}`}>
      {kindLabel(entity.key.kind)}
    </span>
  ) : null;
  const stack = (
    <div className="flex min-w-0 flex-col gap-1">
      {kindKicker}
      <div>{heading}</div>
      {bodyEl}
      {digestEl}
    </div>
  );

  let passage: ReactNode;
  switch (style) {
    case 'hang':
      // The icon hangs in the gutter (14 + 8 left of the text edge), centred on the title's first line.
      passage = (
        <div className="flex min-w-0 flex-col gap-1">
          {kindKicker}
          <div className="relative">
            <span
              className={`absolute top-0 right-full mr-2 flex items-center ${lead === undefined ? 'h-[22px]' : LEAD_LINE[lead]}`}
            >
              {icon}
            </span>
            {heading}
          </div>
          {bodyEl}
          {digestEl}
        </div>
      );
      break;
    case 'bullet':
      passage = (
        <div className="flex min-w-0 flex-col gap-1">
          {kindKicker}
          <div className="grid grid-cols-[22px_minmax(0,1fr)]">
            <span className={`flex ${lead === 2 ? 'pt-[7px]' : 'pt-[4px]'}`}>{icon}</span>
            <div className="flex min-w-0 flex-col gap-1">
              <div>{heading}</div>
              {bodyEl}
              {digestEl}
            </div>
          </div>
        </div>
      );
      break;
    case 'hanging':
      passage = (
        <div className="grid gap-x-6 gap-y-1 @min-[480px]:grid-cols-[168px_minmax(0,1fr)]">
          <div className="flex min-w-0 items-start gap-1.5">
            <span className="flex pt-[4px]">{icon}</span>
            <div className="min-w-0">{heading}</div>
          </div>
          <div className="flex min-w-0 flex-col gap-1 pt-px">
            {bodyEl}
            {digestEl}
          </div>
        </div>
      );
      break;
    case 'runin':
      // The body's first field runs on after the title; the rest follow as blocks.
      passage = (
        <div className="flex min-w-0 flex-col gap-1">
          <div className="[&>[data-body]>*]:relative [&>[data-body]>*]:z-[1] [&>[data-body]]:contents [&>[data-body]>:first-child]:inline [&>[data-body]>:first-child_*]:inline [&>[data-body]>:nth-child(n+2)]:mt-1.5 [&>[data-body]>:nth-child(n+2)]:block">
            <span className="mr-1.5 inline-flex translate-y-[2px]">{icon}</span>
            <span className="mr-2 inline [&_button]:inline">{heading}</span>
            {bodyEl}
          </div>
          {digestEl}
        </div>
      );
      break;
    case 'numbered':
      passage = (
        <div className="grid grid-cols-[48px_minmax(0,1fr)] max-lg:grid-cols-1">
          <span className="t-note pt-[4px] text-tertiary tabular-nums max-lg:pt-0">{number}</span>
          {stack}
        </div>
      );
      break;
    case 'plain':
      passage = (
        <div className="grid grid-cols-[14px_minmax(0,1fr)]">
          <span className="flex pt-[8px]">
            <span aria-hidden className={`size-1 ${tone(layerOf(entity.key.kind)).bg}`} />
          </span>
          {stack}
        </div>
      );
      break;
  }

  return (
    <article
      id={itemId(key)}
      data-entity-key={key}
      data-glide-item
      className={`@container relative ${ITEM_SCROLL} ${BLEED[style]} ${mark === 'band' && selected ? 'bg-selection' : ''}`}
    >
      <div className="@container">{passage}</div>
    </article>
  );
}
