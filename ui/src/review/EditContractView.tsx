import type { ReactNode } from 'react';
import type {
  AlsoInScopeDto,
  AnchoredSymbolDto,
  EditContract,
  EditContractBatch,
  FileKind,
  OperationContractDto,
  OwnerRef,
  PinState,
  SymbolOwnerDto,
} from '../ael/schema';
import { Anchor, Prose, RuleMark, Stamp } from '../atoms';
import { AssumptionRow } from './AssumptionRow';
import {
  Conditions,
  ContractField,
  ContractRefs,
  ContractText,
  Effects,
  ForbiddenEffects,
  ReferenceField,
  Rules,
} from './contractParts';
import { Section } from './parts';

const PIN_STATE: Record<PinState, string> = {
  unavailable: 'no pin file',
  match: 'signature pinned',
  unpinned: 'not pinned yet',
  signature_changed: 'signature differs from the pinned version',
};

const FILE_KIND: Record<FileKind, string> = {
  directory: 'Directory',
  source: 'Source file',
  test: 'Test file',
  irrelevant: 'Irrelevant file',
  other: 'Other file',
};

/**
 * The edit contract of each file in a batch. A batch of one sits under a page already titled
 * with its file, so it carries neither its own heading nor the path again.
 */
export function EditContractView({ batch }: { batch: EditContractBatch }) {
  const single = batch.items.length === 1;
  return (
    <section
      aria-label="Edit contract"
      data-testid="edit-contract"
      className="flex min-w-0 flex-col gap-4"
    >
      {!single && <h2 className="t-subtitle">Edit contract</h2>}
      {batch.corpus_status === 'partial' && (
        <div>
          <Stamp tone="inherited">incomplete symbol index</Stamp>
        </div>
      )}
      {batch.items.map((item) => (
        <article key={item.file} className="flex min-w-0 flex-col gap-4">
          {!single && (
            <h3>
              <ContractText>{item.file}</ContractText>
            </h3>
          )}
          {item.status === 'ok' ? (
            <FileContract file={item.file} contract={item.contract} />
          ) : (
            <p role="status" className="t-body wrap-anywhere">
              {item.error.message}
            </p>
          )}
        </article>
      ))}
    </section>
  );
}

