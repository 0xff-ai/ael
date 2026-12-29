#!/usr/bin/env bun
import fs from 'node:fs';
import path from 'node:path';
import { Command } from 'commander';
import semver from 'semver';
import { z } from 'zod';

const REPO = '0xff-ai/ael';

/**
 * The fields of a package.json that the release reads. `version` is optional so that a missing
 * version reaches the parity errors instead of failing the parse.
 */
const PackageManifest = z.object({
  version: z.string().optional(),
  optionalDependencies: z.record(z.string(), z.string()).optional(),
});

/**
 * The fields of a `gh pr list --json number,title,author,url,body` entry that the release reads.
 * GitHub sends `null` for an empty body and for a deleted author.
 */
const MergedPullRequest = z.object({
  number: z.number(),
  title: z.string(),
  author: z.object({ login: z.string() }).nullish(),
  url: z.string(),
  body: z.string().nullish(),
});

export function extractReferencedIssues(texts: string[]): number[] {
  const ids = new Set<number>();
  const re = /\b(?:fix(?:es|ed)?|close[sd]?|resolve[sd]?)\s+#(?<issue>\d+)\b/gi;
  for (const text of texts) {
    for (const match of text.matchAll(re)) {
      const issue = match.groups?.issue;
      if (issue === undefined) {
        throw new Error('Issue reference match has no issue number group');
      }
      ids.add(Number.parseInt(issue, 10));
    }
  }
  return Array.from(ids).sort((a, b) => a - b);
}

export function bumpCargoToml(cargoToml: string, version: string): string {
  const sectionRe = /(\[workspace\.package\][\s\S]*?^version\s*=\s*")([^"]+)(")/m;
  if (!sectionRe.test(cargoToml)) {
    throw new Error('Could not locate [workspace.package] version in Cargo.toml');
  }
  return cargoToml.replace(sectionRe, `$1${version}$3`);
}

export function bumpNpmPackageJson(rawJson: string, version: string): string {
  const pkg = JSON.parse(rawJson) as {
    version: string;
    optionalDependencies?: Record<string, string>;
  };
  pkg.version = version;
  if (pkg.optionalDependencies) {
    for (const key of Object.keys(pkg.optionalDependencies)) {
      pkg.optionalDependencies[key] = version;
    }
  }
  return `${JSON.stringify(pkg, null, 2)}\n`;
}

export function validateReleaseFiles(params: {
  version: string;
  cargoToml: string;
  npmPackageJson: string;
  piPackageJson?: string;
  changelog: string;
}): string[] {
  const errors: string[] = [];
  const { version, cargoToml, npmPackageJson, piPackageJson, changelog } = params;

  if (!semver.valid(version)) {
    errors.push(`Invalid semver version: ${version}`);
    return errors;
  }

  const parsedCargo = Bun.TOML.parse(cargoToml) as {
    workspace?: { package?: { version?: string } };
  };
  const cargoVersion = parsedCargo.workspace?.package?.version;
  if (cargoVersion !== version) {
    errors.push(`Cargo.toml has ${cargoVersion ?? '<missing>'}, expected ${version}`);
  }

  const pkg = PackageManifest.parse(JSON.parse(npmPackageJson));
  if (pkg.version !== version) {
    errors.push(
      `npm/ael/package.json version is ${pkg.version ?? '<missing>'}, expected ${version}`,
    );
  }
  for (const [dep, depVer] of Object.entries(pkg.optionalDependencies ?? {})) {
    if (depVer !== version) {
      errors.push(
        `npm/ael/package.json optionalDependencies.${dep} is ${depVer}, expected ${version}`,
      );
    }
  }
  if (piPackageJson !== undefined) {
    const piPkg = PackageManifest.parse(JSON.parse(piPackageJson));
    if (piPkg.version !== version) {
      errors.push(
        `npm/pi-ael/package.json version is ${piPkg.version ?? '<missing>'}, expected ${version}`,
      );
    }
  }

  if (semver.prerelease(version)) {
    if (!/^## \[Unreleased\]$/m.test(changelog)) {
      errors.push('Missing [Unreleased] heading in CHANGELOG.md');
    }
    return errors;
  }

  const escaped = version.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
  const headingRe = new RegExp(`^## \\[${escaped}\\] - \\d{4}-\\d{2}-\\d{2}$`, 'm');
  if (!headingRe.test(changelog)) {
    errors.push(`Missing release heading "## [${version}] - YYYY-MM-DD" in CHANGELOG.md`);
  }
  if (!changelog.includes(`[${version}]: https://github.com/${REPO}/compare/`)) {
    errors.push(
      `Missing compare link "[${version}]: https://github.com/${REPO}/compare/..." in CHANGELOG.md`,
    );
  }
  if (!changelog.includes(`[Unreleased]: https://github.com/${REPO}/compare/v${version}...HEAD`)) {
    errors.push(`Missing updated [Unreleased] compare link for v${version}...HEAD in CHANGELOG.md`);
  }

  return errors;
}

