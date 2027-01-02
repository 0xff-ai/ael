import type { RepoScan } from '../ael/schema';
import { ContractField, ContractRefs, ContractText } from './contractParts';
import { Section } from './parts';

export function RepoScanView({ scan }: { scan: RepoScan }) {
  const groups = scan.groups.items;
  const oneWay = scan.one_way_edges.items;
  const hotspots = scan.hotspots.items;
  return (
    <div className="flex min-w-0 flex-col gap-4">
      {groups.length === 0 && (
        <p className="t-label wrap-anywhere">
          Source AST scanning runs locally with the AEL CLI (`ael scan`).
        </p>
      )}
      {groups.length > 0 && (
        <Section label={`Groups (${scan.groups.total}, ${scan.group_by})`}>
          <ul>
            {groups.map((group) => (
              <li
                key={group.group}
                className="flex min-w-0 flex-col gap-1.5 border-t border-rail py-2"
              >
                <ContractText>{group.group}</ContractText>
                <dl className="flex flex-col gap-1.5">
                  {group.owners && group.owners.length > 0 && (
                    <ContractField label="Owners">
                      <ContractRefs keys={group.owners.map((id) => `component.${id}`)} />
                    </ContractField>
                  )}
                  <ContractField label="Metrics">
                    <span className="t-label tabular-nums">
                      {group.files} files · {group.loc} LOC · Ca {group.fan_in} · Ce {group.fan_out}{' '}
                      · I {group.instability}
                      {group.in_cycle ? ' · cycle' : ''}
                    </span>
                  </ContractField>
                </dl>
              </li>
            ))}
          </ul>
        </Section>
      )}
      {oneWay.length > 0 && (
        <Section label="Neutral one-way edges">
          <ul className="flex flex-col gap-2">
            {oneWay.map(({ from, to, importing_files }) => (
              <li key={`${from}:${to}`}>
                <dl className="flex flex-col gap-1.5">
                  <ContractField label="From">
                    <ContractText>{from}</ContractText>
                  </ContractField>
                  <ContractField label="To">
                    <ContractText>{to}</ContractText>
                  </ContractField>
                  <ContractField label="Files">
                    <span className="t-label tabular-nums">{importing_files}</span>
                  </ContractField>
                </dl>
              </li>
            ))}
          </ul>
        </Section>
      )}
      {hotspots.length > 0 && (
        <Section label="Git hotspots">
          <ul className="flex flex-col gap-1.5">
            {hotspots.map((row) => (
              <li key={row.file} className="flex items-baseline justify-between gap-2">
                <ContractText>{row.file}</ContractText>
                <span className="t-label tabular-nums">
                  {row.commits} commits · {row.loc} LOC
                </span>
              </li>
            ))}
          </ul>
        </Section>
      )}
    </div>
  );
}
