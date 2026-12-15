import { describe, expect, it } from 'bun:test';
import {
  bumpCargoToml,
  bumpNpmPackageJson,
  extractReferencedIssues,
  validateReleaseFiles,
} from './release.ts';

const SAMPLE_CARGO = `[workspace]
members = ["crates/ael-cli"]

[workspace.package]
version = "0.2.0"
edition = "2024"
`;

const SAMPLE_NPM = JSON.stringify(
  {
    name: '@0xff-ai/ael',
    version: '0.2.0',
    optionalDependencies: {
      '@0xff-ai/ael-darwin-arm64': '0.2.0',
      '@0xff-ai/ael-linux-x64': '0.2.0',
    },
  },
  null,
  2
);

const SAMPLE_PI_NPM = JSON.stringify(
  {
    name: '@0xff-ai/pi-ael',
    version: '0.2.0',
  },
  null,
  2
);

const SAMPLE_CHANGELOG = `# Changelog

## [Unreleased]

## [0.3.0] - 2026-12-12

### Added
- Unified scripts package.

[Unreleased]: https://github.com/0xff-ai/ael/compare/v0.3.0...HEAD
[0.3.0]: https://github.com/0xff-ai/ael/compare/v0.2.0...v0.3.0
`;

describe('release helpers', () => {
  it('extracts sorted unique issue numbers from Fixes/Closes/Resolves references', () => {
    expect(
      extractReferencedIssues([
        'fix: thing (Fixes #28, closes #12)',
        'Resolves #28 and fixed #3',
      ])
    ).toEqual([3, 12, 28]);
  });

  it('bumps Cargo.toml, npm/ael/package.json, and npm/pi-ael/package.json and passes parity validation', () => {
    const cargo = bumpCargoToml(SAMPLE_CARGO, '0.3.0');
    const npm = bumpNpmPackageJson(SAMPLE_NPM, '0.3.0');
    const piNpm = bumpNpmPackageJson(SAMPLE_PI_NPM, '0.3.0');
    expect(
      validateReleaseFiles({
        version: '0.3.0',
        cargoToml: cargo,
        npmPackageJson: npm,
        piPackageJson: piNpm,
        changelog: SAMPLE_CHANGELOG,
      })
    ).toEqual([]);
  });

  it('keeps candidate notes under Unreleased while checking full package versions', () => {
    const version = '0.4.0-rc.1';
    const candidate = {
      version,
      cargoToml: bumpCargoToml(SAMPLE_CARGO, version),
      npmPackageJson: bumpNpmPackageJson(SAMPLE_NPM, version),
      piPackageJson: bumpNpmPackageJson(SAMPLE_PI_NPM, version),
      changelog: SAMPLE_CHANGELOG.replace('## [Unreleased]', '## [Unreleased]\n\n- New feature.'),
    };
    expect(validateReleaseFiles(candidate)).toEqual([]);
    expect(validateReleaseFiles({ ...candidate, piPackageJson: SAMPLE_PI_NPM })).toHaveLength(1);
    expect(validateReleaseFiles({ ...candidate, changelog: '' })).not.toEqual([]);
  });

  it('reports mismatches when changelog, pi-ael, or optionalDependencies are out of sync', () => {
    const errors = validateReleaseFiles({
      version: '0.3.0',
      cargoToml: SAMPLE_CARGO,
      npmPackageJson: SAMPLE_NPM,
      piPackageJson: SAMPLE_PI_NPM,
      changelog: '# Changelog\n',
    });
    expect(errors.length).toBeGreaterThanOrEqual(5);
  });
});