function FileContract({ file, contract }: { file: string; contract: EditContract }) {
  const owners = contract.owners.filter((owner) => owner.primary);
  // An owner's purpose is shown once: where its whole-file binding or claimed declaration is.
  const shownElsewhere = (purpose: string) =>
    contract.code_bindings?.some((site) => !site.label && site.purpose === purpose) ||
    contract.symbol_owners?.some((entry) => entry.purpose === purpose);
  const operations = Object.entries(contract.operations ?? {});
  const codePurpose = (entity: string, purpose?: string | null) =>
    purpose && purpose !== contract.operations?.[entity]?.statement ? (
      <Prose text={purpose} key={purpose} />
    ) : null;
  const evidence = [
    ['Bound verifiers', contract.verifiers],
    ['Component verifiers', contract.component_verifiers],
  ] as const;
  const unavailable =
    contract.notes?.some(({ code }) => code === 'source_unavailable') ||
    contract.anchors?.some((anchor) => anchor.lines[0] === 0);
  // Only what departs from an ordinary, existing source file under enforced boundaries.
  const exceptions = [
    contract.kind !== 'source' && (
      <span key="kind" className="t-body">
        {FILE_KIND[contract.kind]}
      </span>
    ),
    !contract.exists && (
      <Stamp key="source" tone="inherited">
        {unavailable ? 'Source unavailable' : 'Prospective'}
      </Stamp>
    ),
    !contract.boundaries_enforced && (
      <Stamp key="unenforced" tone="inherited">
        Unenforced boundaries
      </Stamp>
    ),
    contract.notes?.some(({ code }) => code === 'unbound_symbols') && (
      <Stamp key="unbound" tone="direct">
        Unbound symbols
      </Stamp>
    ),
  ].filter(Boolean);
  return (
    <>
      {exceptions.length > 0 && (
        <div className="flex flex-wrap items-center gap-x-2 gap-y-1.5">{exceptions}</div>
      )}
      <Section label="Leaf owners">
        {owners.length === 0 ? (
          <p className="t-label">
            {contract.ownership === 'unowned_will_fail'
              ? 'Unbound production file (bind/unbound-file)'
              : contract.ownership === 'ignored'
                ? 'Excluded from production indexing'
                : contract.ownership === 'irrelevant'
                  ? 'Irrelevant file (outside ownership and checks)'
                  : 'No matching owner'}
          </p>
        ) : (
          <ul className="flex flex-col gap-1.5">
            {owners.map((owner) => (
              <li key={owner.entity} className="flex flex-col gap-1.5">
                <div className="flex flex-wrap items-baseline gap-x-3 gap-y-1.5">
                  <ContractRefs keys={[owner.entity]} />
                  <OwnerClaim owner={owner} />
                </div>
                {owner.purpose && !shownElsewhere(owner.purpose) && <Prose text={owner.purpose} />}
                {owner.extra && (
                  <dl>
                    <ExtensionFields extra={owner.extra} />
                  </dl>
                )}
              </li>
            ))}
          </ul>
        )}
      </Section>
      {contract.symbol_owners && <SymbolOwnership entries={contract.symbol_owners} />}
      {contract.decisions && (
        <Section label="Governing decisions">
          <ByOwner items={contract.decisions} owner={(d) => d.via}>
            {(decisions) => (
              <ul className="flex flex-col gap-1.5">
                {decisions.map(({ entity }) => (
                  <li key={entity}>
                    <ContractRefs keys={[entity]} />
                  </li>
                ))}
              </ul>
            )}
          </ByOwner>
        </Section>
      )}
      {contract.forbids && (
        <Section label="Forbids">
          <ByOwner items={contract.forbids} owner={(f) => f.declared_by}>
            {(forbids) => (
              <ul className="flex flex-col gap-1.5">
                {forbids.map(
                  ({ target, declared_by, per, reason, allow_explicit_type_only_imports }) => (
                    <li key={`${target}:${declared_by}`} className="flex flex-col gap-1.5">
                      <ContractRefs keys={[target]} tone="forbid" />
                      {allow_explicit_type_only_imports && (
                        <span className="t-note">Allows explicit type-only imports/exports.</span>
                      )}
                      {(per.length > 0 || reason) && (
                        <dl className="flex flex-col gap-1.5">
                          {per.length > 0 && (
                            <ContractField label="Rules">
                              <div className="flex flex-wrap gap-x-2 gap-y-1.5">
                                {per.map((rule) => (
                                  <Stamp key={rule} tone="direct">
                                    {rule}
                                  </Stamp>
                                ))}
                              </div>
                            </ContractField>
                          )}
                          {reason && (
                            <ContractField label="Reason">
                              <Prose text={reason} />
                            </ContractField>
                          )}
                        </dl>
                      )}
                    </li>
                  ),
                )}
              </ul>
            )}
          </ByOwner>
        </Section>
      )}
      <Dependencies contract={contract} />
      <ForbiddenEffects rules={contract.forbidden_effects} />
      {contract.code_bindings && (
        <Section label="Code bindings">
          <ul className="flex flex-col gap-2">
            {contract.code_bindings.map(({ entity, label, purpose }) => (
              <li key={JSON.stringify([entity, label, purpose])} className="flex flex-col gap-1">
                <ContractRefs keys={[entity]} />
                {label ? (
                  <div className="flex flex-wrap items-baseline gap-x-3 gap-y-1.5">
                    <ContractText>{`@ael-label ${label.tag}`}</ContractText>
                    <Anchor state="clean" file={file} start={label.line} end={label.line} />
                  </div>
                ) : (
                  <span className="t-label">Whole file</span>
                )}
                {codePurpose(entity, purpose)}
              </li>
            ))}
          </ul>
        </Section>
      )}
      {contract.anchors && (
        <Section label="Symbols">
          <ul className="flex flex-col gap-3">
            {contract.anchors.map((anchor) => (
              <li key={`${anchor.symbol}:${anchor.lines[0]}`} className="border-t border-rail pt-2">
                <SymbolContract file={file} anchor={anchor} codePurpose={codePurpose} />
              </li>
            ))}
          </ul>
        </Section>
      )}
      {operations.length > 0 && (
        <Section label="Operations">
          <ul className="flex flex-col gap-3">
            {operations.map(([id, operation]) => (
              <li key={id} className="flex min-w-0 flex-col gap-1.5">
                <ContractRefs keys={[id]} />
                <OperationBody operation={operation} />
              </li>
            ))}
          </ul>
        </Section>
      )}
      <Rules label="Invariants" rules={contract.invariants} />
      <Rules label="Constraints" rules={contract.constraints} />
      {contract.assumptions && (
        <Section label="Assumptions">
          <div className="flex flex-col gap-3">
            {contract.assumptions.map((a) => (
              <AssumptionRow key={a.key.id} a={a} />
            ))}
          </div>
        </Section>
      )}
      {contract.unverified_gaps && (
        <Section label="Unverified gaps">
          <ul className="flex flex-col gap-2">
            {contract.unverified_gaps.map(({ entity, reason, partial }) => (
              <li key={JSON.stringify([entity, reason])}>
                <ContractRefs keys={[entity]} />
                <ContractText>{partial ? `Partial coverage: ${reason}` : reason}</ContractText>
              </li>
            ))}
          </ul>
        </Section>
      )}
      {evidence.map(
        ([label, verifiers]) =>
          verifiers && (
            <Section key={label} label={label}>
              <ul className="flex flex-col gap-2">
                {verifiers.map(({ entity, kind, target, file, line, purpose }) => (
                  <li
                    key={JSON.stringify([entity, kind, target, file, line])}
                    className="flex flex-col gap-1"
                  >
                    <ContractRefs keys={[entity]} />
                    <div className="flex flex-wrap items-baseline gap-x-3 gap-y-1.5">
                      <span className="t-label">{kind}</span>
                      <ContractText>{target}</ContractText>
                      {file !== null && line !== null && (
                        <Anchor state="clean" file={file} start={line} end={line} />
                      )}
                      {file !== null && file !== target && line === null && (
                        <ContractText>{file}</ContractText>
                      )}
                    </div>
                    {purpose && <Prose text={purpose} />}
                  </li>
                ))}
              </ul>
            </Section>
          ),
      )}
      <TestPaths label="Co-located tests" files={contract.tests} />
      <TestPaths label="Under test" files={contract.under_test} />
      {contract.also_in_scope && <RelatedEntities scope={contract.also_in_scope} />}
    </>
  );
}

