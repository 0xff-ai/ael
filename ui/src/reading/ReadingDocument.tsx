// The whole reading document: the ordered sections, each entity a passage under the current
// settings. Pure presentation: selection and landing come in, clicks go out. Only the passages
// near the view mount (`window`): a 300-entity spec stays a few hundred elements, not twenty
// thousand, so a theme flip, a hover or a click restyles and re-renders what the reader sees.
import { memo, useRef, useState } from 'react';
import type { Graph } from '../ael/graph';
import { keyOf } from '../ael/keys';
import type { AgentDiagnostic, CheckReport } from '../ael/schema';
import { HOSTED, ITEM_GAP } from './DocItem';
import { DocSection } from './DocSection';
import { ExpansionMemoryProvider } from './Inline';
import type { Design } from './options';
import type { Section } from './order';
import { Passage, type PassageProps } from './PassageView';
import type { Placement } from './passage';
import { PassageWindowProvider, usePassageWindow, Windowed } from './window';

interface ReadingDocumentProps {
  graph: Graph;
  sections: readonly Section[];
  placement: Placement;
  design: Design;
  check?: CheckReport;
  selected?: string;
  onOpen?: (key: string, target?: string) => void;
  /** Relation lines list incoming relations too (no margin shows them). */
  incoming?: boolean;
}

/** Passages either side of the reader's place that mount whatever the view: a landing is whole. */
const AROUND = 6;
const NONE: readonly AgentDiagnostic[] = [];

/** Every passage key in reading order: a section's lead, its items, then its subsections. */
function readingOrder(sections: readonly Section[], out: string[] = []): string[] {
  for (const s of sections) {
    if (s.lead !== undefined) out.push(keyOf(s.lead.entity.key));
    for (const d of s.items) out.push(keyOf(d.entity.key));
    readingOrder(s.sections, out);
  }
  return out;
}

/** The check's findings by entity, once per report rather than once per passage. */
function findingsByEntity(check: CheckReport | undefined): Map<string, AgentDiagnostic[]> {
  const by = new Map<string, AgentDiagnostic[]>();
  if (check === undefined) return by;
  for (const d of check.diagnostics) {
    if (d.entity === null) continue;
    const key = keyOf(d.entity);
    const list = by.get(key);
    if (list === undefined) by.set(key, [d]);
    else list.push(d);
  }
  return by;
}

type DocPassageProps = Omit<PassageProps, 'onOpen'> & {
  entityKey: string;
  onOpen?: (key: string, target?: string) => void;
};

/**
 * One passage of the document. Memoized on its own props, so a new place or a new inspector
 * target re-renders the two passages it concerns, not every one.
 */
const DocPassage = memo(function DocPassage({ entityKey, onOpen, ...props }: DocPassageProps) {
  return <Passage {...props} onOpen={(target) => onOpen?.(entityKey, target)} />;
});

export function ReadingDocument({
  graph,
  sections,
  placement,
  design,
  check,
  selected,
  onOpen,
  incoming = true,
}: ReadingDocumentProps) {
  const host = useRef<HTMLDivElement>(null);
  const win = usePassageWindow(host);
  const [memory] = useState(() => new Map<string, string[]>());
  const findings = findingsByEntity(check);
  const order = readingOrder(sections);
  const at = selected === undefined ? -1 : order.indexOf(selected);
  const landing = new Set(at < 0 ? [] : order.slice(Math.max(0, at - AROUND), at + AROUND + 1));
  return (
    <PassageWindowProvider value={win}>
      <ExpansionMemoryProvider value={memory}>
        <div ref={host} className="flex flex-col">
          {sections.map((s, i) => (
            <DocSection
              key={s.id}
              section={s}
              style={design.sec}
              rule={design.rule}
              number={String(i + 1)}
              itemGap={ITEM_GAP[design.item]}
              hosted={HOSTED[design.item]}
              renderItem={(d, ctx) => {
                const key = keyOf(d.entity.key);
                return (
                  <Windowed
                    detail={d}
                    graph={graph}
                    incoming={incoming}
                    placement={placement}
                    lead={ctx.lead !== undefined}
                    forced={landing.has(key)}
                  >
                    <DocPassage
                      entityKey={key}
                      detail={d}
                      graph={graph}
                      placement={placement}
                      design={design}
                      findings={findings.get(key) ?? NONE}
                      selected={key === selected}
                      number={ctx.number}
                      lead={ctx.lead}
                      showKind={ctx.showKind}
                      onOpen={onOpen}
                      incoming={incoming}
                    />
                  </Windowed>
                );
              }}
            />
          ))}
        </div>
      </ExpansionMemoryProvider>
    </PassageWindowProvider>
  );
}
