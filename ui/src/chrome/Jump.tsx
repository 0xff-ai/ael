// Jump: a keyboard-first finder over the in-memory graph. Results are recomputed on every
// keystroke (no debounce, no fetch), the first row is always highlighted, arrows wrap.
// Enter picks the row: an entity is shown where the reader is looking (the document, or the
// System Map); cmd/ctrl-Enter (or click) goes to its page instead.
import { Autocomplete } from '@base-ui/react/autocomplete';
import { Dialog } from '@base-ui/react/dialog';
import {
  FileTextIcon,
  MagnifyingGlassIcon,
  WarningDiamondIcon,
  XIcon,
} from '@phosphor-icons/react';
import { clsx } from 'clsx';
import type { KeyboardEvent } from 'react';
import { useRef, useState } from 'react';
import { match } from 'ts-pattern';
import { ownerOf } from '../ael/body';
import { titleOf } from '../ael/title';
import { Glide, KindIcon, kindLabel, layerText, useScope } from '../atoms';
import { useCoarse } from '../theme/media';
import type { JumpItem } from './jumpMatch';
import { jumpResults } from './jumpMatch';
import { useWorkspaceFiles } from './useWorkspaceFiles';

/** `page`: the reader asked for the entity's page (cmd/ctrl) rather than its place. */
type JumpPick = (item: JumpItem, page: boolean) => void;

export const JUMP_PLACEHOLDER = 'Jump…';

export function Jump({
  open,
  onOpenChange,
  onPick,
  initialQuery,
}: {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  onPick: JumpPick;
  /** Typed into the field when it opens (a glob's directory, say). */
  initialQuery?: string;
}) {
  return (
    <Dialog.Root open={open} onOpenChange={onOpenChange}>
      <Dialog.Portal>
        <Dialog.Backdrop className="fixed inset-0 z-40 min-h-dvh bg-bar opacity-30 supports-[-webkit-touch-callout:none]:absolute" />
        <Dialog.Viewport className="fixed inset-0 z-40 flex items-start justify-center pt-12 max-lg:px-4">
          <Dialog.Popup aria-label="Jump" className="surface-popup motion-popup relative">
            <JumpPanel
              defaultQuery={initialQuery}
              onDismiss={() => onOpenChange(false)}
              onPick={(item, page) => {
                onOpenChange(false);
                onPick(item, page);
              }}
            />
            <Dialog.Close
              aria-label="Close"
              className="absolute top-0 right-0 flex size-10 items-center justify-center text-secondary hover:text-ink"
            >
              <XIcon size={16} aria-hidden />
            </Dialog.Close>
          </Dialog.Popup>
        </Dialog.Viewport>
      </Dialog.Portal>
    </Dialog.Root>
  );
}

/** Row height; 40 on a touch screen, where a row is a tap target. */
const ROW = { fine: 28, coarse: 40 };
const VISIBLE_ROWS = 12;

