function hazardFill(onBar: boolean, waived: boolean): string {
  if (waived) {
    return 'bg-tertiary';
  }
  if (onBar) {
    return 'hazard-on-bar';
  }
  return 'hazard';
}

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
  const fill = hazardFill(onBar, waived);
  return <span className={`inline-block size-3 shrink-0 ${fill}`} aria-hidden />;
}