/** What a leaf owner claims: a glob, the exact file, or named declarations in it. */
function OwnerClaim({ owner }: { owner: OwnerRef }) {
  if (owner.claim === 'symbol' && owner.symbols?.length) {
    return owner.symbols.map((symbol) => <ContractText key={symbol}>{symbol}</ContractText>);
  }
  const path = owner.claim === 'file' ? (owner.file ?? owner.glob) : owner.glob;
  return path ? <ContractText>{path}</ContractText> : null;
}

/** Each declaration of a file with symbol claims, in file order, with the components owning it. */
function SymbolOwnership({ entries }: { entries: SymbolOwnerDto[] }) {
  return (
    <Section label="Symbol ownership">
      <ul className="flex flex-col gap-3">
        {entries.map(({ symbol, lines: [start, end], owners, purpose }) => (
          <li key={`${symbol}:${start}`} className="flex min-w-0 flex-col gap-1.5">
            <div className="flex flex-wrap items-baseline gap-x-3 gap-y-1">
              <ContractText>{symbol}</ContractText>
              <span className="t-mono-s text-secondary tabular-nums">
                {start === end ? `L${start}` : `L${start}–L${end}`}
              </span>
              {owners.length > 0 ? (
                <ContractRefs keys={owners} />
              ) : (
                <span className="flex flex-wrap items-center gap-x-2 gap-y-1">
                  <span className="t-label">Unbound</span>
                  <RuleMark rule="bind/unbound-symbol" severity="error" />
                </span>
              )}
            </div>
            {purpose && <Prose text={purpose} />}
          </li>
        ))}
      </ul>
    </Section>
  );
}

function RelatedEntities({ scope }: { scope: AlsoInScopeDto }) {
  const groups = [
    ['Operations', scope.operations],
    ['Invariants', scope.invariants],
    ['Constraints', scope.constraints],
    ['Decisions', scope.decisions],
  ] as const;
  return (
    <details className="min-w-0">
      <summary className="t-caps cursor-pointer">Also in scope</summary>
      <dl className="flex flex-col gap-2 pt-2">
        {groups.map(([label, ids]) => (
          <ReferenceField key={label} label={label} keys={ids} />
        ))}
      </dl>
    </details>
  );
}

function Dependencies({ contract }: { contract: EditContract }) {
  const { dependencies, uses } = contract;
  if (!dependencies?.length && !uses?.length) return null;
  return (
    <Section label="Dependencies">
      {dependencies ? (
        <ByOwner items={dependencies} owner={(dep) => dep.from}>
          {(group) => (
            <ul className="flex flex-col gap-3">
              {group.map(({ to, purpose, via, parts, observed_import_lines }) => (
                <li key={to} className="flex min-w-0 flex-col gap-1.5">
                  <ContractRefs keys={[to]} />
                  {purpose && <Prose text={purpose} />}
                  {via && (
                    <dl>
                      <ContractField label="Via">
                        <ContractRefs keys={via} />
                      </ContractField>
                    </dl>
                  )}
                  {!!observed_import_lines?.length && (
                    <dl>
                      <ContractField label="Observed import lines">
                        {observed_import_lines.join(', ')}
                      </ContractField>
                    </dl>
                  )}
                  {parts && (
                    <ul className="flex flex-col gap-1.5">
                      {Object.entries(parts).map(([id, source]) => (
                        <li key={id} className="flex flex-wrap items-baseline gap-x-2 gap-y-1">
                          <ContractRefs keys={[id]} />
                          {source.declared && <span className="t-label">declared</span>}
                          {source.declared_callers && (
                            <>
                              <span className="t-label">modeled callers</span>
                              <ContractRefs keys={source.declared_callers} />
                            </>
                          )}
                        </li>
                      ))}
                    </ul>
                  )}
                </li>
              ))}
            </ul>
          )}
        </ByOwner>
      ) : (
        <ContractRefs keys={uses ?? []} />
      )}
    </Section>
  );
}

