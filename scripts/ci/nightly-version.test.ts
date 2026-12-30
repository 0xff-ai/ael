import { describe, expect, it } from 'bun:test';
import semver from 'semver';
import { nightlyVersion } from './nightly-version.ts';

const SHA = '6111887eefc91fcaf8f29f141bf270118764f261';
const DATE = new Date('2026-12-31T05:23:00Z');

describe('nightlyVersion', () => {
  it('sorts after the current release and before the next one', () => {
    const version = nightlyVersion('0.3.0', DATE, SHA);
    expect(version).toBe('0.3.1-nightly.20261231+6111887e');
    expect(semver.gt(version, '0.3.0')).toBe(true);
    expect(semver.lt(version, '0.3.1')).toBe(true);
  });

  it('sorts later nights after earlier ones', () => {
    const next = nightlyVersion('0.3.0', new Date('2027-01-01T05:23:00Z'), SHA);
    expect(semver.gt(next, nightlyVersion('0.3.0', DATE, SHA))).toBe(true);
  });

  it('sorts after a prerelease version and before the next prerelease or release', () => {
    const version = nightlyVersion('0.4.0-rc.1', DATE, SHA);
    expect(version).toBe('0.4.0-rc.1.nightly.20261231+6111887e');
    expect(semver.gt(version, '0.4.0-rc.1')).toBe(true);
    expect(semver.lt(version, '0.4.0-rc.2')).toBe(true);
    expect(semver.lt(version, '0.4.0')).toBe(true);
  });

  it('rejects an invalid version or an abbreviated SHA', () => {
    expect(() => nightlyVersion('', DATE, SHA)).toThrow('Invalid semver version');
    expect(() => nightlyVersion('0.3.0', DATE, '6111887e')).toThrow('full commit SHA');
  });
});
