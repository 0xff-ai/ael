import { describe, expect, it } from 'vitest';
import {
  formatGithubWorkspace,
  isGithubWorkspace,
  parseGithubWorkspace,
  SHA_PATTERN,
} from './github';

describe('GitHub SHA-256 support', () => {
  const sha1 = 'a1b2c3d4e5f60718293a4b5c6d7e8f9012345678';
  const sha256 = 'a1b2c3d4e5f60718293a4b5c6d7e8f901234567890abcdef1234567890abcdef';

  it('accepts both 40-char SHA-1 and 64-char SHA-256 workspace IDs', () => {
    for (const sha of [sha1, sha256]) {
      expect(SHA_PATTERN.test(sha)).toBe(true);
      const commit = { owner: '0xff-ai', repo: 'ael', sha };
      const id = formatGithubWorkspace(commit);
      expect(isGithubWorkspace(id)).toBe(true);
      expect(parseGithubWorkspace(id)).toEqual(commit);
    }
  });

  it('rejects non-standard SHA lengths', () => {
    for (const bad of [`${sha1}0`, sha256.slice(0, 63), `${sha256}0`]) {
      expect(SHA_PATTERN.test(bad)).toBe(false);
      expect(parseGithubWorkspace(`gh-${bad}-0xff-ai_ael`)).toBeUndefined();
    }
  });
});
