import { describe, expect, it } from 'bun:test';
import { COMMENT_MARKER, formatDiffComment } from './post-ael-diff-comment.ts';

describe('post-ael-diff-comment', () => {
  it('detects review-required badges and neutralizes inner triple backticks', () => {
    const body = formatDiffComment({
      diffText: 'Locked changes — review required\n```kcl\nx = 1\n```',
      exitCode: 0,
      runUrl: 'https://github.com/0xff-ai/ael/actions/runs/1',
    });
    expect(body).toStartWith(COMMENT_MARKER);
    expect(body).toContain('### AEL semantic diff — Review required');
    const inner = body.slice(body.indexOf('```text\n') + 8, body.lastIndexOf('\n```'));
    expect(inner).not.toContain('```');
  });

  it('marks non-zero exit codes as breaking', () => {
    const body = formatDiffComment({ diffText: 'breaking diff', exitCode: 1 });
    expect(body).toContain('### AEL semantic diff — Breaking change detected');
  });
});
