// What the document writes under an entry's title: the statement, when it holds, what the check found
// and, for a decision, its rationale. The inspector holds the rest.
import { regimesOf } from '../ael/body';
import type { Diagnostic, ShowEntityDetail } from '../ael/schema';
import { HoldsIn, Prose, RuleMark } from '../atoms';
import { Row, Rows } from '../document/layout';

/** Why a decision was taken: its statement alone is half of it. Other kinds leave it out. */
export const rationaleOf = ({ entity }: ShowEntityDetail): string | undefined =>
  entity.key.kind === 'decision' && entity.rationale !== '' ? entity.rationale : undefined;

export function EntryBody({
  detail,
  findings = [],
}: {
  detail: ShowEntityDetail;
  findings?: readonly Diagnostic[];
}) {
  const { statement, body } = detail.entity;
  const rationale = rationaleOf(detail);
  return (
    <div className="flex min-w-0 flex-col gap-2">
      {statement !== '' && (
        <p className="t-body max-w-[640px] text-pretty">
          <Prose text={statement} />
        </p>
      )}
      <HoldsIn regimes={regimesOf(body)} />
      {findings.length > 0 && (
        <Rows>
          <Row label="health" field="health">
            <ul className="flex min-w-0 flex-col gap-1.5">
              {findings.map(({ rule, severity, message }) => (
                <li
                  key={`${rule}:${message}`}
                  className="flex min-w-0 flex-col items-start gap-0.5"
                >
                  <RuleMark rule={rule} severity={severity} />
                  <Prose text={message} />
                </li>
              ))}
            </ul>
          </Row>
        </Rows>
      )}
      {rationale !== undefined && (
        <Rows>
          <Row label="rationale" field="rationale">
            <Prose text={rationale} />
          </Row>
        </Rows>
      )}
    </div>
  );
}
