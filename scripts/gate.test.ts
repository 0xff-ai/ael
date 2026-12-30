import { describe, expect, it, test } from 'bun:test';
import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { diffArtifact } from './gate.ts';

test('only an explicitly empty successful projection clears a review', () => {
  expect(diffArtifact(0, '', '')).toEqual({ status: 'clean', exitCode: 0 });
  expect(diffArtifact(0, undefined, '').status).toBe('unavailable');
  expect(diffArtifact(1, '', '').status).toBe('unavailable');
  expect(diffArtifact(1, 'finding', '').status).toBe('review');
  expect(diffArtifact(70, undefined, 'compile failed')).toEqual({
    status: 'unavailable',
    exitCode: 70,
    diagnostics: 'compile failed',
  });
});

describe('spec gate', () => {
  it.each([
    // nonfatal, check status, diff status, gate status
    ['unset', 0, 1, 1],
    ['0', 0, 1, 1],
    ['1', 0, 0, 0],
    ['1', 0, 1, 0],
    ['1', 0, 70, 0],
    ['1', 3, 0, 3],
  ] as const)('nonfatal=%s check=%i diff=%i exits %i', (nonfatal, check, diff, expected) => {
    const root = fs.mkdtempSync(path.join(os.tmpdir(), 'ael-gate-'));
    try {
      execFileSync('git', ['init', '-q'], { cwd: root });
      for (const message of ['base', 'head']) {
        execFileSync(
          'git',
          [
            '-c',
            'user.name=test',
            '-c',
            'user.email=test@example.org',
            'commit',
            '--no-gpg-sign',
            '--allow-empty',
            '-m',
            message,
          ],
          { cwd: root },
        );
      }

      const bin = path.join(root, 'ael');
      const out = path.join(root, 'review.json');
      fs.writeFileSync(
        bin,
        `#!/bin/sh
case "$1" in
  check) exit ${check} ;;
  diff) echo report; exit ${diff} ;;
  *) exit 99 ;;
esac
`,
        { mode: 0o755 },
      );
      const gate = path.join(import.meta.dir, 'gate.ts');
      const result = Bun.spawnSync([process.execPath, gate, '--spec-only', '--base', 'HEAD^'], {
        env: {
          ...process.env,
          AEL_GATE_ROOT: root,
          AEL_BIN: bin,
          AEL_DIFF_OUT: out,
          AEL_DIFF_NONFATAL: nonfatal === 'unset' ? undefined : nonfatal,
          GITHUB_STEP_SUMMARY: '',
        },
      });
      expect(result.exitCode).toBe(expected);
      expect(JSON.parse(fs.readFileSync(out, 'utf8')).exitCode).toBe(diff);
    } finally {
      fs.rmSync(root, { recursive: true, force: true });
    }
  });
});
