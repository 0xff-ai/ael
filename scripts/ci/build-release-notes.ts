#!/usr/bin/env bun
import fs from 'node:fs';
import path from 'node:path';
import { Command } from 'commander';
import semver from 'semver';

export interface ReleaseNotesInput {
  tag: string;
  repo: string;
  changelog: string;
}

export interface ReleaseNotesOutput {
  version: string;
  isPrerelease: boolean;
  body: string;
}

function escapeRegExp(value: string): string {
  return value.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
}

export function buildReleaseNotes(input: ReleaseNotesInput): ReleaseNotesOutput {
  const { tag, repo, changelog } = input;
  if (!tag.startsWith('v')) {
    throw new Error(`Expected a v-prefixed release tag, got: ${tag}`);
  }
  if (!repo.includes('/')) {
    throw new Error(`Expected repository in owner/repo format, got: ${repo}`);
  }

  const version = tag.slice(1);
  const parsed = semver.parse(version);
  if (!parsed) {
    throw new Error(`Invalid semver version in tag ${tag}`);
  }

  const normalized = changelog.replace(/\r\n/g, '\n');

  if (parsed.prerelease.length > 0) {
    if (!/^## \[Unreleased\]\s*$/m.test(normalized)) {
      throw new Error('Missing "## [Unreleased]" heading in CHANGELOG.md');
    }
    const stableVersion = `${parsed.major}.${parsed.minor}.${parsed.patch}`;
    const url = `https://github.com/${repo}/blob/${tag}/CHANGELOG.md#unreleased`;
    return {
      version,
      isPrerelease: true,
      body: `> Pre-release candidate for ${stableVersion}. See [CHANGELOG.md](${url}) for the full draft release notes.\n`,
    };
  }

  const escaped = escapeRegExp(version);
  const headingRe = new RegExp(`^## \\[${escaped}\\](?:\\s*-\\s*\\d{4}-\\d{2}-\\d{2})?\\s*$`);
  const lines = normalized.split('\n');
  const startIdx = lines.findIndex((line) => headingRe.test(line));
  if (startIdx === -1) {
    throw new Error(`Missing "## [${version}]" section in CHANGELOG.md`);
  }

  const bodyLines: string[] = [];
  for (let i = startIdx + 1; i < lines.length; i += 1) {
    const line = lines[i];
    if (/^## /.test(line) || /^\[[^\]]+\]:\s+https?:\/\//.test(line)) {
      break;
    }
    bodyLines.push(line);
  }

  const section = bodyLines.join('\n').trim();
  if (!section) {
    throw new Error(`Empty "## [${version}]" section in CHANGELOG.md`);
  }

  const linkRe = new RegExp(`^\\[${escaped}\\]:\\s+(\\S+)\\s*$`, 'm');
  const compareUrl = normalized.match(linkRe)?.[1];
  const body = compareUrl ? `${section}\n\n**Full Changelog**: ${compareUrl}\n` : `${section}\n`;

  return {
    version,
    isPrerelease: false,
    body,
  };
}

function main(): void {
  const program = new Command()
    .name('build-release-notes')
    .description(
      'Build GitHub Release notes from CHANGELOG.md (curated full notes for stable, draft pointer for RCs)',
    )
    .requiredOption('--tag <tag>', 'Release tag with leading v (e.g. v0.3.0 or v0.3.0-rc.2)')
    .option('--changelog <path>', 'Path to CHANGELOG.md', 'CHANGELOG.md')
    .option(
      '--repo <owner/repo>',
      'Target repository',
      process.env.GITHUB_REPOSITORY ?? '0xff-ai/ael',
    )
    .option('--output <path>', 'Write rendered Markdown to this file instead of stdout')
    .parse(process.argv);

  const opts = program.opts<{ tag: string; changelog: string; repo: string; output?: string }>();
  const changelog = fs.readFileSync(opts.changelog, 'utf8');
  const result = buildReleaseNotes({ tag: opts.tag, repo: opts.repo, changelog });

  if (opts.output) {
    fs.mkdirSync(path.dirname(opts.output), { recursive: true });
    fs.writeFileSync(opts.output, result.body, 'utf8');
  } else {
    process.stdout.write(result.body);
  }
}

if (import.meta.main) {
  main();
}
