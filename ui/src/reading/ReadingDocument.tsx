// The whole reading document: the ordered sections, each entity a passage under the current
// settings. Pure presentation: selection and landing come in, clicks go out. Only the passages
// near the view mount (`window`): a 300-entity spec stays a few hundred elements, not twenty
// thousand, so a theme flip, a hover or a click restyles and re-renders what the reader sees.
import { memo, useRef, useState } from 'react';
import type { Graph } from '../ael/graph';
import { keyOf } from '../ael/keys';
import type { AgentDiagnostic, CheckReport } from '../ael/schema';
import type { Density } from '../document/fields';
import type { ItemStyle } from './DocItem';
import { DocSection } from './DocSection';
import { ExpansionMemoryProvider } from './Inline';
import type { Section } from './order';
import { entitiesOf } from './order';
import type { PassageProps } from './PassageView';
import { Passage } from './PassageView';
import { PassageWindowProvider, usePassageWindow, Windowed } from './window';

interface ReadingDocumentProps {
  graph: Graph;
  sections: readonly Section[];
  density: Density;
  item: ItemStyle;
  check?: CheckReport;
  selected?: string;
  onOpen?: (key: string, target?: string) => void;
  /** Relation lines list incoming relations too (no margin shows them). */
  incoming?: boolean;
}

/** Passages either side of the reader's place that mount whatever the view: a landing is whole. */
const AROUND = 6;
const NONE: readonly AgentDiagnostic[] = [];

/** The check's findings by entity, once per report rather than once per passage. */
function findingsByEntity(check: CheckReport | undefined): Map<string, AgentDiagnostic[]> {
  const by = new Map<string, AgentDiagnostic[]>();
  if (check === undefined) {
    return by;
  }
  for (const diagnostic of check.diagnostics) {
    if (diagnostic.entity === null) {
      continue;
    }
    const key = keyOf(diagnostic.entity);
    const list = by.get(key);
    if (list === undefined) {
      by.set(key, [diagnostic]);
    } else {
      list.push(diagnostic);
    }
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
const DocPassage = memo(function BoundDocPassage({ entityKey, onOpen, ...props }: DocPassageProps) {
  return <Passage {...props} onOpen={(target) => onOpen?.(entityKey, target)} />;
});

export function ReadingDocument({
  graph,
  sections,
  density,
  item,
  check,
  selected,
  onOpen,
  incoming = true,
}: ReadingDocumentProps) {
  const host = useRef<HTMLDivElement>(null);
  const win = usePassageWindow(host);
  const [memory] = useState(() => new Map<string, string[]>());
  const findings = findingsByEntity(check);
  const order = entitiesOf(sections).map((d) => keyOf(d.entity.key));
  const at = selected === undefined ? -1 : order.indexOf(selected);
  const landing = new Set(at < 0 ? [] : order.slice(Math.max(0, at - AROUND), at + AROUND + 1));
  return (
    <PassageWindowProvider value={win}>
      <ExpansionMemoryProvider value={memory}>
        <div ref={host} className="flex flex-col">
          {sections.map((section) => (
            <DocSection
              key={section.id}
              section={section}
              item={item}
              renderItem={(detail, ctx) => {
                const key = keyOf(detail.entity.key);
                return (
                  <Windowed
                    detail={detail}
                    graph={graph}
                    incoming={incoming}
                    density={density}
                    lead={ctx.lead !== undefined}
                    forced={landing.has(key)}
                  >
                    <DocPassage
                      entityKey={key}
                      detail={detail}
                      graph={graph}
                      density={density}
                      item={item}
                      findings={findings.get(key) ?? NONE}
                      selected={key === selected}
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
