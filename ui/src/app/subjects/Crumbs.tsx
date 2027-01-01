// The breadcrumb of a bar over the page's text: the sections from the outermost in, then the entity.
// The document's jumps within its text, an entity page's leads into the document.
import { clsx } from 'clsx';
import type { ReactNode } from 'react';
import { keyOf } from '../../ael/keys';
import type { ShowEntityDetail } from '../../ael/schema';
import { titleOf } from '../../ael/title';
import { FacetSwatch, KindIcon, KindName } from '../../atoms';
import type { Section } from '../../reading/order';

export interface Crumb {
  id: string;
  text: string;
  mono: boolean;
  /** Its name is the spec's own, so as long as it likes: it gives way where the bar runs out. */
  cuts: boolean;
  /** What marks it in the text: a facet's colour, an entity's icon. */
  mark?: ReactNode;
  /** The kind in words, where no crumb before it names it. */
  kind?: ReactNode;
}

export function sectionCrumb(section: Section): Crumb {
  const { id, lead, layer, kind, file } = section;
  if (lead !== undefined) {
    const mark = <KindIcon kind={lead.entity.key.kind} />;
    return { id, ...titleOf(lead.entity), cuts: true, mark };
  }
  return {
    id,
    text: section.title,
    mono: typeof file === 'string',
    cuts: file !== undefined,
    mark: layer !== undefined && kind === undefined ? <FacetSwatch facet={layer} /> : undefined,
  };
}

/** The crumb of an entity below `path`. */
export function entityCrumb({ entity }: ShowEntityDetail, path: readonly Section[]): Crumb {
  const { kind } = entity.key;
  return {
    id: keyOf(entity.key),
    ...titleOf(entity),
    cuts: true,
    mark: <KindIcon kind={kind} />,
    kind: path.at(-1)?.kind === kind ? undefined : <KindName entity={entity} />,
  };
}

/** What a crumb's control takes: `control` renders the button or the link around the name. */
export interface CrumbControl {
  title: string;
  className: string;
  children: ReactNode;
}

export function Crumbs<Item extends Crumb>({
  label,
  crumbs,
  narrow,
  control,
}: {
  label: string;
  crumbs: readonly Item[];
  /** How many crumbs a narrow bar has room for, from the innermost out. */
  narrow: number;
  control: (crumb: Item, last: boolean, props: CrumbControl) => ReactNode;
}) {
  const outer = crumbs.length - narrow;
  return (
    <nav aria-label={label} className="@container min-w-0 flex-1">
      <ol className="flex min-w-0 items-center">
        {crumbs.map((crumb, i) => {
          const { id, text, mono, cuts, mark, kind } = crumb;
          const last = i === crumbs.length - 1;
          return (
            <li
              key={id}
              className={clsx(
                'items-center',
                cuts ? 'min-w-0' : 'shrink-0',
                i < outer ? 'hidden @min-[380px]:flex' : 'flex',
              )}
            >
              {control(crumb, last, {
                title: text,
                className: clsx(
                  'touch-hit flex min-w-0 items-center gap-1.5 hover:text-ink',
                  last ? 'text-ink' : 'text-secondary',
                ),
                children: (
                  <>
                    {mark}
                    <span
                      className={clsx(
                        'truncate',
                        mono ? 't-mono' : 't-label text-inherit',
                        last && 'font-medium',
                      )}
                    >
                      {text}
                    </span>
                    {kind !== undefined && (
                      <span className="hidden shrink-0 @min-[380px]:inline">{kind}</span>
                    )}
                  </>
                ),
              })}
              {!last && (
                <span aria-hidden className="t-label px-1.5 text-tertiary">
                  /
                </span>
              )}
            </li>
          );
        })}
      </ol>
    </nav>
  );
}
