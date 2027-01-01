// The bar over an entity's page: its place in the document, each name leading there, and the pages
// before and after it in the Explorer's order.
import { CaretLeftIcon, CaretRightIcon } from '@phosphor-icons/react';
import { Link } from '@tanstack/react-router';
import { clsx } from 'clsx';
import type { ReactNode } from 'react';
import { useMemo } from 'react';
import { useGraph } from '../../ael/api';
import { keyOf } from '../../ael/keys';
import type { ShowEntityDetail } from '../../ael/schema';
import type { Order } from '../../ael/search';
import { atDocument, carried, shellSearch } from '../../ael/search';
import { titleOf } from '../../ael/title';
import type { Section } from '../../reading/order';
import { entitiesOf, orderDocument, sectionPath } from '../../reading/order';
import type { Crumb } from './Crumbs';
import { Crumbs, entityCrumb, sectionCrumb } from './Crumbs';

const ROOT = 'document';

/** A crumb and the entity the document opens at from it. */
type Stop = Crumb & { at: string };

function stopsOf(detail: ShowEntityDetail, path: readonly Section[]): Stop[] {
  const key = keyOf(detail.entity.key);
  const root = { id: ROOT, text: 'Document', mono: false, cuts: false, at: key };
  const above = path
    // A component leads its own section in component order: the entity's crumb stands for both.
    .filter(({ lead }) => lead === undefined || keyOf(lead.entity.key) !== key)
    .map((section) => {
      const [first = detail] = entitiesOf([section]);
      return { ...sectionCrumb(section), at: keyOf(first.entity.key) };
    });
  return [root, ...above, { ...entityCrumb(detail, path), at: key }];
}

/** The page before or after this one, or its room at either end of the order. */
function Neighbour({
  ws,
  detail,
  direction,
}: {
  ws: string;
  detail: ShowEntityDetail | undefined;
  direction: 'previous' | 'next';
}) {
  const Caret = direction === 'previous' ? CaretLeftIcon : CaretRightIcon;
  const caret: ReactNode = <Caret size={12} aria-hidden className="shrink-0" />;
  const className = 't-label flex h-6 min-w-6 items-center justify-center gap-1 px-1';
  if (detail === undefined) {
    return <span className={clsx(className, 'text-tertiary')}>{caret}</span>;
  }
  const { text } = titleOf(detail.entity);
  const label = `${direction === 'previous' ? 'Previous' : 'Next'}: ${text}`;
  return (
    <Link
      to="/w/$ws/e/$key"
      params={{ ws, key: keyOf(detail.entity.key) }}
      search={(prev) => carried(shellSearch.parse(prev))}
      rel={direction === 'previous' ? 'prev' : 'next'}
      aria-label={label}
      title={label}
      className={clsx(className, 'touch-hit text-secondary hover:bg-selection hover:text-ink')}
    >
      {direction === 'previous' && caret}
      <span className="hidden max-w-[170px] truncate @min-[860px]:inline">{text}</span>
      {direction === 'next' && caret}
    </Link>
  );
}

export function EntityBar({
  ws,
  detail,
  order,
}: {
  ws: string;
  detail: ShowEntityDetail;
  order: Order;
}) {
  const graph = useGraph(ws);
  const sections = useMemo(() => orderDocument(graph, order), [graph, order]);
  const key = keyOf(detail.entity.key);
  const sequence = entitiesOf(sections);
  const at = sequence.findIndex(({ entity }) => keyOf(entity.key) === key);
  return (
    <div className="@container min-w-0 flex-1">
      <div className="flex min-w-0 items-center gap-x-4">
        <Crumbs
          label="Place in the document"
          crumbs={stopsOf(detail, sectionPath(sections, key))}
          narrow={2}
          control={({ id, at: target }, last, { children, ...props }) =>
            last ? (
              <span {...props} aria-current="page">
                {children}
              </span>
            ) : (
              <Link
                {...props}
                to="/w/$ws"
                params={{ ws }}
                // The whole document opens at this entity, with the pane that shows it. A section opens
                // at its start, and leaves the pane as it is.
                search={(prev) =>
                  id === ROOT
                    ? atDocument(shellSearch.parse(prev), key)
                    : {
                        ...carried(shellSearch.parse(prev)),
                        view: 'read' as const,
                        at: target,
                      }
                }
              >
                {children}
              </Link>
            )
          }
        />
        <nav aria-label="Neighbouring pages" className="flex shrink-0 items-center gap-x-2">
          <Neighbour ws={ws} detail={sequence[at - 1]} direction="previous" />
          <Neighbour ws={ws} detail={at === -1 ? undefined : sequence[at + 1]} direction="next" />
        </nav>
      </div>
    </div>
  );
}
