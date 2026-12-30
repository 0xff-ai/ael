#!/usr/bin/env bun
import fs from 'node:fs';
import path from 'node:path';
import { Octokit } from '@octokit/rest';
import { Command } from 'commander';
import { z } from 'zod';

export const COMMENT_MARKER = '<!-- ael-diff-comment -->';
const artifactSchema = z.discriminatedUnion('status', [
  z.object({ status: z.literal('clean'), exitCode: z.literal(0) }).strict(),
  z
    .object({
      status: z.literal('review'),
      exitCode: z.union([z.literal(0), z.literal(1)]),
      body: z.string().max(58_000).startsWith(`${COMMENT_MARKER}\n`),
    })
    .strict(),
  z
    .object({
      status: z.literal('unavailable'),
      exitCode: z.number().int(),
      diagnostics: z.string(),
    })
    .strict(),
]);

/** The fields of a `workflow_run` event payload that this script reads. */
export const EventPayload = z.object({
  workflow_run: z
    .object({
      head_sha: z.string().optional(),
      html_url: z.string().optional(),
      pull_requests: z.array(z.object({ number: z.number() })).nullish(),
    })
    .optional(),
});

function readArtifact(file: string): unknown {
  if (!fs.existsSync(file)) {
    return undefined;
  }
  try {
    return JSON.parse(fs.readFileSync(file, 'utf8'));
  } catch (error) {
    if (!(error instanceof SyntaxError)) {
      throw error;
    }
  }
  return undefined;
}

export function formatDiffComment(
  artifact: unknown,
  existing: string | undefined,
  runSha: string,
  headSha: string,
  runUrl: string,
): string | undefined {
  if (!runSha || runSha !== headSha) {
    return;
  }
  const result = artifactSchema.safeParse(artifact).data;
  if (!result) {
    return;
  }
  if (result.status === 'clean') {
    const cleared = `${COMMENT_MARKER}\n### 🟢 AEL — No changes requiring review.`;
    return existing && existing !== cleared ? cleared : undefined;
  }

  let body: string;
  if (result.status === 'unavailable') {
    const preview = result.diagnostics
      .trim()
      .slice(0, 1000)
      .replace(/[&<>[\]()`*_~!\\@#|]/g, (ch) => `&#${ch.charCodeAt(0)};`)
      .replace(/[\r\n]+/g, '<br>');
    body = `${COMMENT_MARKER}\n### ⚪ AEL — Comparison unavailable\n\nExit ${result.exitCode}`;
    if (preview) {
      body += `<br>${preview}`;
    }
  } else {
    // PR artifacts are untrusted even though this workflow runs on the default branch.
    const markdown = result.body.slice(COMMENT_MARKER.length).trim();
    if (!markdown || /[<>[\]`@\\]/.test(markdown.replace(/<br>|<\/?(?:details|summary)>/g, ''))) {
      return;
    }
    body = `${COMMENT_MARKER}\n${markdown}`;
  }
  return `${body}\n\n[CI run](${runUrl})`;
}

async function main(): Promise<void> {
  const program = new Command()
    .name('post-ael-diff-comment')
    .description('Post or update a sticky AEL semantic diff comment on a pull request')
    .requiredOption('--artifact-dir <dir>', 'Directory containing review.json')
    .option('--repo <owner/repo>', 'Target repository', process.env.GITHUB_REPOSITORY)
    .option(
      '--event-path <path>',
      'Path to GitHub Actions event JSON',
      process.env.GITHUB_EVENT_PATH,
    )
    .parse(process.argv);

  const opts = program.opts<{ artifactDir: string; repo?: string; eventPath?: string }>();
  const artifact = readArtifact(path.join(opts.artifactDir, 'review.json'));
  if (!artifactSchema.safeParse(artifact).success) {
    console.log('Missing or invalid AEL review artifact. Skipping comment.');
    return;
  }
  const [owner, repo] = opts.repo?.split('/') ?? [];
  if (!owner || !repo) {
    throw new Error('Missing --repo (or GITHUB_REPOSITORY) in owner/repo format');
  }
  const token = process.env.GITHUB_TOKEN || process.env.GH_TOKEN;
  if (!token) {
    throw new Error('Missing GITHUB_TOKEN or GH_TOKEN');
  }

  const run =
    opts.eventPath && fs.existsSync(opts.eventPath)
      ? EventPayload.parse(JSON.parse(fs.readFileSync(opts.eventPath, 'utf8'))).workflow_run
      : undefined;

  const octokit = new Octokit({ auth: token });
  let prNumber = run?.pull_requests?.[0]?.number;

  // Fork PRs omit workflow_run.pull_requests; resolve by head_sha instead.
  if (!prNumber && run?.head_sha) {
    const openPrs = await octokit.paginate(octokit.rest.pulls.list, {
      owner,
      repo,
      state: 'open',
      per_page: 100,
    });
    prNumber = openPrs.find((openPr) => openPr.head?.sha === run.head_sha)?.number;
  }

  if (!prNumber) {
    console.log('Could not resolve an open PR for this CI run; skipping comment.');
    return;
  }

  if (!run?.head_sha || !run.html_url) {
    return;
  }
  const comments = await octokit.paginate(octokit.rest.issues.listComments, {
    owner,
    repo,
    issue_number: prNumber,
    per_page: 100,
  });

  const existing = comments.find(
    (comment) =>
      comment.user?.login === 'github-actions[bot]' && comment.body?.startsWith(COMMENT_MARKER),
  );

  const { data: pr } = await octokit.rest.pulls.get({ owner, repo, pull_number: prNumber });
  if (pr.state !== 'open') {
    return;
  }
  const body = formatDiffComment(artifact, existing?.body, run.head_sha, pr.head.sha, run.html_url);
  if (!body) {
    return;
  }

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
