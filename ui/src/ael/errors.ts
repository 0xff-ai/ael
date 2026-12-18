// The failures every Workbench backend reports, so views handle a live daemon, a Pages snapshot
// and a browser-compiled GitHub workspace the same way.

/** A non-2xx answer from the server; `code` is the server's (or engine's) category. */
export class ApiError extends Error {
  readonly status: number;
  readonly code: string;
  constructor(status: number, code: string, message: string, options?: ErrorOptions) {
    super(message, options);
    this.status = status;
    this.code = code;
  }
}

/** The request never got an answer (server down, connection dropped). */
export class NetworkError extends Error {
  constructor(path: string, cause: unknown) {
    super(`no answer from ${path}`, { cause });
  }
}

/** The error a file without exported source answers with in a snapshot. */
export const NO_SNAPSHOT_SOURCE = 'source_not_in_snapshot';

/** A query a snapshot cannot answer: unknown keys, missing chunks, live-only reports. */
export const snapshotUnavailable = (message: string): ApiError =>
  new ApiError(400, 'snapshot_unavailable', message);
