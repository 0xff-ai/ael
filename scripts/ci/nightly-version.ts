#!/usr/bin/env bun
import fs from 'node:fs';
import path from 'node:path';
import { Command } from 'commander';
import semver from 'semver';
import { bumpCargoToml } from '../release.ts';

/**
 * Version of a nightly build: `<next patch>-nightly.<YYYYMMDD>+<short sha>` after a stable release,
 * or `<prerelease>.nightly.<YYYYMMDD>+<short sha>` during a prerelease window.
 *
 * It sorts after the version in Cargo.toml and before the next release or prerelease. Throws if
 * `cargoVersion` is not valid semver or `sha` is not a full commit SHA.
 */
export function nightlyVersion(cargoVersion: string, date: Date, sha: string): string {
  const parsed = semver.parse(cargoVersion);
  if (!parsed) {
    throw new Error(`Invalid semver version: ${cargoVersion}`);
  }
  if (!/^[0-9a-f]{40}$/.test(sha)) {
    throw new Error(`Expected a full commit SHA, got: ${sha}`);
  }
  const day = date.toISOString().slice(0, 10).replaceAll('-', '');
  const prefix =
    parsed.prerelease.length > 0
      ? `${parsed.version}.nightly`
      : `${parsed.major}.${parsed.minor}.${parsed.patch + 1}-nightly`;
  return `${prefix}.${day}+${sha.slice(0, 8)}`;
}

if (import.meta.main) {
  const program = new Command()
    .name('nightly-version')
    .description('Set the nightly version in Cargo.toml and print it')
    .requiredOption('--sha <sha>', 'Commit being built')
    .action((opts: { sha: string }) => {
      const cargoPath = path.resolve(import.meta.dir, '../../Cargo.toml');
      const cargoToml = fs.readFileSync(cargoPath, 'utf8');
      const parsed = Bun.TOML.parse(cargoToml) as {
        workspace?: { package?: { version?: string } };
      };
      const version = nightlyVersion(
        parsed.workspace?.package?.version ?? '',
        new Date(),
        opts.sha,
      );
      fs.writeFileSync(cargoPath, bumpCargoToml(cargoToml, version));
      console.log(version);
    });
  program.parse(process.argv);
}
