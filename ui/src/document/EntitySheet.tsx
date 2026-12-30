// One entity as a typeset specification page: breadcrumb, heading, the statement and when it
// holds, description and rationale, the prose fields, the field table, the kind's section, then
// extension fields under the subtype's label.
import type { ReactNode } from 'react';
import { useState } from 'react';
import { staticDemo } from '../ael/api';
import { regimesOf } from '../ael/body';
import type { EntityKind } from '../ael/keys';
import { keyOf, layerOf } from '../ael/keys';
import type { Entity, ShowEntityDetail } from '../ael/schema';
import { titleOf } from '../ael/title';
import { CapsLabel, HoldsIn, KindIcon, Prose, useScope } from '../atoms';
import { FieldValue } from './FieldValue';
import type { FieldRow } from './fields';
import { classifyFields, fieldLabel } from './fields';
import { Group, Row, Rows } from './layout';
import { SourceSnippet } from './SourceSnippet';
import { useSections } from './sections';

const plural = (kind: EntityKind): string => `${kind}s`;

function Heading({ entity }: { entity: Entity }) {
  const { kind } = entity.key;
  const title = titleOf(entity);
  const regimes = regimesOf(entity.body);
  return (
    <header className="flex flex-col">
      <CapsLabel>
        {layerOf(kind)} › {plural(kind)}
      </CapsLabel>
      <h1 className="mt-1.5 flex items-center gap-2.5">
        <KindIcon kind={kind} size={22} />
        <span
          className={title.mono ? 'font-medium font-mono text-[22px] leading-[32px]' : 't-title'}
        >
          {title.text}
        </span>
      </h1>
      <p className="mt-0.5 flex flex-wrap items-baseline gap-x-2">
        <span className="t-mono-s">{keyOf(entity.key)}</span>
        {entity.subtype !== undefined && <span className="t-mono-s">{entity.subtype}</span>}
      </p>
      <p className="mt-3 max-w-[640px]">
        <Prose text={entity.statement} className="t-lead" />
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
 * puts the marks and the grounding strip there).
 */
export function EntitySheet({
  detail,
  afterHeading,
}: {
  detail: ShowEntityDetail;
  afterHeading?: ReactNode;
}) {
  const { entity } = detail;
  const section = useSections()[entity.key.kind];
  const fields = classifyFields(entity, section?.owns);
  return (
    <article className="flex flex-col">
      <Heading entity={entity} />
      {afterHeading}
      {staticDemo && entity.loc !== undefined && entity.loc.line > 0 && (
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
      {fields.table.length > 0 && (
        <div className="pt-6">
          <FieldTable rows={fields.table} />
        </div>
      )}
      {fields.section.length > 0 && section?.render(detail)}
      {fields.extra.length > 0 && (
        <Group label={fieldLabel(entity.subtype ?? 'extra')}>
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
