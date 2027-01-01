// The bar over the Document, which stays while the text scrolls under it: where the reader is, and
// the text's settings. The breadcrumb names the sections down to the entry at the top of the view,
// in the document's order (a facet and a kind, components from the outermost in, a file), and each
// name jumps to where it starts. A narrow page keeps the innermost section and puts the settings
// behind one button.
import { Popover } from '@base-ui/react/popover';
import { Toggle } from '@base-ui/react/toggle';
import { ToggleGroup } from '@base-ui/react/toggle-group';
import { SlidersHorizontalIcon, XIcon } from '@phosphor-icons/react';
import { clsx } from 'clsx';
import type { Ref } from 'react';
import { keyOf } from '../../ael/keys';
import type { ShowEntityDetail } from '../../ael/schema';
import { titleOf } from '../../ael/title';
import { Choice } from '../../chrome/Choice';
import { SEGMENT, SEGMENTS, SWITCH_NAME } from '../../chrome/controls';
import type { Density } from '../../document/fields';
import { DENSITIES } from '../../document/fields';
import { itemId } from '../../reading/DocItem';
import { sectionId } from '../../reading/DocSection';
import { useSetSearch } from '../document';
import { Crumbs, entityCrumb, sectionCrumb } from './Crumbs';
import type { Stop } from './stops';

const DENSITY_LABEL: Record<Density, string> = {
  headline: 'Headline',
  prose: 'Prose',
  full: 'Full',
};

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

interface Settings {
  density: Density;
  /** The component the document is scoped to. */
  scope: string | undefined;
  /** The components it can be scoped to. */
  components: readonly ShowEntityDetail[];
}

function DensitySwitch({ density }: { density: Density }) {
  const set = useSetSearch();
  return (
    <ToggleGroup
      aria-label="Density"
      value={[density]}
      onValueChange={(value) => {
        const next = DENSITIES.find((d) => d === value[0]);
        if (next !== undefined) {
          set({ density: next === 'headline' ? undefined : next });
        }
      }}
      className={SEGMENTS}
    >
      {DENSITIES.map((option) => (
        <Toggle key={option} value={option} className={SEGMENT}>
          {DENSITY_LABEL[option]}
        </Toggle>
      ))}
    </ToggleGroup>
  );
}

function ScopeChoice({
  scope,
  components,
  labelClass,
}: Omit<Settings, 'density'> & { labelClass?: string }) {
  const set = useSetSearch();
  return (
    <div className="flex min-w-0 items-center gap-1">
      <Choice
        label="Scope"
        labelClass={labelClass}
        width="max-w-[200px]"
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

/** The settings of a narrow page: the density in force, and both behind it. */
function SettingsButton({ density, scope, components }: Settings) {
  return (
    <Popover.Root>
      <Popover.Trigger
        aria-label="Density and scope"
        className="t-label flex h-[26px] shrink-0 items-center gap-1.5 border border-resting px-1.5 text-ink hover:bg-selection data-popup-open:bg-invert data-popup-open:text-on-invert pointer-coarse:h-9 pointer-coarse:px-2.5"
      >
        <SlidersHorizontalIcon size={14} aria-hidden />
        {DENSITY_LABEL[density]}
      </Popover.Trigger>
      <Popover.Portal>
        <Popover.Positioner
          side="bottom"
          align="end"
          sideOffset={6}
          collisionPadding={12}
          className="z-40"
        >
          <Popover.Popup className="surface-popup motion-popup flex max-w-(--available-width) flex-col gap-3 p-3">
            <span className="flex items-center">
              <span className={clsx(SWITCH_NAME, 'w-16')}>Density</span>
              <DensitySwitch density={density} />
            </span>
            <ScopeChoice scope={scope} components={components} labelClass="w-16" />
          </Popover.Popup>
        </Popover.Positioner>
      </Popover.Portal>
    </Popover.Root>
  );
}

export function DocumentBar({
  ref,
  title,
  stop,
  ...settings
}: Settings & {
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
        <div className="hidden shrink-0 items-center gap-x-4 @min-[600px]:flex">
          <ScopeChoice {...settings} labelClass="hidden @min-[820px]:inline-block" />
          <span className="flex items-center">
            <span className={clsx(SWITCH_NAME, 'hidden! @min-[820px]:inline-block!')}>Density</span>
            <DensitySwitch density={settings.density} />
          </span>
        </div>
        <div className="flex @min-[600px]:hidden">
          <SettingsButton {...settings} />
        </div>
      </div>
    </div>
  );
}
