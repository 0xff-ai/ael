// The marks switch: annotations every subject can show. It sits in the top bar, or in the
// Explorer where the top bar is compact.
import { Toggle } from '@base-ui/react/toggle';
import { ToggleGroup } from '@base-ui/react/toggle-group';
import type { Icon } from '@phosphor-icons/react';
import { GitDiffIcon, HeartbeatIcon, PushPinSimpleIcon } from '@phosphor-icons/react';
import { clsx } from 'clsx';
import { staticDemo } from '../ael/api';
import type { Mark } from '../ael/search';
import { MARK_LABEL, MARKS } from '../ael/search';
import { SWITCH_NAME } from './controls';

const availableMarks = staticDemo ? MARKS.filter((mark) => mark !== 'diff') : MARKS;

const MARK_ICON: Record<Mark, Icon> = {
  health: HeartbeatIcon,
  diff: GitDiffIcon,
  pinned: PushPinSimpleIcon,
};

export interface MarksControl {
  on: ReadonlySet<Mark>;
  onToggle: (mark: Mark, on: boolean) => void;
}

export function MarksSwitch({
  marks,
  onBar = false,
  stacked = false,
}: {
  marks: MarksControl;
  onBar?: boolean;
  /** The name on a line of its own above the segments (the Explorer's narrow column). */
  stacked?: boolean;
}) {
  return (
    <div className={clsx('flex items-center', stacked && 'flex-col items-stretch gap-1')}>
      <span className={SWITCH_NAME}>Marks</span>
      <ToggleGroup
        aria-label="Marks"
        multiple
        value={availableMarks.filter((mark) => marks.on.has(mark))}
        onValueChange={(value) => {
          for (const mark of availableMarks) {
            const next = value.includes(mark);
            if (next !== marks.on.has(mark)) {
              marks.onToggle(mark, next);
            }
          }
        }}
        className={clsx(
          'flex items-center gap-px border p-px',
          onBar ? 'border-on-bar-secondary' : 'border-resting',
        )}
      >
        {availableMarks.map((mark) => {
          const MarkIcon = MARK_ICON[mark];
          return (
            <Toggle
              key={mark}
              value={mark}
              className={clsx(
                't-label inline-flex h-[22px] items-center gap-1 px-1.5 focus-inset data-pressed:bg-yellow data-pressed:text-bar pointer-coarse:h-9 pointer-coarse:px-2.5',
                stacked && 'flex-auto justify-center',
                onBar ? 'hover:text-on-bar' : 'text-secondary hover:text-ink',
              )}
            >
              <MarkIcon size={12} aria-hidden className="shrink-0" />
              {MARK_LABEL[mark]}
            </Toggle>
          );
        })}
      </ToggleGroup>
    </div>
  );
}