function SymbolContract({
  file,
  anchor,
  codePurpose,
}: {
  file: string;
  anchor: AnchoredSymbolDto;
  codePurpose: (entity: string, purpose: string) => ReactNode;
}) {
  const [start, end] = anchor.lines;
  return (
    <div className="flex min-w-0 flex-col gap-1.5">
      <div className="flex flex-wrap items-baseline gap-x-3 gap-y-1.5">
        <ContractText>{anchor.symbol}</ContractText>
        {start === 0 ? (
          <Stamp tone="inherited">declared, unresolved</Stamp>
        ) : (
          anchor.pin_state !== 'match' && (
            <Stamp tone="inherited">{PIN_STATE[anchor.pin_state]}</Stamp>
          )
        )}
      </div>
      {start !== undefined && end !== undefined && start > 0 && (
        <Anchor state="clean" file={file} start={start} end={end} />
      )}
      {anchor.purposes ? (
        anchor.entities.map((entity) => (
          <div key={entity} className="flex flex-col gap-1">
            <ContractRefs keys={[entity]} />
            {anchor.purposes?.[entity]?.map((purpose) => codePurpose(entity, purpose))}
          </div>
        ))
      ) : (
        <ContractRefs keys={anchor.entities} />
      )}
      {anchor.signature !== null && <ContractText>{anchor.signature}</ContractText>}
    </div>
  );
}

function OperationBody({ operation }: { operation: OperationContractDto }) {
  const errors = Object.entries(operation.errors);
  return (
    <>
      <Prose text={operation.statement} />
      <Conditions gates={operation.when} />
      {operation.description && <Prose text={operation.description} />}
      <dl className="flex flex-col gap-1.5">
        {operation.direct_effects && (
          <ContractField label="Direct effects">
            <div className="flex flex-wrap gap-1.5">
              <Effects values={operation.direct_effects} />
            </div>
          </ContractField>
        )}
        <ReferenceField label="Satisfies" keys={operation.satisfies} />
        <ReferenceField label="Preserves" keys={operation.preserves} />
        {operation.rationale && (
          <ContractField label="Why">
            <Prose text={operation.rationale} />
          </ContractField>
        )}
        <Clauses label="Pre" values={operation.pre} />
        <Clauses label="Post" values={operation.post} />
        {errors.length > 0 && (
          <ContractField label="Errors">
            <dl className="flex flex-col gap-1.5">
              {errors.map(([code, value]) => (
                <div key={code} className="flex flex-col gap-0.5">
                  <dt>
                    <ContractText>{code}</ContractText>
                  </dt>
                  <dd>
                    <Prose text={value} />
                  </dd>
                </div>
              ))}
            </dl>
          </ContractField>
        )}
        {operation.extra && <ExtensionFields extra={operation.extra} />}
      </dl>
    </>
  );
}

/**
 * Items grouped under the entity they come from: each owner once, its items indented on a
 * hairline beneath it, so the owner is never repeated per item.
 */
function ByOwner<T>({
  items,
  owner,
  children,
}: {
  items: readonly T[];
  owner: (item: T) => string;
  children: (items: T[]) => ReactNode;
}) {
  return (
    <div className="flex flex-col gap-3">
      {[...Map.groupBy(items, owner)].map(([key, grouped]) => (
        <div key={key} className="flex min-w-0 flex-col gap-1.5">
          <div className="t-label">
            <ContractRefs keys={[key]} />
          </div>
          <div className="min-w-0 border-resting border-l pl-3">{children(grouped)}</div>
        </div>
      ))}
    </div>
  );
}

function ExtensionFields({ extra }: { extra: Record<string, unknown> }) {
  return Object.entries(extra).map(([name, value]) => (
    <ContractField key={name} label={name}>
      <ContractText>{JSON.stringify(value)}</ContractText>
    </ContractField>
  ));
}

function Clauses({ label, values }: { label: string; values: string[] }) {
  if (!values.length) return null;
  return (
    <ContractField label={label}>
      <ul className="flex flex-col gap-1.5">
        {values.map((value) => (
          <li key={value}>
            <Prose text={value} />
          </li>
        ))}
      </ul>
    </ContractField>
  );
}

function TestPaths({ label, files }: { label: string; files?: string[] }) {
  if (!files?.length) return null;
  return (
    <Section label={label}>
      <ul className="flex flex-col gap-1.5">
        {files.map((file) => (
          <li key={file}>
            <ContractText>{file}</ContractText>
          </li>
        ))}
      </ul>
    </Section>
  );
}
