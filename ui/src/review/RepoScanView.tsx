import type { RepoScan } from '../ael/schema';
import { ContractField, ContractRefs, ContractText } from './contractParts';
import { Section } from './parts';

export function RepoScanView({ scan }: { scan: RepoScan }) {
  return (
    <div className="flex min-w-0 flex-col gap-4">
      {scan.message && <p className="t-label wrap-anywhere">{scan.message}</p>}
      {scan.clusters.length > 0 && (
        <Section label="Directory boundaries">
          <ul>
            {scan.clusters.map((cluster) => (
              <li
                key={cluster.directory}
                className="flex min-w-0 flex-col gap-1.5 border-t border-rail py-2"
              >
                <ContractText>{cluster.directory}</ContractText>
                <dl className="flex flex-col gap-1.5">
                  {cluster.owner && (
                    <ContractField label="Owner">
                      {cluster.owner.startsWith('component.') ? (
                        <ContractRefs keys={[cluster.owner]} />
                      ) : (
                        <span className="t-label">{cluster.owner}</span>
                      )}
                    </ContractField>
                  )}
                  <ScanPaths label="Ownership globs" paths={cluster.owns_globs} />
                  <ScanPaths label="Imports" paths={cluster.external_dir_imports} />
                </dl>
              </li>
            ))}
          </ul>
        </Section>
      )}
      {scan.subsystem_edges && (
        <Section label="Subsystem imports">
          <ul>
            {scan.subsystem_edges.map((edge) => (
              <li
                key={edge.subsystem}
                className="flex min-w-0 flex-col gap-1.5 border-t border-rail py-2"
              >
                <ContractText>{edge.subsystem}</ContractText>
                <dl className="flex flex-col gap-1.5">
                  <ScanPaths label="Imports" paths={edge.imports} />
                  <ScanPaths label="Imported by" paths={edge.imported_by} />
                </dl>
              </li>
            ))}
          </ul>
        </Section>
      )}
      {scan.candidate_forbids && (
        <Section label="Candidate forbids">
          <ul className="flex flex-col gap-2">
            {scan.candidate_forbids.map(({ from, to }) => (
              <li key={`${from}:${to}`}>
                <dl className="flex flex-col gap-1.5">
                  <ContractField label="From">
                    <ContractText>{from}</ContractText>
                  </ContractField>
                  <ContractField label="To">
                    <ContractText>{to}</ContractText>
                  </ContractField>
                </dl>
              </li>
            ))}
          </ul>
        </Section>
      )}
    </div>
  );
}

function ScanPaths({ label, paths }: { label: string; paths: string[] }) {
  if (paths.length === 0) return null;
  return (
    <ContractField label={label}>
      <div className="flex flex-wrap gap-x-3 gap-y-1.5">
        {paths.map((path) => (
          <ContractText key={path}>{path}</ContractText>
        ))}
      </div>
    </ContractField>
  );
}
