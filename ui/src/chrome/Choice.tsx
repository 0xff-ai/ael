// A labelled single choice: a select that stands level with the switches beside it, shared by the
// subjects' controls (revisions, scope, base).
import { Select } from '@base-ui/react/select';
import { CaretDownIcon, CheckIcon } from '@phosphor-icons/react';
import { clsx } from 'clsx';
import { Glide } from '../atoms';
import { SWITCH_NAME } from './controls';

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
  labelClass = '',
}: {
  label: string;
  value: string;
  items: readonly ChoiceItem[];
  onChange: (value: string) => void;
  /** The trigger's width; without one of its own it takes the value's. */
  width?: string;
  /** A fixed width, so choices on lines of their own align their triggers; or where it hides. */
  labelClass?: string;
}) {
  return (
    <div className="flex min-w-0 items-center">
      <span className={clsx(SWITCH_NAME, 'shrink-0', labelClass)}>{label}</span>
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
            'flex h-[26px] min-w-0 cursor-pointer items-center justify-between gap-1.5 border border-resting px-1.5 text-left text-ink hover:bg-selection pointer-coarse:h-10 pointer-coarse:px-2.5',
            width,
          )}
        >
          <Select.Value className="t-label truncate text-ink" />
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
            <Select.Popup className="surface-popup motion-popup min-w-[var(--anchor-width)] max-w-[min(480px,calc(100vw-16px))]">
              {/* The scroller stands inside: its fade is an animation the popup would wait for. */}
              <div className="max-h-[min(440px,var(--available-height))] overflow-y-auto overscroll-contain py-1">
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
              </div>
            </Select.Popup>
          </Select.Positioner>
        </Select.Portal>
      </Select.Root>
    </div>
  );
}
