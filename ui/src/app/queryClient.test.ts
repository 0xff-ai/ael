import { describe, expect, it } from 'vitest';
import { z } from 'zod';
import { ApiError, NetworkError } from '../ael/api';
import { shouldRetry } from './queryClient';

const offline = new NetworkError('/api/w/self/graph', new TypeError('fetch'));
const unparseable = (() => {
  try {
    return z.string().parse(1);
  } catch (e) {
    return e;
  }
})();

describe('shouldRetry', () => {
  it.each<[string, unknown, number, boolean]>([
    ['network failure, first time', offline, 0, true],
    ['network failure, once retried', offline, 1, false],
    [
      'any answer: 4xx, 5xx, or a schema mismatch',
      new ApiError(404, 'entity_not_found', 'x'),
      0,
      false,
    ],
    ['schema mismatch', unparseable, 0, false],
  ])('%s', (_name, error, failures, retry) => {
    expect(shouldRetry(failures, error)).toBe(retry);
  });
});
