// The relation line under a document item, drawn in one of the STYLE options. Content comes
// from `chipLine` (chips.ts); every style renders every content. Each chip is a button whose
// accessible name says the relation in words.
import { ArrowLeftIcon, ArrowRightIcon, ArrowsLeftRightIcon } from '@phosphor-icons/react';
import type { ReactNode } from 'react';
import { ForbidIcon, KindIcon } from '../atoms';
import type { Chip, ChipLine } from './chips';
import type { ChipArrow, ChipStyle } from './options';
import { CHIP_TEXT, tone } from './tone';

interface RelationChipsProps {
  line: ChipLine;
  style: ChipStyle;
  /** The glyph each chip ends with. */
  arrow: ChipArrow;
  /** Accessible name of the row: "Relations of BGSAVE". */
  label: string;
  onPick?: (target: string) => void;
}

interface ChipProps {
  chip: Chip;
  arrow: ChipArrow;
  pressed: boolean;
  onPick: ((target: string) => void) | undefined;
}

/** Shared button behaviour; the style supplies classes and content. */
function ChipButton({
  chip,
  pressed,
  onPick,
  className,
  children,
}: ChipProps & { className: string; children: ReactNode }) {
  return (
    <button
      type="button"
      aria-label={chip.label}
      aria-pressed={pressed}
      data-chip={chip.target}
      onClick={() => onPick?.(chip.target)}
      className={`touch-hit relative inline-flex shrink-0 cursor-pointer items-center whitespace-nowrap transition-colors duration-100 ${className}`}
    >
      {children}
    </button>
  );
}

const GLYPH = { out: ArrowRightIcon, in: ArrowLeftIcon, both: ArrowsLeftRightIcon };

/** The chip's closing glyph under the ARROW option; nothing when the option or the data has none. */
function Arrow({
  chip,
  arrow,
  className = 'opacity-70',
}: Pick<ChipProps, 'chip' | 'arrow'> & { className?: string }) {
  const dir = arrow === 'right' ? 'out' : arrow === 'dir' ? chip.dir : undefined;
  if (dir === undefined) return null;
  const Glyph = GLYPH[dir];
  return <Glyph size={12} aria-hidden className={`shrink-0 ${className}`} />;
}

/** Names on a chip: medium weight, mono titles in mono. One inline run, so the separators keep
 * their spaces inside flex rows. */
function Names({ chip }: { chip: Chip }) {
  const names = chip.names ?? [];
  return (
    <span>
      {names.map((n, i) => (
        <span key={n.text}>
          <span className={n.mono ? 'font-mono text-[11px]' : 'font-medium'}>{n.text}</span>
          {i < names.length - 1 ? ', ' : ''}
        </span>
      ))}
    </span>
  );
}

/** "more" for the fold chip; otherwise the verb and names the content asks for; then the arrow. */
function Words({ chip, arrow, dim }: Pick<ChipProps, 'chip' | 'arrow'> & { dim?: string }) {
  return (
    <>
      {chip.target === 'all' ? (
        <span>more</span>
      ) : (
        <>
          {chip.verb !== undefined && <span>{chip.verb}</span>}
          {chip.names !== undefined && <Names chip={chip} />}
        </>
      )}
      <Arrow chip={chip} arrow={arrow} className={dim} />
    </>
  );
}

/** Errors: a hazard block; warnings: a 1.5px ink outline; then the rule. Same in every style. */
function StateChip(p: ChipProps) {
  const { chip } = p;
  const error = chip.tone === 'error';
  return (
    <ChipButton
      {...p}
      className={`h-5 gap-1.5 pr-1.5 ${CHIP_TEXT} text-ink ${error ? 'pl-0' : 'border-[1.5px] border-ink pl-1.5'} hover:bg-panel aria-pressed:bg-selection`}
    >
      {error && <span aria-hidden className="hazard h-5 w-2.5 shrink-0" />}
      <span>{chip.text}</span>
      <Arrow chip={chip} arrow={p.arrow} />
    </ChipButton>
  );
}

/** Content shared by the boxed styles: icon, then words. */
function IconWords({ p, icon, dim }: { p: ChipProps; icon: string; dim?: string }) {
  return (
    <>
      {p.chip.forbid === true ? (
        <ForbidIcon size={12} className={p.pressed ? 'text-on-invert' : ''} />
      ) : (
        p.chip.icon !== undefined && <KindIcon kind={p.chip.icon} className={icon} />
      )}
      <Words chip={p.chip} arrow={p.arrow} dim={dim} />
    </>
  );
}

const PRESSED_FILL =
  'aria-pressed:bg-accent aria-pressed:text-on-invert aria-pressed:border-accent';

