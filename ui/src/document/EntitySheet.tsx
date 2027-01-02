// One entity as a typeset specification page: heading, the statement and when it
// holds, description and rationale, the prose fields, the field table, the kind's section, then
// extension fields under the subtype's label.
import { clsx } from 'clsx';
import type { ReactNode } from 'react';
import { useState } from 'react';
import { staticDemo } from '../ael/api';
import { regimesOf } from '../ael/body';
import type { EntityKey } from '../ael/keys';
import { keyOf } from '../ael/keys';
import { fieldLabel, words } from '../ael/labels';
import type { Entity, ShowEntityDetail } from '../ael/schema';
import { titleOf } from '../ael/title';
import { HoldsIn, KindIcon, KindName, Prose, Ref, useScope } from '../atoms';
import { FieldValue } from './FieldValue';
import type { FieldRow } from './fields';
import { classifyFields } from './fields';
import { Group, Row, Rows } from './layout';
import { SourceSnippet } from './SourceSnippet';
import { useSections } from './sections';

const TITLE = {
  page: { serif: 't-title', mono: 't-title-mono' },
  compact: { serif: 't-subtitle', mono: 't-subtitle-mono' },
} as const;

/**
 * The components that hold the entity, outermost first, each joined to the one it holds and the
 * last to the entity's own icon, `icon` wide.
 */
function Holders({ holders, icon }: { holders: readonly EntityKey[]; icon: number }) {
  return (
    <ol aria-label="Part of" className="flex flex-col">
      {holders.map((holder) => (
        <li
          key={keyOf(holder)}
          className="relative mb-2 flex h-6 min-w-0 items-center"
          style={{ paddingLeft: (icon - 14) / 2 }}
        >
          <Ref entityKey={holder} fit />
          <span
            aria-hidden
            className="absolute top-5 h-4 w-px bg-rail"
            style={{ left: icon / 2 - 0.5 }}
          />
        </li>
      ))}
    </ol>
  );
}

function Heading({
  entity,
  compact,
  holders,
}: {
  entity: Entity;
  compact: boolean;
  holders: readonly EntityKey[];
}) {
  const HeadingTag = compact ? 'h2' : 'h1';
  const { kind } = entity.key;
  const title = titleOf(entity);
  const regimes = regimesOf(entity.body);
  const icon = compact ? 18 : 22;
  return (
    <header className="flex flex-col">
      {holders.length > 0 && <Holders holders={holders} icon={icon} />}
      <HeadingTag className={clsx('flex items-start', compact ? 'gap-2' : 'gap-2.5')}>
        {/* Level with the title's first line. */}
        <span
          data-title-icon
          className={clsx('flex shrink-0 items-center', compact ? 'h-[26px]' : 'h-8')}
        >
          <KindIcon kind={kind} size={icon} />
        </span>
        <span className={TITLE[compact ? 'compact' : 'page'][title.mono ? 'mono' : 'serif']}>
          {title.text}
        </span>
      </HeadingTag>
      <p className="mt-0.5 flex flex-wrap items-baseline gap-x-2">
        <KindName entity={entity} />
        <span className="t-mono-s">{keyOf(entity.key)}</span>
        {entity.subtype !== undefined && <span className="t-mono-s">{entity.subtype}</span>}
      </p>
      <p className="mt-3 max-w-[640px]">
        <Prose text={entity.statement} />
      </p>
      {regimes.length > 0 && (
        <div className="mt-2 max-w-[640px]">
          <HoldsIn regimes={regimes} />
        </div>
      )}
    </header>
  );
}

function ProseGroup({ label, text }: { label: string; text: string }) {
  return (
    <Group label={label}>
      <p className="max-w-[640px]">
        <Prose text={text} />
      </p>
    </Group>
  );
}

function FieldTable({ rows }: { rows: FieldRow[] }) {
  return (
    <Rows>
      {rows.map((row) => (
        <Row key={row.field} label={fieldLabel(row.field)}>
          <FieldValue field={row.field} value={row.value} />
        </Row>
      ))}
    </Rows>
  );
}

/**
 * Fills its host's width. `afterHeading` follows the statement (the shell
 * puts the marks there).
 */
export function EntitySheet({
  detail,
  compact = false,
  holders = [],
  afterHeading,
}: {
  detail: ShowEntityDetail;
  /** Beside the page it belongs to: a smaller title, under that page's own heading. */
  compact?: boolean;
  /** The components that hold the entity, outermost first. */
  holders?: readonly EntityKey[];
  afterHeading?: ReactNode;
}) {
  const { entity } = detail;
  const section = useSections()[entity.key.kind];
  const fields = classifyFields(entity, section?.owns);
  // The holders over the title name the owner.
  const table = fields.table.filter(({ field }) => field !== 'owner' || holders.length === 0);
  return (
    <article className="flex flex-col">
      <Heading entity={entity} compact={compact} holders={holders} />
      {afterHeading}
      {staticDemo && !compact && entity.loc !== undefined && entity.loc.line > 0 && (
        <SpecSource loc={entity.loc} />
      )}
      {entity.description !== undefined && (
        <ProseGroup label="description" text={entity.description} />
      )}
      {entity.rationale !== undefined && !section?.drawsRationale && (
        <ProseGroup label="rationale" text={entity.rationale} />
      )}
      {fields.prose.map((proseItem) => (
        <ProseGroup
          key={proseItem.field}
          label={fieldLabel(proseItem.field)}
          text={proseItem.text}
        />
      ))}
      {table.length > 0 && (
        <div className="pt-6">
          <FieldTable rows={table} />
        </div>
      )}
      {fields.section.length > 0 && section?.render(detail)}
      {fields.extra.length > 0 && (
        <Group label={words(entity.subtype ?? 'extra')}>
          <FieldTable rows={fields.extra} />
        </Group>
      )}
    </article>
  );
}

function SpecSource({ loc }: { loc: NonNullable<Entity['loc']> }) {
  const { ws } = useScope();
  const [open, setOpen] = useState(false);
  return (
    <div className="mt-3 flex flex-col gap-1">
      <button
        type="button"
        aria-expanded={open}
        aria-label={open ? 'Hide spec source' : 'Show spec source'}
        className="t-mono-s self-start text-secondary hover:text-ink"
        onClick={() => setOpen(!open)}
      >
        {loc.file}:{loc.line}
      </button>
      {open && <SourceSnippet ws={ws} file={loc.file} start={loc.line} end={loc.line + 23} />}
    </div>
  );
}
