// `/w/$ws` with no view: the system at a glance. The check and its coverage, root components with
// the code they own, then the boundary matrix. The system map below it carries the rules.
import { Link } from '@tanstack/react-router';
import type { ReactNode } from 'react';
import type { Graph } from '../ael/graph';
import type { CheckReport, MapComponent, MapReport } from '../ael/schema';
import { carried, shellSearch } from '../ael/search';
import { CapsLabel, FileLink, useScope } from '../atoms';
import { BoundaryMatrix } from '../diagrams';
import { CoverageMeter, StatusPlate } from '../review';
import { StubRow } from './StubRow';

export function Overview({
  graph,
  map,
  check,
}: {
  graph: Graph;
  map: MapReport;
  /** Absent while loading. */
  check?: CheckReport;
}) {
  const roots = map.components.filter((c) => c.parent == null);
  const stubs = (components: readonly MapComponent[]) =>
    components.flatMap((c) => {
      const key = `component.${c.id}`;
      const detail = graph.get(key);
      if (detail === undefined) return [];
      const owns = c.owns ?? [];
      return [
        <StubRow key={key} detail={detail}>
          {owns.length > 0 && (
            <span className="flex min-w-0 flex-wrap gap-x-3 pl-6 sm:pl-0">
              {owns.map((glob) => (
                <FileLink key={glob} path={glob} />
              ))}
            </span>
          )}
        </StubRow>,
      ];
    });
  return (
    <div className="flex flex-col gap-6">
      {check !== undefined && (
        <div className="flex flex-col gap-3">
          <StatusPlate check={check} />
          {check.status === 'evaluated' && (
            <CoverageMeter coverage={check.coverage} label={check.coverage_label} />
          )}
        </div>
      )}
      {roots.length > 0 && <Group label="Root components">{stubs(roots)}</Group>}
      <BoundaryMatrix graph={graph} action={<GraphLink />} />
    </div>
  );
}

/** To the atlas, where the same boundaries are drawn as edges. */
function GraphLink() {
  const { ws } = useScope();
  return (
    <Link
      to="/w/$ws"
      params={{ ws }}
      search={(prev) => ({ ...carried(shellSearch.parse(prev)), view: 'graph' as const })}
      className="t-label underline decoration-accent decoration-[1.5px] underline-offset-[3px]"
    >
      Graph
    </Link>
  );
}

function Group({ label, children }: { label: string; children: ReactNode }) {
  return (
    <section className="flex flex-col gap-1.5">
      <h2>
        <CapsLabel>{label}</CapsLabel>
      </h2>
      <div className="flex flex-col">{children}</div>
    </section>
  );
}
