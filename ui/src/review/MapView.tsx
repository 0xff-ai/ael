import type { MapLockStatus, MapReport } from '../ael/schema';
import { Stamp } from '../atoms';
import {
  ContractField,
  ContractRefs,
  ContractText,
  ForbiddenEffects,
  Rules,
} from './contractParts';
import { Section } from './parts';

const LOCK_LABEL: Record<MapLockStatus, string> = {
  present: 'present (unverified)',
  missing: 'missing',
  unreadable: 'unreadable',
};

const componentKey = (id: string) => `component.${id}`;

export function MapView({ map }: { map: MapReport }) {
  return (
    <section
      aria-label="System rules"
      data-testid="system-map"
      className="flex min-w-0 flex-col gap-4 border-t border-rail pt-4"
    >
      <header className="flex flex-col gap-1">
        <h2 className="t-subtitle">System rules</h2>
        <ContractText>{map.system}</ContractText>
      </header>
      <dl className="flex flex-col gap-1.5">
        <ContractField label="Lock">
          <Stamp tone="inherited">{LOCK_LABEL[map.lock_status]}</Stamp>
        </ContractField>
        {map.corpus_status === 'partial' && (
          <ContractField label="Spec">
            <Stamp tone="inherited">incomplete</Stamp>
          </ContractField>
        )}
      </dl>
      <Rules label="Constraints" rules={map.constraints} />
      <Rules label="Invariants" rules={map.invariants} />
      {map.external_components && (
        <Section label="External components">
          <ContractRefs keys={map.external_components.map(componentKey)} />
        </Section>
      )}
      <ForbiddenEffects rules={map.forbidden_effects} />
    </section>
  );
}
