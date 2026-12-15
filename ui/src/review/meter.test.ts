import { describe, expect, it } from 'vitest';
import { coverageMeters } from './meter';

describe('coverageMeters', () => {
  it('omits both bars for a spec-only workspace with no indexed source', () => {
    expect(
      coverageMeters({
        owned_files: 0,
        total_files: 0,
        anchored_public_symbols: 0,
        modeled_public_symbols: 0,
        total_public_symbols: 0,
      }),
    ).toEqual({
      files: { text: '0 / 0', fraction: undefined },
      symbols: { text: '0 / 0', fraction: undefined },
    });
  });

  it('keeps file ownership distinct from explicit public-symbol anchoring', () => {
    expect(
      coverageMeters({
        owned_files: 302,
        total_files: 302,
        anchored_public_symbols: 25,
        modeled_public_symbols: 1393,
        total_public_symbols: 1393,
      }),
    ).toEqual({
      files: { text: '302 / 302', fraction: 1 },
      symbols: { text: '25 / 1,393', fraction: 25 / 1393 },
    });
  });
});
