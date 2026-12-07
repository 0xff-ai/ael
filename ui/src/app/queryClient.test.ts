import { describe, expect, it } from 'vitest';
import { z } from 'zod';
import { ApiError, NetworkError } from '../ael/api';
import { shouldRetry } from './queryClient';

const parseError = (() => {
  try {
    z.string().parse(1);
  } catch (e) {
    return e;
  }
})();

describe('shouldRetry', () => {
  it.each<[string, unknown, number, boolean]>([
    [
      'network failure, first time',
      new NetworkError('/api/w/self/graph', new TypeError('fetch')),
      0,
      true,
    ],
    [
      'network failure, second time',
      new NetworkError('/api/w/self/graph', new TypeError('fetch')),
      1,
      false,
    ],
    ['unknown entity (4xx)', new ApiError(404, 'entity_not_found', 'no such entity'), 0, false],
    ['engine error (5xx)', new ApiError(500, 'compile_error', 'TypeError'), 0, false],
    ['schema mismatch', parseError, 0, false],
  ])('%s', (_name, error, failures, retry) => {
    expect(shouldRetry(failures, error)).toBe(retry);
  });
});