/** The field and its results, inside the dialog. */
function JumpPanel({
  onPick,
  onDismiss,
  defaultQuery = '',
}: {
  onPick: JumpPick;
  /** Escape. Base UI's own Escape only clears a keyboard highlight, so it would take two presses. */
  onDismiss?: () => void;
  defaultQuery?: string;
}) {
  const { ws, graph } = useScope();
  const { files } = useWorkspaceFiles(ws, graph);
  const [query, setQuery] = useState(defaultQuery);
  const row = useCoarse() ? ROW.coarse : ROW.fine;
  const highlighted = useRef<JumpItem | undefined>(undefined);
  const results = jumpResults(graph, query, files);

  // Base UI answers Enter with a synthetic click that carries no modifier keys, so the
  // page variant is taken here, before Base UI sees the key.
  const onKeyDown = (
    event: KeyboardEvent<HTMLInputElement> & { preventBaseUIHandler: () => void },
  ) => {
    if (event.key === 'Escape' && onDismiss !== undefined) {
      event.preventBaseUIHandler();
      onDismiss();
      return;
    }
    if (
      event.key !== 'Enter' ||
      !(event.metaKey || event.ctrlKey) ||
      highlighted.current === undefined
    ) {
      return;
    }
    event.preventBaseUIHandler();
    event.preventDefault();
    onPick(highlighted.current, true);
  };

  return (
    <div className="flex w-[560px] flex-col max-lg:w-[calc(100vw-32px)]">
      <Autocomplete.Root
        inline
        open
        value={query}
        onValueChange={setQuery}
        filteredItems={results}
        itemToStringValue={itemText}
        autoHighlight="always"
        keepHighlight
        onItemHighlighted={(item) => {
          highlighted.current = item;
        }}
      >
        <div className="flex items-center pl-3">
          <MagnifyingGlassIcon size={16} aria-hidden className="shrink-0 text-tertiary" />
          <Autocomplete.Input
            aria-label="Jump"
            placeholder={JUMP_PLACEHOLDER}
            onKeyDown={onKeyDown}
            // 16px on narrow screens: iOS zooms into any field set smaller.
            // Right padding clears the dialog's close button.
            className="t-body h-10 w-full min-w-0 bg-transparent pr-10 pl-2 text-ink outline-none placeholder:text-tertiary max-lg:text-[16px]"
          />
        </div>
        <Glide source="highlighted" fill="bg-selection" className="overflow-hidden">
          <Autocomplete.List
            className="overflow-y-auto overscroll-contain pb-1 empty:pb-0"
            style={{ maxHeight: row * VISIBLE_ROWS + 4 }}
          >
            {(item: JumpItem) => (
              <Autocomplete.Item
                key={itemId(item)}
                value={item}
                onClick={(e) => onPick(item, e.metaKey || e.ctrlKey)}
                className="flex cursor-default items-center gap-1.5 px-3"
                style={{ height: row }}
              >
                <Row item={item} />
              </Autocomplete.Item>
            )}
          </Autocomplete.List>
        </Glide>
        {/* A live region, so it stays mounted and only its text comes and goes. */}
        <Autocomplete.Empty>
          {/* A lone `/` has not named a file yet. */}
          {query.trim() !== '/' && (
            <p className="t-note mb-1 flex items-center px-3" style={{ height: row }}>
              No matches
            </p>
          )}
        </Autocomplete.Empty>
      </Autocomplete.Root>
    </div>
  );
}

function Row({ item }: { item: JumpItem }) {
  switch (item.type) {
    case 'entity': {
      const title = titleOf(item.detail.entity);
      const { kind } = item.detail.entity.key;
      const owner = ownerOf(item.detail.entity.body)?.id;
      return (
        <>
          <KindIcon kind={kind} />
          <span className={clsx('t-note w-[80px] shrink-0', layerText(kind))}>
            {kindLabel(kind)}
          </span>
          <span className={clsx('min-w-0 truncate', title.mono ? 't-mono' : 't-body')}>
            {title.text}
          </span>
          <span className="t-mono-s ml-auto shrink-0 pl-3 text-tertiary max-lg:hidden">
            {owner === undefined ? item.key : `${item.key} in ${owner}`}
          </span>
        </>
      );
    }
    case 'file':
      return (
        <>
          <FileTextIcon size={14} aria-hidden className="shrink-0 text-secondary" />
          <span className="t-mono truncate">{item.path}</span>
          <span className="t-note ml-auto shrink-0 pl-3">Edit contract</span>
        </>
      );
    case 'rule':
      return (
        <>
          <WarningDiamondIcon size={14} aria-hidden className="shrink-0 text-secondary" />
          <span className="t-mono truncate">{item.rule}</span>
          <span className="t-note ml-auto shrink-0 pl-3">Health check</span>
        </>
      );
  }
}

const itemId = (item: JumpItem): string =>
  match(item)
    .with({ type: 'entity' }, ({ key }) => key)
    .with({ type: 'file' }, ({ path }) => `file:${path}`)
    .with({ type: 'rule' }, ({ rule }) => `rule:${rule}`)
    .exhaustive();

const itemText = (item: JumpItem): string =>
  match(item)
    .with({ type: 'entity' }, ({ detail }) => titleOf(detail.entity).text)
    .with({ type: 'file' }, ({ path }) => `/${path}`)
    .with({ type: 'rule' }, ({ rule }) => rule)
    .exhaustive();
