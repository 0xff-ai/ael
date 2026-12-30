import { expect, test } from 'bun:test';
import { COMMENT_MARKER, EventPayload, formatDiffComment } from './post-ael-diff-comment.ts';

const clean = { status: 'clean', exitCode: 0 };
const previous = `${COMMENT_MARKER}\nwarning`;
const render = (artifact: unknown, existing?: string, head = 'abc') =>
  formatDiffComment(artifact, existing, 'abc', head, 'https://github.com/org/repo/actions/runs/1');

test('clean comparisons stay silent or clear once', () => {
  expect(render(clean)).toBeUndefined();
  const cleared = render(clean, previous);
  expect(cleared).toContain('🟢 AEL — No changes requiring review.');
  expect(render(clean, cleared)).toBeUndefined();
});

test('missing, malformed and stale artifacts never clear a warning', () => {
  for (const artifact of [
    undefined,
    {},
    { status: 'clean' },
    { status: 'review', exitCode: 1, body: '' },
  ]) {
    expect(render(artifact, previous)).toBeUndefined();
  }
  expect(render(clean, previous, 'new')).toBeUndefined();
});

test('exit 70 shows bounded diagnostics and CI link', () => {
  const body = render({
    status: 'unavailable',
    exitCode: 70,
    diagnostics: `base compile <error> @team ${'x'.repeat(70_000)}`,
  });
  expect(body).toContain('### ⚪ AEL — Comparison unavailable');
  expect(body).toContain('base compile');
  expect(body).toContain('[CI run]');
  expect(body).not.toContain('<error>');
  expect(body).not.toContain('Breaking');
  expect(body?.length).toBeLessThan(10_000);
});

test('review uses native Markdown', () => {
  const body = render({
    status: 'review',
    exitCode: 1,
    body: `${COMMENT_MARKER}\n### 🔴 AEL — Breaking changes\n\n- **Requirement removed**`,
  });
  expect(body).toStartWith(COMMENT_MARKER);
  expect(body).toContain('**Requirement removed**');
  expect(body).not.toContain('```');
});

test('untrusted artifact markup cannot introduce links, mentions or another marker', () => {
  for (const payload of ['[click](https://example.com)', '@team', COMMENT_MARKER, '<img src=x>']) {
    const artifact = { status: 'review', exitCode: 0, body: `${COMMENT_MARKER}\n${payload}` };
    expect(render(artifact, previous)).toBeUndefined();
  }
});

test('workflow_run payload accepts null pull_requests', () => {
  const parsed = EventPayload.parse({
    workflow_run: {
      head_sha: 'abc',
      html_url: 'https://github.com/org/repo/actions/runs/1',
      pull_requests: null,
    },
  });
  expect(parsed.workflow_run?.pull_requests).toBeNull();
});
