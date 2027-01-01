// The bar over the Document, which stays while the text scrolls under it: where the reader is, and
// the component the text is scoped to. The breadcrumb names the sections down to the entry at the top
// of the view, in the document's order (a facet and a kind, components from the outermost in, a file),
// and each name jumps to where it starts. A narrow page keeps the innermost section.
import { XIcon } from '@phosphor-icons/react';
import type { Ref } from 'react';
import { keyOf } from '../../ael/keys';
import type { ShowEntityDetail } from '../../ael/schema';
import { titleOf } from '../../ael/title';
import { Choice } from '../../chrome/Choice';
import { itemId } from '../../reading/DocItem';
import { sectionId } from '../../reading/DocSection';
import { useSetSearch } from '../document';
import { Crumbs, entityCrumb, sectionCrumb } from './Crumbs';
import type { Stop } from './stops';

/** At once: the crumbs change with the scroll, and a long one would run through them all. */
const jumpTo = (target: string) =>
  document.getElementById(target)?.scrollIntoView({ block: 'start', behavior: 'instant' });

function Breadcrumb({ stop }: { stop: Stop | undefined }) {
  const { path = [], entry } = stop ?? {};
  const crumbs = [
    ...path.map((section) => ({ ...sectionCrumb(section), target: sectionId(section.id) })),
    ...(entry === undefined
      ? []
      : [{ ...entityCrumb(entry, path), target: itemId(keyOf(entry.entity.key)) }]),
  ];
  return (
    <Crumbs
      label="Place in the document"
      crumbs={crumbs}
      narrow={entry === undefined ? 1 : 2}
      control={({ target }, last, props) => (
        <button
          {...props}
          type="button"
          aria-current={last ? 'location' : undefined}
          onClick={() => jumpTo(target)}
        />
      )}
    />
  );
}

interface Scope {
  /** The component the document is scoped to. */
  scope: string | undefined;
  /** The components it can be scoped to. */
  components: readonly ShowEntityDetail[];
}

function ScopeChoice({ scope, components }: Scope) {
  const set = useSetSearch();
  return (
    <div className="flex shrink-0 items-center gap-1">
      <Choice
        label="Scope"
        labelClass="hidden @min-[820px]:inline-block"
        width="max-w-[140px] @min-[600px]:max-w-[200px]"
        value={scope ?? ''}
        items={[
          { value: '', label: 'Every component' },
          ...components.map(({ entity }) => ({
            value: keyOf(entity.key),
            label: titleOf(entity).text,
          })),
        ]}
        onChange={(value) => set({ scope: value === '' ? undefined : value })}
      />
      {scope !== undefined && (
        <button
          type="button"
          aria-label="Clear scope"
          title="Clear scope"
          onClick={() => set({ scope: undefined })}
          className="touch-hit flex size-6 shrink-0 items-center justify-center text-secondary hover:text-ink"
        >
          <XIcon size={12} aria-hidden />
        </button>
      )}
    </div>
  );
}

export function DocumentBar({
  ref,
  title,
  stop,
  ...scope
}: Scope & {
  ref: Ref<HTMLDivElement>;
  /** The page's title, for assistive tech: the text's first heading already says it. */
  title: string;
  /** Where the reader is. */
  stop: Stop | undefined;
}) {
  return (
    <div ref={ref} className="@container min-w-0 flex-1">
      <div className="flex min-w-0 items-center gap-x-4">
        <h1 className="sr-only">{title}</h1>
        <Breadcrumb stop={stop} />
        <ScopeChoice {...scope} />
      </div>
    </div>
  );
}
