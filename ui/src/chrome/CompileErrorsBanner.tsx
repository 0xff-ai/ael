/** The spec's compile errors, above a workspace that still opens: what is wrong and where. */
export function CompileErrorsBanner({ errors }: { errors: readonly string[] }) {
  if (errors.length === 0) {
    return null;
  }
  const noun = errors.length === 1 ? 'an error' : `${errors.length} errors`;
  return (
    <div role="alert" className="border-b border-resting bg-panel px-4 py-2">
      <p className="t-strong">The spec has {noun}; parts of it may be missing</p>
      <ul className="mt-1 flex flex-col gap-0.5">
        {errors.map((err, i) => (
          // biome-ignore lint/suspicious/noArrayIndexKey: two errors can read the same
          <li key={i} className="t-mono-s whitespace-pre-wrap">
            {err}
          </li>
        ))}
      </ul>
    </div>
  );
}
