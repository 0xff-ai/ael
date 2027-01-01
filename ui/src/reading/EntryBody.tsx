// What an entry says under its title, in the text and wherever an entity opens: the statement,
// when it holds, what the check found, then labelled rows. Each line is one size.
import { regimesOf } from '../ael/body';
import type { Diagnostic, ShowEntityDetail } from '../ael/schema';
import { HoldsIn, Prose, RuleMark } from '../atoms';
import { Row, Rows } from '../document/layout';
import { FieldRows } from './FieldView';
import type { Field } from './passage';

export function EntryBody({
  detail,
  fields,
  rail = false,
  findings = [],
}: {
  detail: ShowEntityDetail;
  fields: readonly Field[];
  /** A state's lifecycle drawn in place of the rows for its phases and transitions. */
  rail?: boolean;
  findings?: readonly Diagnostic[];
}) {
  const { statement, body } = detail.entity;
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
      <FieldRows detail={detail} fields={fields} rail={rail} />
    </div>
  );
}
