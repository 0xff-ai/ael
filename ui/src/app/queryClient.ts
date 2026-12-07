import { QueryClient } from '@tanstack/react-query';
import { NetworkError } from '../ael/api';

/**
 * Only a request that got no answer is worth one more try. An answer is final: a 4xx names a
 * bad key or workspace, an engine error recurs until the spec changes, and a schema mismatch
 * is a contract break.
 */
export const shouldRetry = (failures: number, error: unknown): boolean =>
  error instanceof NetworkError && failures < 1;

/** Engine answers are cached server-side until the spec or HEAD changes, so refetching is cheap. */
export const queryClient = new QueryClient({
  defaultOptions: { queries: { staleTime: 5_000, retry: shouldRetry } },
});
