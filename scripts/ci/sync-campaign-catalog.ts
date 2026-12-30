#!/usr/bin/env bun
import fs from 'node:fs';
import { Octokit } from '@octokit/rest';
import { Command } from 'commander';
import { z } from 'zod';

export const START_MARKER = '<!-- campaign-catalog:start -->';
export const END_MARKER = '<!-- campaign-catalog:end -->';

const CampaignSchema = z.object({
  label: z.string().min(1),
  root_issue: z.number().int().positive(),
  title: z.string().min(1),
  closed_window_days: z.number().int().positive().default(30),
});

const CampaignsConfigSchema = z.object({
  campaigns: z.array(CampaignSchema),
});

export interface CatalogIssue {
  number: number;
  title: string;
  labels?: Array<string | { name?: string }>;
  updated_at?: string | null;
  closed_at?: string | null;
  pull_request?: unknown;
}

function escapeCell(text: string): string {
  return text.replace(/\r?\n/g, ' ').replace(/\|/g, '\\|').trim();
}

function isoDate(timestamp: string | null | undefined): string {
  return timestamp ? timestamp.slice(0, 10) : '—';
}

function formatLabels(issue: CatalogIssue, campaignLabel: string): string {
  const names = (issue.labels ?? [])
    .map((l) => (typeof l === 'string' ? l : l?.name))
    .filter((n): n is string => Boolean(n && n !== campaignLabel && n !== 'campaign'))
    .sort();
  return names.length === 0 ? '—' : names.map((n) => `\`${escapeCell(n)}\``).join(' ');
}

export function renderCatalog(params: {
  campaignLabel: string;
  openIssues: CatalogIssue[];
  recentClosedIssues: CatalogIssue[];
  closedWindowDays?: number;
}): string {
  const { campaignLabel, openIssues, recentClosedIssues, closedWindowDays = 30 } = params;
  const sortedOpen = [...openIssues].sort(
    (a, b) =>
      String(b.updated_at ?? '').localeCompare(String(a.updated_at ?? '')) || b.number - a.number,
  );
  const sortedClosed = [...recentClosedIssues].sort(
    (a, b) =>
      String(b.closed_at ?? b.updated_at ?? '').localeCompare(
        String(a.closed_at ?? a.updated_at ?? ''),
      ) || b.number - a.number,
  );

  const lines = [
    START_MARKER,
    '## Live catalog',
    '',
    `**Open:** ${sortedOpen.length} · **Closed (last ${closedWindowDays}d):** ${sortedClosed.length}`,
    '',
  ];

  if (sortedOpen.length === 0) {
    lines.push(`_No open \`${campaignLabel}\` observations yet._`);
  } else {
    lines.push('| # | Observation | Labels | Updated |');
    lines.push('| :--- | :--- | :--- | :--- |');
    for (const issue of sortedOpen) {
      lines.push(
        `| #${issue.number} | ${escapeCell(issue.title)} | ${formatLabels(issue, campaignLabel)} | ${isoDate(issue.updated_at)} |`,
      );
    }
  }

  if (sortedClosed.length > 0) {
    lines.push('', '<details>');
    lines.push(
      `<summary>Recently closed (last ${closedWindowDays} days: ${sortedClosed.length})</summary>`,
      '',
    );
    for (const issue of sortedClosed) {
      lines.push(
        `- #${issue.number} ${escapeCell(issue.title)} _(closed ${isoDate(issue.closed_at ?? issue.updated_at)})_`,
      );
    }
    lines.push('', '</details>');
  }

  lines.push(END_MARKER);
  return lines.join('\n');
}

export function spliceCatalog(body: string, renderedCatalog: string): string {
  const startIdx = body.indexOf(START_MARKER);
  const endIdx = body.indexOf(END_MARKER);
  if (startIdx !== -1 && endIdx !== -1 && endIdx > startIdx) {
    return `${body.slice(0, startIdx)}${renderedCatalog}${body.slice(endIdx + END_MARKER.length)}`;
  }
  return `${body.trimEnd()}\n\n---\n\n${renderedCatalog}\n`;
}

async function main(): Promise<void> {
  const program = new Command()
    .name('sync-campaign-catalog')
    .description('Sync pinned campaign root issues from .github/campaigns.json')
    .option('--config <path>', 'Path to campaigns.json', '.github/campaigns.json')
    .option('--repo <owner/repo>', 'Target repository', process.env.GITHUB_REPOSITORY)
    .option('--label <label>', 'Sync only one campaign label', process.env.INPUT_LABEL || '')
    .parse(process.argv);

  const opts = program.opts<{ config: string; repo?: string; label: string }>();
  if (!opts.repo?.includes('/')) {
    throw new Error('Missing --repo (or GITHUB_REPOSITORY) in owner/repo format');
  }
  const token = process.env.GITHUB_TOKEN || process.env.GH_TOKEN;
  if (!token) {
    throw new Error('Missing GITHUB_TOKEN or GH_TOKEN');
  }

  const [owner, repo] = opts.repo.split('/');
  const config = CampaignsConfigSchema.parse(JSON.parse(fs.readFileSync(opts.config, 'utf8')));
  const campaigns = config.campaigns.filter((c) => !opts.label || c.label === opts.label);

  if (campaigns.length === 0) {
    console.log(`No matching campaigns found (filter: ${opts.label || 'all'}).`);
    return;
  }

  const octokit = new Octokit({ auth: token });
  const now = new Date();

  for (const campaign of campaigns) {
    const sinceDate = new Date(now.getTime() - campaign.closed_window_days * 24 * 60 * 60 * 1000);

    const [openRaw, closedRaw, rootResp] = await Promise.all([
      octokit.paginate(octokit.rest.issues.listForRepo, {
        owner,
        repo,
        labels: campaign.label,
        state: 'open',
        per_page: 100,
      }),
      octokit.paginate(octokit.rest.issues.listForRepo, {
        owner,
        repo,
        labels: campaign.label,
        state: 'closed',
        since: sinceDate.toISOString(),
        per_page: 100,
      }),
      octokit.rest.issues.get({ owner, repo, issue_number: campaign.root_issue }),
    ]);

    const isItem = (item: CatalogIssue) =>
      !item.pull_request && item.number !== campaign.root_issue;
    const openIssues = openRaw.filter(isItem);
    const recentClosedIssues = closedRaw.filter((item) => {
      if (!isItem(item)) {
        return false;
      }
      return item.closed_at ? new Date(item.closed_at) >= sinceDate : true;
    });

    const rendered = renderCatalog({
      campaignLabel: campaign.label,
      openIssues,
      recentClosedIssues,
      closedWindowDays: campaign.closed_window_days,
    });

    const currentBody = rootResp.data.body ?? '';
    const nextBody = spliceCatalog(currentBody, rendered);
    if (nextBody === currentBody) {
      console.log(`Campaign "${campaign.label}" (#${campaign.root_issue}): already up to date.`);
      continue;
    }

    await octokit.rest.issues.update({
      owner,
      repo,
      issue_number: campaign.root_issue,
      body: nextBody,
    });
    console.log(
      `Campaign "${campaign.label}" (#${campaign.root_issue}): updated (${openIssues.length} open, ${recentClosedIssues.length} recently closed).`,
    );
  }
}

if (import.meta.main) {
  await main();
}
