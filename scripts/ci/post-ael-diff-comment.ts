#!/usr/bin/env bun
import { Octokit } from '@octokit/rest';
import { Command } from 'commander';
import fs from 'node:fs';
import path from 'node:path';

export const COMMENT_MARKER = '<!-- ael-diff-comment -->';
const MAX_DIFF_CHARS = 58000;

export function formatDiffComment(params: { diffText: string; exitCode: number; runUrl?: string }): string {
  const trimmed = params.diffText.trim();
  const safeBody = trimmed.slice(0, MAX_DIFF_CHARS).replace(/```/g, '``\u200b`');
  const truncated = trimmed.length > MAX_DIFF_CHARS;

  const needsReview =
    trimmed.includes('Contract text changed — review required') ||
    trimmed.includes('Locked changes — review required');

  let badge = 'Passed';
  if (params.exitCode !== 0) badge = 'Breaking change detected';
  else if (needsReview) badge = 'Review required';

  const lines = [
    COMMENT_MARKER,
    `### AEL semantic diff — ${badge}`,
    '',
    '```text',
    safeBody || '(no semantic diff output)',
    '```',
  ];

  if (truncated && params.runUrl) {
    lines.push('', `_(Output truncated to ${MAX_DIFF_CHARS} characters; see [CI run](${params.runUrl}) for full output.)_`);
  } else if (params.runUrl) {
    lines.push('', `<sub>Updated from [CI run](${params.runUrl}).</sub>`);
  }

  return lines.join('\n');
}

async function main(): Promise<void> {
  const program = new Command()
    .name('post-ael-diff-comment')
    .description('Post or update a sticky AEL semantic diff comment on a pull request')
    .requiredOption('--artifact-dir <dir>', 'Directory containing ael-diff.txt and ael-diff.txt.status')
    .option('--repo <owner/repo>', 'Target repository', process.env.GITHUB_REPOSITORY)
    .option('--event-path <path>', 'Path to GitHub Actions event JSON', process.env.GITHUB_EVENT_PATH)
    .parse(process.argv);

  const opts = program.opts<{ artifactDir: string; repo?: string; eventPath?: string }>();
  const diffPath = path.join(opts.artifactDir, 'ael-diff.txt');
  const statusPath = path.join(opts.artifactDir, 'ael-diff.txt.status');

  if (!fs.existsSync(diffPath)) {
    console.log('No ael-diff.txt artifact found; skipping PR comment.');
    return;
  }
  if (!opts.repo || !opts.repo.includes('/')) {
    throw new Error('Missing --repo (or GITHUB_REPOSITORY) in owner/repo format');
  }
  const token = process.env.GITHUB_TOKEN || process.env.GH_TOKEN;
  if (!token) {
    throw new Error('Missing GITHUB_TOKEN or GH_TOKEN');
  }

  const diffText = fs.readFileSync(diffPath, 'utf8');
  const exitCode = fs.existsSync(statusPath)
    ? Number.parseInt(fs.readFileSync(statusPath, 'utf8').trim(), 10) || 0
    : 0;

  const eventPayload = opts.eventPath && fs.existsSync(opts.eventPath)
    ? (JSON.parse(fs.readFileSync(opts.eventPath, 'utf8')) as {
        workflow_run?: {
          head_sha?: string;
          html_url?: string;
          pull_requests?: Array<{ number: number }>;
        };
      })
    : {};

  const [owner, repo] = opts.repo.split('/');
  const octokit = new Octokit({ auth: token });
  const run = eventPayload.workflow_run;
  let prNumber = run?.pull_requests?.[0]?.number;

  // Fork PRs omit workflow_run.pull_requests; resolve by head_sha instead.
  if (!prNumber && run?.head_sha) {
    const openPrs = await octokit.paginate(octokit.rest.pulls.list, {
      owner,
      repo,
      state: 'open',
      per_page: 100,
    });
    prNumber = openPrs.find((pr) => pr.head?.sha === run.head_sha)?.number;
  }

  if (!prNumber) {
    console.log('Could not resolve an open PR for this CI run; skipping comment.');
    return;
  }

  const body = formatDiffComment({ diffText, exitCode, runUrl: run?.html_url });
  const comments = await octokit.paginate(octokit.rest.issues.listComments, {
    owner,
    repo,
    issue_number: prNumber,
    per_page: 100,
  });

  const existing = comments.find(
    (c) => c.user?.type === 'Bot' && typeof c.body === 'string' && c.body.includes(COMMENT_MARKER)
  );

  if (existing) {
    if (existing.body === body) {
      console.log(`PR #${prNumber}: AEL diff comment already up to date.`);
      return;
    }
    await octokit.rest.issues.updateComment({ owner, repo, comment_id: existing.id, body });
    console.log(`PR #${prNumber}: updated sticky AEL diff comment.`);
  } else {
    await octokit.rest.issues.createComment({ owner, repo, issue_number: prNumber, body });
    console.log(`PR #${prNumber}: created sticky AEL diff comment.`);
  }
}

if (import.meta.main) {
  await main();
}
