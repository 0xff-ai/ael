import type { MapLockStatus, MapReport, MapRule } from '../ael/schema';
import { Prose, Ref, Stamp } from '../atoms';
import { ContractField, ContractRefs, ContractText } from './contractParts';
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
      <MapRules label="Constraints" rules={map.constraints} />
      <MapRules label="Invariants" rules={map.invariants} />
      {map.external_components && (
        <Section label="External components">
          <ContractRefs keys={map.external_components.map(componentKey)} />
        </Section>
      )}
      {map.forbidden_effects && (
        <Section label="Forbidden effects">
          <ul className="flex flex-col gap-1.5">
            {map.forbidden_effects.map(({ entity, effects }) => (
              <li
                key={entity}
                className="flex flex-wrap items-baseline gap-x-3 gap-y-1.5 wrap-anywhere"
              >
                <Ref entityKey={entity} tone="forbid" />
                {effects.map((effect) => (
                  <Stamp key={effect} tone="direct">
                    {effect}
                  </Stamp>
                ))}
              </li>
            ))}
          </ul>
        </Section>
      )}
    </section>
  );
}

function MapRules({ label, rules }: { label: string; rules?: readonly MapRule[] }) {
  if (rules === undefined || rules.length === 0) return null;
  return (
    <Section label={label}>
      <ul className="flex flex-col gap-2">
        {rules.map((rule) => (
          <li key={rule.entity} className="flex min-w-0 flex-col gap-0.5 wrap-anywhere">
            <ContractRefs keys={[rule.entity]} />
            <Prose text={rule.statement} />
            {rule.scope && (
              <ContractRefs
                keys={rule.scope.map((key) => (key.includes('.') ? key : componentKey(key)))}
              />
            )}
          </li>
        ))}
      </ul>
    </Section>
  );
}
