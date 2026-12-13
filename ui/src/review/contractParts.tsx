import { Fragment, type ReactNode } from 'react';
import type { ConfigGate, Effect, MapEffectForbid, MapRule, ScopedRuleDto } from '../ael/schema';
import { BoundExpr, Gate, Prose, Ref, Stamp } from '../atoms';
import { Section } from './parts';

export function Effects({ values }: { values: readonly Effect[] }) {
  return values.map((value) => (
    <Stamp key={value} tone="direct">
      {value}
    </Stamp>
  ));
}

export function ForbiddenEffects({ rules }: { rules?: readonly MapEffectForbid[] }) {
  if (!rules?.length) return null;
  return (
    <Section label="Forbidden effects">
      <ul className="flex flex-col gap-1.5">
        {rules.map(({ entity, effects }) => (
          <li
            key={entity}
            className="flex flex-wrap items-baseline gap-x-3 gap-y-1.5 wrap-anywhere"
          >
            <Ref entityKey={entity} tone="forbid" />
            <Effects values={effects} />
          </li>
        ))}
      </ul>
    </Section>
  );
}

export function Conditions({ gates }: { gates?: ConfigGate[] }) {
  if (!gates?.length) return null;
  return (
    <div className="flex flex-col gap-1">
      {gates.map((gate) => (
        <Gate key={JSON.stringify(gate)} gate={gate} />
      ))}
    </div>
  );
}

type Rule = MapRule | ScopedRuleDto;

function RuleScope({ rule }: { rule: Rule }) {
  if ('via' in rule) {
    return (
      <>
        {rule.rationale && (
          <ContractField label="Why">
            <Prose text={rule.rationale} />
          </ContractField>
        )}
        <ContractField label="Via">
          <ContractRefs keys={[rule.via]} />
        </ContractField>
      </>
    );
  }
  if (!rule.scope?.length) return null;
  return (
    <ContractField label="Scope">
      <ContractRefs
        keys={rule.scope.map((key) => (key.includes('.') ? key : `component.${key}`))}
      />
    </ContractField>
  );
}

export function Rules({ label, rules }: { label: string; rules?: readonly Rule[] }) {
  if (!rules?.length) return null;
  return (
    <Section label={label}>
      <ul className="flex flex-col gap-3">
        {rules.map((rule) => (
          <li key={rule.entity} className="flex min-w-0 flex-col gap-1.5 wrap-anywhere">
            <div className="flex flex-wrap items-baseline gap-x-3 gap-y-1">
              <ContractRefs keys={[rule.entity]} />
              {rule.category && <span className="t-label">{rule.category}</span>}
            </div>
            <Prose text={rule.statement} />
            <Conditions gates={rule.when} />
            {rule.description && <Prose text={rule.description} />}
            {rule.bounds?.map((bound) => (
              <BoundExpr key={JSON.stringify(bound)} bound={bound} />
            ))}
            <dl className="flex flex-col gap-1.5">
              <RuleScope rule={rule} />
              {rule.assumes && (
                <ContractField label="Assumes">
                  <ContractRefs keys={rule.assumes} />
                </ContractField>
              )}
            </dl>
          </li>
        ))}
      </ul>
    </Section>
  );
}

export function ContractText({ children }: { children: string }) {
  return (
    <span className="t-mono min-w-0 wrap-anywhere">
      {children.split(/(?<=::|[/_])/).map((segment, i) => (
        // biome-ignore lint/suspicious/noArrayIndexKey: segments of one string, in order
        <Fragment key={i}>
          {i > 0 && <wbr />}
          {segment}
        </Fragment>
      ))}
    </span>
  );
}

export function ContractRefs({ keys, tone }: { keys: readonly string[]; tone?: 'forbid' }) {
  return (
    <div className="flex min-w-0 flex-wrap gap-x-3 gap-y-1.5 wrap-anywhere [&_a]:min-w-0">
      {[...new Set(keys)].map((key) => (
        <Ref key={key} entityKey={key} tone={tone} />
      ))}
    </div>
  );
}

export function ContractField({ label, children }: { label: string; children: ReactNode }) {
  return (
    <div className="grid min-w-0 gap-1 sm:grid-cols-[7rem_minmax(0,1fr)]">
      <dt className="t-label">{label}</dt>
      <dd className="min-w-0 wrap-anywhere">{children}</dd>
    </div>
  );
}
