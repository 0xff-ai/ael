// One entity as an entry of the reading document: its title over its body. No id, no box. A click
// anywhere in the entry selects the entity, except on a link or a button of its own. The title is
// the button that does so from the keyboard.
import { clsx } from 'clsx';
import type { MouseEvent, ReactNode } from 'react';
import { keyOf } from '../ael/keys';
import type { ShowEntityDetail } from '../ael/schema';
import { titleOf } from '../ael/title';
import { Breakable, KindIcon, KindName } from '../atoms';

/** Element id of an entry, for jumps and scrolling. */
export const itemId = (key: string): string => `item-${key}`;

/** Where a jump leaves what it lands on: this far below the page's bar, clear of the scroll fade. */
export const LANDING = 48;
/** The scroll margin of what a jump lands on: `LANDING` below the bar (`--page-top`). */
export const JUMP_MARGIN = 'scroll-mt-[calc(var(--page-top)+48px)]';
export const ITEM_SCROLL = `${JUMP_MARGIN} scroll-mb-6`;

/** Where the icon stands: in the gutter left of the text, or inside a narrow column. */
export type ItemStyle = 'hang' | 'bullet';

interface DocItemProps {
  detail: ShowEntityDetail;
  style: ItemStyle;
  selected: boolean;
  /** The entry's body, under the title. */
  children: ReactNode;
  /** Heading level when the entry leads its section (component order). */
  lead?: 2 | 3 | 4;
  /** Name the kind after the title at rest too: the section holds other kinds. */
  showKind?: boolean;
  onOpen?: () => void;
}

/** A lead's title by heading level: serif, then mono (a file or symbol title). */
const LEAD_TITLE: Record<2 | 3 | 4, [string, string]> = {
  2: ['t-title', 't-title-mono'],
  3: ['t-subtitle', 't-subtitle-mono'],
  4: ['t-subtitle', 't-subtitle-mono'],
};
/** The first line of a title: its icon is centred on it. */
const LEAD_LINE: Record<2 | 3 | 4, string> = { 2: 'h-[32px]', 3: 'h-[26px]', 4: 'h-[26px]' };

/**
 * Where a lead's hosted passages sit: indented past the rail, which drops from the centre of
 * the lead's icon (hanging in the gutter, or in the bullet column).
 */
export const HOSTED: Record<ItemStyle, string> = {
  hang: 'pl-6 before:left-[-17px]',
  bullet: 'pl-6 before:left-[9px]',
};

/**
 * The entry's box bleeds 12 past its icon and its text, so the hover glide and the selected title
 * have air. The icon takes 22: in the gutter, or in the column.
 */
const BLEED: Record<ItemStyle, string> = {
  hang: '-my-1.5 -mr-3 -ml-[34px]',
  bullet: '-mx-3 -my-1.5',
};

function titleClassOf(lead: 2 | 3 | 4 | undefined, mono: boolean): string {
  if (lead === undefined) {
    return mono ? 't-item-mono' : 't-item';
  }
  return LEAD_TITLE[lead][mono ? 1 : 0];
}

function headingOf(lead: 2 | 3 | 4 | undefined, titleButton: ReactNode): ReactNode {
  switch (lead) {
    case 2:
      return <h2 className="inline">{titleButton}</h2>;
    case 3:
      return <h3 className="inline">{titleButton}</h3>;
    case 4:
      return <h4 className="inline">{titleButton}</h4>;
    default:
      return titleButton;
  }
}

/**
 * The kind after the title. Where the section's heading already names it, it shows with the pointer
 * or the focus on the entry, and while the entry is selected.
 * Its room is always kept, so a column too narrow for it beside most titles leaves it out, as does a
 * touch screen, which has no pointer to rest.
 */
const KIND_BY_SECTION = 'pointer-coarse:hidden @max-[480px]:hidden';
const KIND_ON_HOVER =
  'opacity-0 transition-opacity duration-100 group-hover/entry:opacity-100 group-focus-within/entry:opacity-100';

export function DocItem({
  detail,
  style,
  selected,
  children,
  lead,
  showKind = false,
  onOpen,
}: DocItemProps) {
  const { entity } = detail;
  const key = keyOf(entity.key);
  const title = titleOf(entity);
  const onClick = ({ target, currentTarget }: MouseEvent<HTMLElement>) => {
    // A popup opened from the entry stands outside it, and its clicks still arrive here.
    const inside = target instanceof Element && currentTarget.contains(target);
    const selecting = window.getSelection()?.isCollapsed === false;
    if (inside && !selecting && target.closest('a, button') === null) {
      onOpen?.();
    }
  };
  return (
    // biome-ignore lint/a11y/useKeyWithClickEvents: keyboard users reach the title's button, which does the same.
    <article
      id={itemId(key)}
      data-entity-key={key}
      data-glide-item
      onClick={onClick}
      className={clsx('group/entry relative cursor-pointer', ITEM_SCROLL, BLEED[style])}
    >
      <div className={clsx('flex px-3 py-1.5', selected && 'bg-selection')}>
        <span
          className={clsx(
            'flex w-[22px] shrink-0 items-center',
            lead === undefined ? 'h-[22px]' : LEAD_LINE[lead],
          )}
        >
          <KindIcon kind={entity.key.kind} size={lead === undefined ? 14 : 18} />
        </span>
        <div className="@container min-w-0 flex-1">
          {headingOf(
            lead,
            <button
              type="button"
              onClick={onOpen}
              aria-current={selected ? 'true' : undefined}
              className={clsx(
                "cursor-pointer text-left after:absolute after:inset-0 after:content-[''] focus-visible:outline-none focus-visible:after:outline-2 focus-visible:after:outline-accent focus-visible:after:outline-offset-2",
                titleClassOf(lead, title.mono),
              )}
            >
              <span className="box-decoration-clone">
                <Breakable text={title.text} />
              </span>
            </button>,
          )}
          <KindName
            entity={entity}
            className={clsx(
              'ml-2 whitespace-nowrap',
              !showKind && KIND_BY_SECTION,
              !(showKind || selected) && KIND_ON_HOVER,
            )}
          />
        </div>
      </div>
      {/* References and controls stay clickable above the title's stretched area. */}
      <div data-body className="relative z-[1] pr-3 pb-1.5 pl-[34px]">
        {children}
      </div>
    </article>
  );
}
