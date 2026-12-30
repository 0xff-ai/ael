// The top bar: black in both themes. Its root rebinds `ink`, `secondary` and `ground` to the
// bar's own colours, so anything placed on it (the status plate, the theme toggle) reads as
// on-bar without knowing it sits there. Portalled popups (the workspace list) are outside it.
import { Select } from '@base-ui/react/select';
import { CaretDownIcon, GitBranchIcon, ListIcon, MagnifyingGlassIcon } from '@phosphor-icons/react';
import { clsx } from 'clsx';
import { workspaceLabel } from '../ael/github';
import type { CheckReport, GitState } from '../ael/schema';
import { Glide } from '../atoms';
import { StatusPlate } from '../review';
import { statusOf } from '../review/status';
import { ThemeToggle } from '../theme/ThemeToggle';
import { JUMP_PLACEHOLDER } from './Jump';
import type { MarksControl } from './MarksSwitch';
import { MarksSwitch } from './MarksSwitch';

interface TopBarProps {
  ws: string;
  /** Workspace ids to switch between; empty while loading. */
  workspaces: readonly string[];
  /** Absent while loading, or where the view leaves Git state out. */
  git?: GitState;
  /** Absent while loading. */
  check?: CheckReport;
  /** Show the status only when the check is not clean (findings, read-only). */
  problemsOnly?: boolean;
  /** The marks switch: annotations every subject can show. Absent: no switch. */
  marks?: MarksControl;
  onWorkspace: (ws: string) => void;
  /**
   * One narrow row: menu, workspace, jump as an icon, theme, a terse status; no Git state and no
   * marks (the Explorer carries them).
   */
  compact?: boolean;
  /** The jump field was clicked or focused. */
  onJump: () => void;
  /** The status plate was clicked: open the check. */
  onStatus?: () => void;
  /** The revision label was clicked: open the change against it. */
  onRevision?: () => void;
  /** Compact only: open the Explorer drawer. */
  onMenu?: () => void;
}

const ON_BAR =
  '[--ael-ground:var(--ael-bar)] [--ael-ink:var(--ael-on-bar)] [--ael-secondary:var(--ael-on-bar-secondary)]';

export function TopBar({
  ws,
  workspaces,
  git,
  check,
  problemsOnly = false,
  marks,
  onWorkspace,
  compact = false,
  onJump,
  onStatus,
  onRevision,
  onMenu,
}: TopBarProps) {
  const shown =
    check !== undefined && !(problemsOnly && statusOf(check).kind === 'clean') ? check : undefined;
  const plate = shown === undefined ? null : renderStatusPlate(shown, compact, onStatus);
  if (compact) {
    return (
      <div className={clsx('flex h-10 items-center gap-2 bg-bar px-2 text-ink', ON_BAR)}>
        {onMenu !== undefined && (
          <button
            type="button"
            aria-label="Open explorer"
            onClick={onMenu}
            className="inline-flex size-10 shrink-0 items-center justify-center text-secondary"
          >
            <ListIcon size={18} aria-hidden />
          </button>
        )}
        <span className="t-strong shrink-0 pl-1 tracking-[0.04em]">AEL</span>
        <WorkspaceSwitcher ws={ws} workspaces={workspaces} onWorkspace={onWorkspace} />
        <button
          type="button"
          aria-label="Jump"
          onClick={onJump}
          className="ml-auto inline-flex size-10 shrink-0 items-center justify-center text-secondary"
        >
          <MagnifyingGlassIcon size={18} aria-hidden />
        </button>
        <ThemeToggle className="touch-hit shrink-0 text-secondary" />
        {plate}
      </div>
    );
  }
  return (
    <div
      className={clsx(
        'grid h-10 grid-cols-[minmax(0,1fr)_400px_minmax(max-content,1fr)] items-center gap-6 bg-bar px-4 text-ink',
        ON_BAR,
      )}
    >
      <div className="flex min-w-0 items-center gap-3">
        <span className="t-strong tracking-[0.04em]">AEL</span>
        <WorkspaceSwitcher ws={ws} workspaces={workspaces} onWorkspace={onWorkspace} />
        {git !== undefined && <GitLabel git={git} onClick={onRevision} />}
      </div>
      <button
        type="button"
        onClick={onJump}
        aria-label="Jump"
        aria-keyshortcuts="Meta+K Control+K"
        className="flex h-[26px] items-center gap-2 border border-on-bar-secondary pr-1 pl-2 text-secondary hover:text-ink"
      >
        <MagnifyingGlassIcon size={14} aria-hidden className="shrink-0" />
        {/* The label says "Jump"; the field-like text only adds the ellipsis, so it is not read twice. */}
        <span aria-hidden className="t-label">
          {JUMP_PLACEHOLDER}
        </span>
        <kbd
          aria-hidden
          className="ml-auto border border-on-bar-secondary px-1 font-sans text-[11px] leading-4 text-secondary"
        >
          ⌘K
        </kbd>
      </button>
      <div className="flex items-center justify-end gap-5 whitespace-nowrap">
        {marks !== undefined && <MarksSwitch marks={marks} onBar />}
        <ThemeToggle />
        {plate}
      </div>
    </div>
  );
}

