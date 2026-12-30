import { ApiError } from '../ael/errors';

/** Engine and server errors as text; anything else is a bug and is shown as such. */
export function ErrorMessage({ error }: { error: unknown }) {
  if (error instanceof ApiError) {
    if (error.code === 'snapshot_unavailable') {
      return (
        <p data-error={error.code} className="t-note">
          {error.message}
        </p>
      );
    }
    return (
      <div data-error={error.code} className="flex flex-col gap-1">
        <p className="t-body whitespace-pre-wrap">{error.message}</p>
        <span className="t-mono-s">{error.code}</span>
      </div>
    );
  }
  return <p className="t-body">{error instanceof Error ? error.message : String(error)}</p>;
}