const STYLES: Record<ChipStyle, (p: ChipProps) => ReactNode> = {
  hairline: (p) => {
    const t = tone(p.chip.layer);
    return (
      <ChipButton
        {...p}
        className={`h-5 gap-1 border px-1.5 ${CHIP_TEXT} text-ink ${t.border} ${t.hoverTint} ${PRESSED_FILL}`}
      >
        <IconWords p={p} icon={p.pressed ? 'text-on-invert' : t.text} />
      </ChipButton>
    );
  },
  tint: (p) => {
    const t = tone(p.chip.layer);
    return (
      <ChipButton
        {...p}
        className={`h-5 gap-1 border border-transparent px-1.5 ${CHIP_TEXT} text-ink ${t.tint} ${t.hoverBorder} ${PRESSED_FILL}`}
      >
        <IconWords p={p} icon={p.pressed ? 'text-on-invert' : t.text} />
      </ChipButton>
    );
  },
  solid: (p) => {
    const t = tone(p.chip.layer);
    return (
      <ChipButton
        {...p}
        className={`h-5 gap-1 px-1.5 ${CHIP_TEXT} font-medium text-on-invert ${t.bg} hover:bg-invert aria-pressed:bg-accent`}
      >
        <IconWords p={p} icon="text-on-invert" dim="opacity-80" />
      </ChipButton>
    );
  },
  ink: (p) => {
    const t = tone(p.chip.layer);
    return (
      <ChipButton
        {...p}
        className={`h-5 gap-1 bg-invert px-1.5 ${CHIP_TEXT} text-on-invert hover:bg-secondary aria-pressed:bg-accent`}
      >
        <IconWords p={p} icon={p.pressed ? 'text-on-invert' : t.textInv} />
      </ChipButton>
    );
  },
  ticket: (p) => {
    const t = tone(p.chip.layer);
    const notch = (x: string) =>
      `radial-gradient(circle at ${x} 0, #0000 3px, #000 3.5px) top / 100% 51% no-repeat, radial-gradient(circle at ${x} 100%, #0000 3px, #000 3.5px) bottom / 100% 51% no-repeat`;
    return (
      <ChipButton {...p} className={`group h-5 ${CHIP_TEXT} text-ink`}>
        <span
          style={{ mask: notch('100%') }}
          className={`inline-flex h-5 items-center gap-1 pr-2 pl-1.5 ${t.tint} group-aria-pressed:bg-selection`}
        >
          {p.chip.icon !== undefined && <KindIcon kind={p.chip.icon} className={t.text} />}
          {/* The arrow sits in the stub instead. */}
          <Words chip={p.chip} arrow="none" />
        </span>
        <span
          style={{ mask: notch('0') }}
          className={`inline-flex h-5 min-w-5 items-center justify-center border-ground border-l border-dashed px-1.5 text-on-invert ${t.bg} group-hover:bg-invert group-aria-pressed:bg-accent`}
        >
          <Arrow chip={p.chip} arrow={p.arrow} className="" />
        </span>
      </ChipButton>
    );
  },
  strip: (p) => {
    const t = tone(p.chip.layer);
    return (
      <ChipButton
        {...p}
        className={`h-[22px] gap-1 border-t-2 bg-panel px-2 ${CHIP_TEXT} text-ink ${t.border} hover:bg-selection aria-pressed:border-accent aria-pressed:bg-accent aria-pressed:text-on-invert`}
      >
        <IconWords p={p} icon={p.pressed ? 'text-on-invert' : t.text} />
      </ChipButton>
    );
  },
  pill: (p) => {
    const t = tone(p.chip.layer);
    return (
      <ChipButton
        {...p}
        className={`h-[22px] gap-1 rounded-[999px] border border-transparent pr-2.5 pl-2 ${CHIP_TEXT} text-ink ${t.tint} ${t.hoverBorder} ${PRESSED_FILL}`}
      >
        <IconWords p={p} icon={p.pressed ? 'text-on-invert' : t.text} />
      </ChipButton>
    );
  },
  caps: (p) => {
    const t = tone(p.chip.layer);
    const caps = p.chip.target === 'all' ? 'more' : p.chip.verb;
    return (
      <ChipButton {...p} className="group h-5 items-baseline gap-1.5 aria-pressed:bg-selection">
        {caps !== undefined && (
          <span
            className={`font-semibold text-[10.5px] uppercase leading-4 tracking-[0.06em] ${t.text} [font-feature-settings:'case']`}
          >
            {caps}
          </span>
        )}
        {p.chip.names !== undefined && p.chip.target !== 'all' && (
          <span
            className={`${CHIP_TEXT} text-ink underline decoration-transparent decoration-[1.5px] underline-offset-[3px] ${t.groupHoverDecoration} group-aria-pressed:decoration-accent`}
          >
            <Names chip={p.chip} />
          </span>
        )}
        {p.chip.icon !== undefined && p.chip.verb === undefined && (
          <KindIcon kind={p.chip.icon} className={`self-center ${t.text}`} />
        )}
        <span className={`self-center ${t.text}`}>
          <Arrow chip={p.chip} arrow={p.arrow} className="block" />
        </span>
      </ChipButton>
    );
  },
  tab: (p) => {
    const t = tone(p.chip.layer);
    return (
      <ChipButton
        {...p}
        className={`h-5 gap-1 border-l-[3px] pr-1.5 pl-1.5 ${CHIP_TEXT} text-ink ${t.border} hover:bg-panel aria-pressed:border-accent aria-pressed:bg-selection`}
      >
        <IconWords p={p} icon={t.text} dim="text-secondary" />
      </ChipButton>
    );
  },
  stamp: (p) => {
    const t = tone(p.chip.layer);
    return (
      <ChipButton
        {...p}
        className="h-5 gap-1 border-[1.5px] border-ink px-1.5 font-mono text-[10.5px] text-ink uppercase leading-4 hover:bg-invert hover:text-on-invert aria-pressed:border-accent aria-pressed:text-accent"
      >
        <IconWords p={p} icon={p.pressed ? 'text-accent' : t.text} dim="" />
      </ChipButton>
    );
  },
  prose: (p) => {
    const t = tone(p.chip.layer);
    const names = p.chip.names ?? [];
    const underline = `text-ink underline decoration-[1.5px] underline-offset-[3px] ${names.length > 0 ? t.decoration : 'decoration-transparent'} group-hover:decoration-ink group-aria-pressed:decoration-accent`;
    return (
      <ChipButton {...p} className="group h-5 gap-1 text-[12px] leading-5 text-secondary">
        {p.chip.target === 'all' ? (
          <span className={underline}>and more</span>
        ) : (
          <>
            {p.chip.icon !== undefined && p.chip.verb === undefined && (
              <KindIcon kind={p.chip.icon} className={t.text} />
            )}
            {names.length > 0 ? (
              <>
                {p.chip.verb !== undefined && <span>{p.chip.verb}</span>}
                <span className={underline}>{names.map((n) => n.text).join(', ')}</span>
              </>
            ) : (
              p.chip.verb !== undefined && <span className={underline}>{p.chip.verb}</span>
            )}
          </>
        )}
        <Arrow chip={p.chip} arrow={p.arrow} />
      </ChipButton>
    );
  },
};