function capture(cmd: string[], cwd: string): { exitCode: number; stdout: string; stderr: string } {
  const proc = Bun.spawnSync(cmd, {
    cwd,
    env: { ...process.env, AEL_NO_DAEMON: '1' },
    stdout: 'pipe',
    stderr: 'pipe',
  });
  return {
    exitCode: proc.exitCode ?? 1,
    stdout: proc.stdout.toString('utf8'),
    stderr: proc.stderr.toString('utf8'),
  };
}

function runInherited(cmd: string[], cwd: string): void {
  const proc = Bun.spawnSync(cmd, {
    cwd,
    env: { ...process.env, AEL_NO_DAEMON: '1' },
    stdout: 'inherit',
    stderr: 'inherit',
    stdin: 'inherit',
  });
  if (proc.exitCode !== 0) {
    process.exit(proc.exitCode ?? 1);
  }
}

function prepareRelease(root: string): void {
  const branch = capture(['git', 'rev-parse', '--abbrev-ref', 'HEAD'], root).stdout.trim();
  const status = capture(['git', 'status', '--porcelain'], root).stdout.trim();
  runInherited(['git', 'fetch', '--tags', 'origin'], root);
  const aheadBehind = capture(
    ['git', 'rev-list', '--left-right', '--count', 'HEAD...origin/main'],
    root,
  ).stdout.trim();

  const tags = capture(['git', 'tag', '--list', 'v[0-9]*.[0-9]*.[0-9]*', '--sort=-v:refname'], root)
    .stdout.trim()
    .split('\n')
    .filter(Boolean);
  const prevTag = tags.find((tag) => /^v\d+\.\d+\.\d+$/.test(tag)) ?? '';

  const cargoToml = fs.readFileSync(path.join(root, 'Cargo.toml'), 'utf8');
  const parsedCargo = Bun.TOML.parse(cargoToml) as {
    workspace?: { package?: { version?: string } };
  };
  const cargoVersion = parsedCargo.workspace?.package?.version ?? '<missing>';
  const npmPkg = PackageManifest.parse(
    JSON.parse(fs.readFileSync(path.join(root, 'npm/ael/package.json'), 'utf8')),
  );
  const piPkg = PackageManifest.parse(
    JSON.parse(fs.readFileSync(path.join(root, 'npm/pi-ael/package.json'), 'utf8')),
  );

  console.log('## Pre-flight');
  console.log(`- branch: ${branch}${branch === 'main' ? '' : ' (WARNING: not main)'}`);
  console.log(`- working tree: ${status ? 'DIRTY' : 'clean'}`);
  console.log(`- ahead/behind origin/main: ${aheadBehind}`);
  console.log(`- previous stable tag: ${prevTag || '<none>'}`);
  console.log(`- Cargo.toml version: ${cargoVersion}`);
  console.log(`- npm/ael/package.json version: ${npmPkg.version}`);
  console.log(`- npm/pi-ael/package.json version: ${piPkg.version}`);

  console.log('\n## Recent CI runs on main');
  runInherited(['gh', 'run', 'list', '--branch', 'main', '--limit', '5'], root);

  if (!prevTag) {
    return;
  }

  console.log(`\n## Commits since ${prevTag}`);
  const commitsRes = capture(['git', 'log', `${prevTag}..HEAD`, '--pretty=format:%h %H %s'], root);
  console.log(commitsRes.stdout.trim() || '(none)');

  const prevDate = capture(['git', 'log', '-1', '--format=%cI', prevTag], root).stdout.trim();
  console.log(`\n## Merged PRs since ${prevTag} (${prevDate})`);
  const prsRes = capture(
    [
      'gh',
      'pr',
      'list',
      '--state',
      'merged',
      '--base',
      'main',
      '--search',
      `merged:>=${prevDate}`,
      '--json',
      'number,title,author,url,body',
    ],
    root,
  );
  const prs =
    prsRes.exitCode === 0 ? z.array(MergedPullRequest).parse(JSON.parse(prsRes.stdout)) : [];
  for (const pr of prs) {
    console.log(`- #${pr.number} ${pr.title} (@${pr.author?.login ?? 'unknown'}) ${pr.url}`);
  }

  const issueIds = extractReferencedIssues([
    commitsRes.stdout,
    ...prs.map((p) => `${p.title}\n${p.body ?? ''}`),
  ]);
  if (issueIds.length > 0) {
    console.log('\n## Referenced issues (REST-verified reporters)');
    for (const id of issueIds) {
      const res = capture(
        [
          'gh',
          'api',
          `repos/${REPO}/issues/${id}`,
          '--jq',
          '{number, title, reporter: .user.login, url: .html_url}',
        ],
        root,
      );
      if (res.exitCode === 0) {
        console.log(res.stdout.trim());
      }
    }
  }
}

