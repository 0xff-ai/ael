// One entity as a passage of the reading document: its title, then its inline fields flowing
// as prose (the `body`), then the digest of what is folded. No id, no box. The title is the
// button that selects the entity; its hit area stretches over the passage, and everything
// interactive inside the passage (references, digest parts) sits above that area.
import { clsx } from 'clsx';
import type { ReactNode } from 'react';
import { keyOf } from '../ael/keys';
import type { ShowEntityDetail } from '../ael/schema';
import { titleOf } from '../ael/title';
import { Breakable, KindIcon, kindLabel, layerText } from '../atoms';
import { ITEM_TITLE, ITEM_TITLE_MONO } from './tone';

/** Element id of a passage, for jumps and scrolling. */
export const itemId = (key: string): string => `item-${key}`;

/** Where a jump to a passage leaves it: below the breadcrumb, a little air under it. */
export const ITEM_SCROLL = 'scroll-mt-[calc(var(--page-top)+92px)] scroll-mb-6';

export type ItemStyle = 'hang' | 'bullet';

interface DocItemProps {
  detail: ShowEntityDetail;
  style: ItemStyle;
  selected: boolean;
  /** The inline fields, typeset. */
  body?: ReactNode;
  /** The digest line under the passage. */
  digest?: ReactNode;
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
};

/**
 * The passage's box bleeds past the text column so the hover glide and the selection band
 * frame it with air: 12px each side, and on the left past a hanging icon (22px) as well.
 */
const BLEED: Record<ItemStyle, string> = {
  hang: '-my-1.5 -mr-3 -ml-[34px] py-1.5 pr-3 pl-[34px]',
  bullet: '-mx-3 -my-1.5 px-3 py-1.5',
};

function titleClassOf(lead: 2 | 3 | 4 | undefined, mono: boolean): string {
  if (lead === undefined) {
    return mono ? ITEM_TITLE_MONO : ITEM_TITLE;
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

export function DocItem({
  detail,
  style,
  selected,
  body,
  digest,
  lead,
  showKind = false,
  onOpen,
}: DocItemProps) {
  const { entity } = detail;
  const key = keyOf(entity.key);
  const title = titleOf(entity);
  const titleType = titleClassOf(lead, title.mono);

  const titleButton = (
    <button
      type="button"
      onClick={onOpen}
      aria-current={selected ? 'true' : undefined}
      className={clsx(
        "cursor-pointer text-left after:absolute after:inset-0 after:content-[''] focus-visible:outline-none focus-visible:after:outline-2 focus-visible:after:outline-accent focus-visible:after:outline-offset-2",
        titleType,
      )}
    >
      <span className="box-decoration-clone">
        <Breakable text={title.text} />
      </span>
    </button>
  );
  const heading = headingOf(lead, titleButton);

  // References and digest parts stay clickable above the stretched title area.
  const bodyEl =
    body === undefined ? null : (
      <div data-body className="relative z-[1] flex flex-col gap-1.5">
        {body}
      </div>
    );
  const digestEl =
    digest === undefined ? null : <div className="relative z-[1] mt-1">{digest}</div>;
  const icon = <KindIcon kind={entity.key.kind} size={lead === undefined ? 14 : 18} />;
  const kindKicker = showKind ? (
    <span className={clsx('t-note leading-none', layerText(entity.key.kind))}>
      {kindLabel(entity.key.kind)}
    </span>
  ) : null;

  let passage: ReactNode;
  switch (style) {
    case 'hang':
      // The icon hangs in the gutter (14 + 8 left of the text edge), centred on the title's first line.
      passage = (
        <div className="flex min-w-0 flex-col gap-1">
          {kindKicker}
          <div className="relative">
            <span
              className={clsx(
                'absolute top-0 right-full mr-2 flex items-center',
                lead === undefined ? 'h-[22px]' : LEAD_LINE[lead],
              )}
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
            <span className={clsx('flex', lead === 2 ? 'pt-[7px]' : 'pt-[4px]')}>{icon}</span>
            <div className="flex min-w-0 flex-col gap-1">
              <div>{heading}</div>
              {bodyEl}
              {digestEl}
            </div>
          </div>
        </div>
      );
      break;
  }

  return (
    <article
      id={itemId(key)}
      data-entity-key={key}
      data-glide-item
      className={clsx('@container relative', ITEM_SCROLL, BLEED[style], selected && 'bg-selection')}
    >
      <div className="@container">{passage}</div>
    </article>
  );
}