/** The status plate; with `onStatus`, a button that opens the check. */
function renderStatusPlate(check: CheckReport, compact: boolean, onStatus?: () => void) {
  if (onStatus === undefined) {
    return <StatusPlate check={check} compact tiny={compact} />;
  }
  return (
    <button
      type="button"
      onClick={onStatus}
      className="flex shrink-0 items-center pointer-coarse:h-10"
    >
      <StatusPlate check={check} compact tiny={compact} />
      {/* After the plate, so the button's name starts with what it shows. */}
      <span className="sr-only">, open the check</span>
    </button>
  );
}

function WorkspaceSwitcher({
  ws,
  workspaces,
  onWorkspace,
}: Pick<TopBarProps, 'ws' | 'workspaces' | 'onWorkspace'>) {
  return (
    <Select.Root
      value={ws}
      items={workspaces.map((w) => ({ value: w, label: workspaceLabel(w) }))}
      onValueChange={(next) => {
        if (next !== null && next !== ws) {
          onWorkspace(next);
        }
      }}
    >
      <Select.Trigger
        aria-label="Workspace"
        title={workspaceLabel(ws)}
        className="flex min-w-0 max-w-[260px] items-center gap-1 pointer-coarse:h-10"
      >
        <Select.Value className="t-strong truncate" />
        <Select.Icon className="shrink-0 text-secondary">
          <CaretDownIcon size={12} aria-hidden />
        </Select.Icon>
      </Select.Trigger>
      <Select.Portal>
        <Select.Positioner
          side="bottom"
          align="start"
          sideOffset={8}
          alignItemWithTrigger={false}
          className="z-50"
        >
          <Select.Popup className="surface-popup motion-popup min-w-[160px] py-1">
            <Glide source="highlighted" fill="bg-selection">
              <Select.List>
                {workspaces.map((workspace) => (
                  <Select.Item
                    key={workspace}
                    value={workspace}
                    className="t-body flex h-7 cursor-default items-center px-3 data-selected:t-strong pointer-coarse:h-10"
                  >
                    <Select.ItemText>{workspaceLabel(workspace)}</Select.ItemText>
                  </Select.Item>
                ))}
              </Select.List>
            </Glide>
          </Select.Popup>
        </Select.Positioner>
      </Select.Portal>
    </Select.Root>
  );
}

function GitLabel({ git, onClick }: { git: GitState; onClick?: () => void }) {
  const where = git.branch ?? git.head?.slice(0, 7);
  if (where === undefined) {
    return null;
  }
  // The branch by its icon; uncommitted work adds a square after the name, and nothing when clean.
  const text = (
    <>
      <GitBranchIcon size={14} aria-hidden className="shrink-0" />
      <span className="truncate">{where}</span>
      {git.dirty && (
        <span
          role="img"
          aria-label="Uncommitted changes"
          title="Uncommitted changes"
          className="size-1.5 shrink-0 bg-ink"
        />
      )}
    </>
  );
  if (onClick === undefined) {
    return <span className="t-label flex min-w-0 items-center gap-1.5">{text}</span>;
  }
  return (
    <button
      type="button"
      onClick={onClick}
      title="Review the change against HEAD"
      className="t-label flex min-w-0 items-center gap-1.5 hover:text-on-bar"
    >
      {text}
    </button>
  );
}
