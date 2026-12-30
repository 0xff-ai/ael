// A labelled single choice: the settings panel's select, shared by the shell's subject
// controls (revisions, scope, base).
import { Select } from '@base-ui/react/select';
import { CaretDownIcon, CheckIcon } from '@phosphor-icons/react';
import { clsx } from 'clsx';
import { Glide } from '../atoms';

const POPUP =
  'surface-popup motion-popup max-h-[min(440px,var(--available-height))] min-w-[var(--anchor-width)] overflow-y-auto overscroll-contain py-1';
const ITEM =
  'grid cursor-default grid-cols-[14px_1fr] items-center gap-2 px-3 py-1 pointer-coarse:py-2.5';

export interface ChoiceItem {
  value: string;
  label: string;
  /** Secondary text after the label (a commit's subject). */
  note?: string;
}

export function Choice({
  label,
  value,
  items,
  onChange,
  width = 'w-[220px]',
  labelWidth = '',
}: {
  label: string;
  value: string;
  items: readonly ChoiceItem[];
  onChange: (value: string) => void;
  width?: string;
  /** A fixed label width, so choices that wrap onto their own lines align their triggers. */
  labelWidth?: string;
}) {
  return (
    <div className="flex items-center gap-2">
      <span className={clsx('t-label shrink-0', labelWidth)}>{label}</span>
      <Select.Root
        value={value}
        items={items.map((i) => ({ value: i.value, label: i.label }))}
        onValueChange={(nextValue) => {
          if (typeof nextValue === 'string' && nextValue !== value) {
            onChange(nextValue);
          }
        }}
      >
        <Select.Trigger
          aria-label={label}
          className={clsx(
            'flex h-7',
            width,
            'min-w-0 cursor-pointer items-center justify-between gap-2 border border-resting bg-ground px-2 text-left hover:bg-selection pointer-coarse:h-10',
          )}
        >
          <Select.Value className="t-body truncate" />
          <CaretDownIcon size={10} aria-hidden className="shrink-0 text-tertiary" />
        </Select.Trigger>
        <Select.Portal>
          <Select.Positioner
            side="bottom"
            align="start"
            sideOffset={2}
            alignItemWithTrigger={false}
            className="z-50"
          >
            <Select.Popup className={clsx(POPUP, 'max-w-[min(480px,calc(100vw-16px))]')}>
              <Glide source="highlighted" fill="bg-selection">
                <Select.List>
                  {items.map((item) => (
                    <Select.Item key={item.value} value={item.value} className={ITEM}>
                      <Select.ItemIndicator>
                        <CheckIcon size={12} aria-hidden />
                      </Select.ItemIndicator>
                      <span className="col-start-2 flex min-w-0 items-baseline gap-2">
                        {/* The note gives way first; a label truncates only past the full width. */}
                        <Select.ItemText className="t-body max-w-full shrink-0 truncate">
                          {item.label}
                        </Select.ItemText>
                        {item.note !== undefined && (
                          <span className="t-note min-w-0 truncate">{item.note}</span>
                        )}
                      </span>
                    </Select.Item>
                  ))}
                </Select.List>
              </Glide>
            </Select.Popup>
          </Select.Positioner>
        </Select.Portal>
      </Select.Root>
    </div>
  );
}
