/**
 * The error mark: a 12x12 hazard square, set before a rule code or an error count. `onBar`
 * draws it in the top bar's colours; `waived` flattens it to tertiary.
 */
export function HazardSwatch({
  onBar = false,
  waived = false,
}: {
  onBar?: boolean;
  waived?: boolean;
}) {
  const fill = waived ? 'bg-tertiary' : onBar ? 'hazard-on-bar' : 'hazard';
  return <span className={`inline-block size-3 shrink-0 ${fill}`} aria-hidden />;
}
