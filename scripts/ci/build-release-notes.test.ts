import { expect, test } from 'bun:test';
import { buildReleaseNotes } from './build-release-notes.ts';

const SAMPLE_CHANGELOG = `# Changelog

## [Unreleased]

### Added

- Upcoming feature for 0.3.0.

## [0.2.0] - 2026-12-11

### Added

- Go and Python support ([#11](https://github.com/0xff-ai/ael/pull/11)).

### Fixed

- Monorepo import resolution ([#14](https://github.com/0xff-ai/ael/pull/14)).

## [0.1.0] - 2026-12-10

### Added

- First release of AEL.

[Unreleased]: https://github.com/0xff-ai/ael/compare/v0.2.0...HEAD
[0.2.0]: https://github.com/0xff-ai/ael/compare/v0.1.0...v0.2.0
[0.1.0]: https://github.com/0xff-ai/ael/compare/v0.1.0-rc.1...v0.1.0
`;

test('stable release extracts curated section and appends compare link', () => {
  const result = buildReleaseNotes({
    tag: 'v0.2.0',
    repo: '0xff-ai/ael',
    changelog: SAMPLE_CHANGELOG,
  });
  expect(result.version).toBe('0.2.0');
  expect(result.isPrerelease).toBe(false);
  expect(result.body).toStartWith('### Added\n\n- Go and Python support');
  expect(result.body).toContain('### Fixed\n\n- Monorepo import resolution');
  expect(result.body).not.toContain('First release of AEL');
  expect(result.body).not.toContain('Upcoming feature');
  expect(result.body).toEndWith(
    '**Full Changelog**: https://github.com/0xff-ai/ael/compare/v0.1.0...v0.2.0\n',
  );
});

test('last stable section stops before reference link definitions', () => {
  const result = buildReleaseNotes({
    tag: 'v0.1.0',
    repo: '0xff-ai/ael',
    changelog: SAMPLE_CHANGELOG,
  });
  expect(result.isPrerelease).toBe(false);
  expect(result.body).toContain('First release of AEL.');
  expect(result.body).not.toContain('[Unreleased]:');
  expect(result.body).toEndWith(
    '**Full Changelog**: https://github.com/0xff-ai/ael/compare/v0.1.0-rc.1...v0.1.0\n',
  );
});

test('prerelease emits tag-pinned pointer to CHANGELOG.md Unreleased section', () => {
  const result = buildReleaseNotes({
    tag: 'v0.3.0-rc.2',
    repo: '0xff-ai/ael',
    changelog: SAMPLE_CHANGELOG,
  });
  expect(result.version).toBe('0.3.0-rc.2');
  expect(result.isPrerelease).toBe(true);
  expect(result.body).toBe(
    '> Pre-release candidate for 0.3.0. See [CHANGELOG.md](https://github.com/0xff-ai/ael/blob/v0.3.0-rc.2/CHANGELOG.md#unreleased) for the full draft release notes.\n',
  );
});

test('missing stable section or invalid tag throws a clear error', () => {
  expect(() =>
    buildReleaseNotes({ tag: 'v0.3.0', repo: '0xff-ai/ael', changelog: SAMPLE_CHANGELOG }),
  ).toThrow('Missing "## [0.3.0]" section in CHANGELOG.md');
  expect(() =>
    buildReleaseNotes({ tag: '0.2.0', repo: '0xff-ai/ael', changelog: SAMPLE_CHANGELOG }),
  ).toThrow('Expected a v-prefixed release tag');
  expect(() =>
    buildReleaseNotes({ tag: 'vnot-semver', repo: '0xff-ai/ael', changelog: SAMPLE_CHANGELOG }),
  ).toThrow('Invalid semver version');
});

test('empty stable section or prerelease without Unreleased heading fails', () => {
  const emptyStable = `# Changelog\n\n## [0.3.0] - 2026-12-15\n\n## [0.2.0] - 2026-12-11\n\n- Something.\n`;
  expect(() =>
    buildReleaseNotes({ tag: 'v0.3.0', repo: '0xff-ai/ael', changelog: emptyStable }),
  ).toThrow('Empty "## [0.3.0]" section in CHANGELOG.md');

  expect(() =>
    buildReleaseNotes({ tag: 'v0.3.0-rc.2', repo: '0xff-ai/ael', changelog: emptyStable }),
  ).toThrow('Missing "## [Unreleased]" heading in CHANGELOG.md');
});