function cutRelease(
  root: string,
  version: string,
  opts: { ship: boolean; bumpOnly: boolean },
): void {
  if (!semver.valid(version)) {
    console.error(`Invalid semver version: ${version}`);
    process.exit(2);
  }

  const cargoPath = path.join(root, 'Cargo.toml');
  const npmPath = path.join(root, 'npm/ael/package.json');
  const piNpmPath = path.join(root, 'npm/pi-ael/package.json');
  const changelogPath = path.join(root, 'CHANGELOG.md');

  console.log(`==> bumping versions to ${version}`);
  fs.writeFileSync(cargoPath, bumpCargoToml(fs.readFileSync(cargoPath, 'utf8'), version));
  fs.writeFileSync(npmPath, bumpNpmPackageJson(fs.readFileSync(npmPath, 'utf8'), version));
  fs.writeFileSync(piNpmPath, bumpNpmPackageJson(fs.readFileSync(piNpmPath, 'utf8'), version));
  runInherited(['cargo', 'metadata', '--format-version', '1'], root);

  if (opts.bumpOnly) {
    console.log(`==> versions bumped to ${version} (re-run without --bump-only)`);
    return;
  }

  console.log('==> validating version parity and CHANGELOG.md');
  const errors = validateReleaseFiles({
    version,
    cargoToml: fs.readFileSync(cargoPath, 'utf8'),
    npmPackageJson: fs.readFileSync(npmPath, 'utf8'),
    piPackageJson: fs.readFileSync(piNpmPath, 'utf8'),
    changelog: fs.readFileSync(changelogPath, 'utf8'),
  });
  if (errors.length > 0) {
    for (const err of errors) {
      console.error(`ERROR: ${err}`);
    }
    process.exit(1);
  }

  console.log('==> cargo check --locked --workspace');
  runInherited(['cargo', 'check', '--locked', '--workspace'], root);

  console.log('==> npm wrapper test');
  runInherited(['node', 'npm/scripts/npm-wrapper.test.mjs'], root);

  console.log('==> Check the spec and pin file');
  runInherited(['bun', 'run', 'scripts/gate.ts', '--spec-only'], root);

  if (!opts.ship) {
    console.log(
      `\nRelease v${version} validated cleanly. Review git diff and re-run with --ship to commit, tag, and push.`,
    );
    return;
  }

  const tag = `v${version}`;
  const files = ['Cargo.toml', 'Cargo.lock', 'npm/ael/package.json', 'npm/pi-ael/package.json'];
  if (!semver.prerelease(version)) {
    files.push('CHANGELOG.md');
  }
  runInherited(['git', 'commit', '-m', `chore(release): cut ${tag}`, '--', ...files], root);
  runInherited(['git', 'tag', '-a', tag, '-m', tag], root);
  runInherited(['git', 'push', 'origin', 'main', tag], root);
  console.log(`\nShipped ${tag}. Check workflow: gh run list --workflow release.yml --limit 3`);
}

if (import.meta.main) {
  const root = path.resolve(import.meta.dir, '..');
  const program = new Command()
    .name('release')
    .description('AEL release preparation and cutting helper');

  program
    .command('prepare')
    .description(
      'Run pre-flight checks and dump commits, merged PRs, and verified issue reporters since the last tag',
    )
    .action(() => prepareRelease(root));

  program
    .command('cut')
    .description('Bump versions, validate parity/build/spec, and optionally commit, tag, and push')
    .argument('<version>', 'Semver version without leading v (e.g. 0.3.0)')
    .option(
      '--bump-only',
      'Only bump Cargo.toml, Cargo.lock, npm/ael/package.json, and npm/pi-ael/package.json',
      false,
    )
    .option('--ship', 'Commit, tag, and push to origin after all validations pass', false)
    .action((version: string, opts: { ship: boolean; bumpOnly: boolean }) =>
      cutRelease(root, version, opts),
    );

  program.parse(process.argv);
}
