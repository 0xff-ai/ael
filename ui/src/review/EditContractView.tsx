import type { ReactNode } from 'react';
import type {
  AnchoredSymbolDto,
  EditContract,
  EditContractBatch,
  FileKind,
  LockState,
} from '../ael/schema';
import { Anchor, Prose, Stamp } from '../atoms';
import { ContractField, ContractRefs, ContractText } from './contractParts';
import { Section } from './parts';

const LOCK_STATE: Record<LockState, string> = {
  unavailable: 'no lock file',
  match: 'signature locked',
  unlocked: 'not in the lock yet',
  signature_changed: 'signature differs from the lock',
};

const FILE_KIND: Record<FileKind, string> = {
  directory: 'Directory',
  source: 'Source file',
  test: 'Test file',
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
  // Only what departs from an ordinary, existing source file under enforced boundaries.
  const exceptions = [
    contract.kind !== 'source' && (
      <span key="kind" className="t-body">
        {FILE_KIND[contract.kind]}
      </span>
    ),
    !contract.exists && (
      <Stamp key="prospective" tone="inherited">
        Prospective
      </Stamp>
    ),
    !contract.boundaries_enforced && (
      <Stamp key="unenforced" tone="inherited">
        Unenforced boundaries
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
          <p className="t-label">Unowned</p>
        ) : (
          <ul className="flex flex-col gap-1.5">
            {owners.map(({ entity, glob, extra }) => (
              <li key={entity} className="flex flex-col gap-1.5">
                <div className="flex flex-wrap items-baseline gap-x-3 gap-y-1.5">
                  <ContractRefs keys={[entity]} />
                  <ContractText>{glob}</ContractText>
                </div>
                {extra && (
                  <dl>
                    <ExtensionFields extra={extra} />
                  </dl>
                )}
              </li>
            ))}
          </ul>
        )}
      </Section>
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
                {forbids.map(({ target, declared_by, per, reason }) => (
                  <li key={`${target}:${declared_by}`} className="flex flex-col gap-1.5">
                    <ContractRefs keys={[target]} tone="forbid" />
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
                ))}
              </ul>
            )}
          </ByOwner>
        </Section>
      )}
      {contract.anchors && (
        <Section label="Symbols">
          <ul className="flex flex-col gap-3">
            {contract.anchors.map((anchor) => (
              <li key={`${anchor.symbol}:${anchor.lines[0]}`} className="border-t border-rail pt-2">
                <SymbolContract file={file} anchor={anchor} />
              </li>
            ))}
          </ul>
        </Section>
      )}
      {contract.verifiers && (
        <Section label="Verified by">
          <ul className="flex flex-col gap-2">
            {contract.verifiers.map(({ entity, kind, target, file, line }) => (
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
                  {file !== null && line === null && <ContractText>{file}</ContractText>}
                </div>
              </li>
            ))}
          </ul>
        </Section>
      )}
      <TestPaths label="Co-located tests" files={contract.tests} />
      <TestPaths label="Under test" files={contract.under_test} />
    </>
  );
}

function SymbolContract({ file, anchor }: { file: string; anchor: AnchoredSymbolDto }) {
  const [start, end] = anchor.lines;
  const { operation } = anchor;
  const errors = Object.entries(operation?.errors ?? {});
  return (
    <div className="flex min-w-0 flex-col gap-1.5">
      <div className="flex flex-wrap items-baseline gap-x-3 gap-y-1.5">
        <ContractText>{anchor.symbol}</ContractText>
        {anchor.lock_state !== 'match' && (
          <Stamp tone="inherited">{LOCK_STATE[anchor.lock_state]}</Stamp>
        )}
      </div>
      {start !== undefined && end !== undefined && start > 0 && (
        <Anchor state="clean" file={file} start={start} end={end} />
      )}
      <ContractRefs keys={anchor.entities} />
      {anchor.signature !== null && <ContractText>{anchor.signature}</ContractText>}
      {operation !== null && (
        <>
          <Prose text={operation.statement} />
          <dl className="flex flex-col gap-1.5">
            {operation.pre.length > 0 && (
              <ContractField label="Pre">
                <Clauses values={operation.pre} />
              </ContractField>
            )}
            {operation.post.length > 0 && (
              <ContractField label="Post">
                <Clauses values={operation.post} />
              </ContractField>
            )}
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
      )}
    </div>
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

function Clauses({ values }: { values: string[] }) {
  return (
    <ul className="flex flex-col gap-1.5">
      {values.map((value) => (
        <li key={value}>
          <Prose text={value} />
        </li>
      ))}
    </ul>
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