/** Gap between runs (state chips, outgoing, incoming), and between chips of a run. */
const RUN_GAP: Record<ChipStyle, string> = {
  hairline: 'gap-1.5',
  tint: 'gap-1.5',
  solid: 'gap-1.5',
  ink: 'gap-1.5',
  ticket: 'gap-1.5',
  strip: 'gap-0.5',
  pill: 'gap-1.5',
  caps: 'gap-x-3',
  tab: 'gap-1.5',
  stamp: 'gap-1.5',
  prose: 'gap-x-2.5',
};

export function RelationChips({ line, style, arrow, label, onPick }: RelationChipsProps) {
  const Draw = STYLES[style];
  return (
    // biome-ignore lint/a11y/useSemanticElements: a labelled run of buttons, not a form fieldset
    <div role="group" aria-label={label} className="flex flex-wrap items-center gap-x-4 gap-y-1.5">
      {line.runs.map((run, i) => (
        <div
          // biome-ignore lint/suspicious/noArrayIndexKey: runs are positional (state, out, in)
          key={i}
          className={`flex flex-wrap items-center gap-y-1.5 ${RUN_GAP[style]}`}
        >
          {run.dir !== undefined && <RunMark dir={run.dir} />}
          {run.chips.map((chip) => {
            const props: ChipProps = {
              chip,
              arrow,
              // The reading view has no chip target to mark, so every chip draws unpressed.
              pressed: false,
              onPick,
            };
            return chip.tone !== undefined ? (
              <StateChip key={chip.target} {...props} />
            ) : (
              <Draw key={chip.target} {...props} />
            );
          })}
        </div>
      ))}
    </div>
  );
}

function RunMark({ dir }: { dir: 'out' | 'in' }) {
  const Arrow = dir === 'out' ? ArrowRightIcon : ArrowLeftIcon;
  return (
    <span
      className="inline-flex items-center text-tertiary"
      title={dir === 'out' ? 'outgoing' : 'incoming'}
    >
      <Arrow size={12} weight="bold" aria-hidden />
    </span>
  );
}
