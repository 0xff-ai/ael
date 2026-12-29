#!/usr/bin/env bun
import crypto from 'node:crypto';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { Command } from 'commander';

export interface CiOptions {
  e2e: boolean;
  ui: boolean;
  specOnly: boolean;
  worktree: boolean;
  base?: string;
}

export function diffArtifact(exitCode: number, body: string | undefined, diagnostics: string) {
  if (exitCode === 0 && body === '') {
    return { status: 'clean', exitCode };
  }
  if ((exitCode === 0 || exitCode === 1) && body) {
    return { status: 'review', exitCode, body };
  }
  return { status: 'unavailable', exitCode, diagnostics: diagnostics.slice(0, 4000) };
}

function runInherited(
  cmd: string[],
  cwd: string,
  env: Record<string, string | undefined> = {},
): void {
  const proc = Bun.spawnSync(cmd, {
    cwd,
    env: { ...process.env, AEL_NO_DAEMON: '1', ...env },
    stdout: 'inherit',
    stderr: 'inherit',
    stdin: 'inherit',
  });
  if (proc.exitCode !== 0) {
    process.exit(proc.exitCode ?? 1);
  }
}

function capture(cmd: string[], cwd: string, env: Record<string, string | undefined> = {}) {
  const proc = Bun.spawnSync(cmd, {
    cwd,
    env: { ...process.env, AEL_NO_DAEMON: '1', ...env },
    stdout: 'pipe',
    stderr: 'pipe',
  });
  return {
    exitCode: proc.exitCode ?? 1,
    stdout: proc.stdout.toString('utf8'),
    stderr: proc.stderr.toString('utf8'),
  };
}

export function resolveBase(root: string, explicitBase?: string): { base: string; reason: string } {
  if (explicitBase) {
    const verified = capture(
      ['git', 'rev-parse', '--verify', '--quiet', `${explicitBase}^{commit}`],
      root,
    );
    if (verified.exitCode !== 0) {
      console.error(`unknown --base revision: ${explicitBase}`);
      process.exit(2);
    }
    return { base: verified.stdout.trim(), reason: `--base ${explicitBase}` };
  }

  if (process.env.AEL_BASE) {
    return { base: process.env.AEL_BASE, reason: 'AEL_BASE' };
  }

  for (const candidate of ['upstream/main', 'origin/main', 'main']) {
    const exists = capture(
      ['git', 'rev-parse', '--verify', '--quiet', `${candidate}^{commit}`],
      root,
    );
    if (exists.exitCode !== 0) {
      continue;
    }
    const mb = capture(['git', 'merge-base', 'HEAD', candidate], root);
    if (mb.exitCode === 0 && mb.stdout.trim()) {
      return { base: mb.stdout.trim(), reason: `merge-base with ${candidate}; AEL_BASE unset` };
    }
  }

  return { base: 'HEAD', reason: '' };
}

function runInWorktree(srcRoot: string, opts: CiOptions): void {
  const targetDir = path.join(srcRoot, 'target', 'ci-worktree');
  const tmpRoot = (process.env.TMPDIR || os.tmpdir()).replace(/\/+$/, '');
  const hash = crypto.createHash('sha256').update(srcRoot).digest('hex').slice(0, 12);
  const wt = path.join(tmpRoot, `ael-ci-worktree-${hash}`);

  let wtCreated = false;
  let patchPath = '';

  const removeWorktree = () => {
    const targetLink = path.join(wt, 'target');
    try {
      if (fs.lstatSync(targetLink).isSymbolicLink()) {
        fs.unlinkSync(targetLink);
      }
    } catch {
      // ignore if absent
    }
    const rm = capture(['git', 'worktree', 'remove', '--force', wt], srcRoot);
    if (rm.exitCode !== 0) {
      fs.rmSync(wt, { recursive: true, force: true });
    }
    capture(['git', 'worktree', 'prune'], srcRoot);
  };

  const cleanup = () => {
    if (wtCreated) {
      wtCreated = false;
      removeWorktree();
    }
    if (patchPath) {
      fs.rmSync(patchPath, { force: true });
      patchPath = '';
    }
  };

  process.on('SIGINT', () => {
    cleanup();
    process.exit(130);
  });
  process.on('SIGTERM', () => {
    cleanup();
    process.exit(143);
  });

  try {
    if (fs.existsSync(wt)) {
      removeWorktree();
    }
    capture(['git', 'worktree', 'prune'], srcRoot);

    const { base, reason } = resolveBase(srcRoot, opts.base);
    console.log(
      reason ? `==> base: ${base} (${reason})` : '==> base: none resolved; checking against HEAD',
    );

    fs.mkdirSync(targetDir, { recursive: true });
    runInherited(['git', 'worktree', 'add', '--quiet', '--detach', wt, 'HEAD'], srcRoot);
    wtCreated = true;

    console.log(`==> snapshot working tree as a throwaway commit in ${wt}`);
    patchPath = path.join(tmpRoot, `ael-ci-worktree-${hash}-${process.pid}.patch`);
    const diffRes = capture(['git', 'diff', '--binary', 'HEAD'], srcRoot);
    if (diffRes.exitCode !== 0) {
      console.error(diffRes.stderr);
      process.exit(diffRes.exitCode);
    }
    if (diffRes.stdout.length > 0) {
      fs.writeFileSync(patchPath, diffRes.stdout);
      runInherited(['git', 'apply', '--whitespace=nowarn', patchPath], wt);
    }

    const untracked = capture(['git', 'ls-files', '--others', '--exclude-standard', '-z'], srcRoot);
    for (const rel of untracked.stdout.split('\0').filter(Boolean)) {
      const dst = path.join(wt, rel);
      fs.mkdirSync(path.dirname(dst), { recursive: true });
      fs.cpSync(path.join(srcRoot, rel), dst, { recursive: true, verbatimSymlinks: true });
    }

    runInherited(['git', 'add', '-A'], wt);
    runInherited(
      [
        'git',
        '-c',
        'user.name=ael-ci-worktree',
        '-c',
        'user.email=ci-worktree@localhost',
        '-c',
        'commit.gpgsign=false',
        'commit',
        '--quiet',
        '--allow-empty',
        '--no-verify',
        '-m',
        'ci-worktree: working tree snapshot',
      ],
      wt,
    );

    fs.symlinkSync(targetDir, path.join(wt, 'target'));

    if (!fs.existsSync(path.join(wt, 'scripts', 'node_modules'))) {
      console.log('==> install scripts dependencies (frozen lockfile)');
      runInherited(['bun', 'install', '--cwd', path.join(wt, 'scripts'), '--frozen-lockfile'], wt);
    }
    if (opts.ui && !opts.specOnly && !fs.existsSync(path.join(wt, 'ui', 'node_modules'))) {
      console.log('==> install ui dependencies (frozen lockfile)');
      runInherited(['bun', 'install', '--cwd', path.join(wt, 'ui'), '--frozen-lockfile'], wt);
    }
    if (opts.specOnly) {
      console.log('==> build ael binary');
      runInherited(['cargo', 'build', '--bin', 'ael'], wt, { CARGO_TARGET_DIR: targetDir });
    }

    const childArgs = ['bun', 'run', path.join(wt, 'scripts', 'gate.ts')];
    if (!opts.ui) {
      childArgs.push('--no-ui');
    }
    if (!opts.e2e) {
      childArgs.push('--no-e2e');
    }
    if (opts.specOnly) {
      childArgs.push('--spec-only');
    }
    console.log(`==> ${childArgs.join(' ')}`);
    const child = Bun.spawnSync(childArgs, {
      cwd: wt,
      env: {
        ...process.env,
        AEL_NO_DAEMON: '1',
        CARGO_TARGET_DIR: targetDir,
        AEL_BASE: base,
      },
      stdout: 'inherit',
      stderr: 'inherit',
      stdin: 'inherit',
    });
    cleanup();
    process.exit(child.exitCode ?? 1);
  } finally {
    cleanup();
  }
}

function runCi(root: string, opts: CiOptions): void {
  if (!opts.specOnly) {
    console.log('==> cargo fmt --check');
    runInherited(['cargo', 'fmt', '--all', '--', '--check'], root);

    console.log('==> cargo clippy');
    runInherited(['cargo', 'clippy', '--workspace', '--all-targets', '--', '-D', 'warnings'], root);

    console.log('==> cargo doc');
    runInherited(['cargo', 'doc', '--workspace', '--no-deps'], root, {
      RUSTDOCFLAGS: '-D warnings',
    });

    console.log('==> rust test suite');
    if (Bun.which('cargo-nextest')) {
      runInherited(['cargo', 'nextest', 'run', '--workspace', '--profile', 'ci'], root);
    } else {
      runInherited(['cargo', 'test', '--workspace'], root);
    }

    console.log('==> scripts typecheck, lint & tests');
    runInherited(['bun', 'run', '--cwd', 'scripts', 'typecheck'], root);
    runInherited(['bun', 'run', '--cwd', 'scripts', 'lint'], root);
    runInherited(['bun', 'run', '--cwd', 'scripts', 'test'], root);

    const debugBin = path.join(root, 'target', 'debug', 'ael');
    if (!fs.existsSync(debugBin)) {
      console.log('==> build ael binary');
      runInherited(['cargo', 'build', '--bin', 'ael'], root);
    }

    console.log('==> Pi extension against the AEL binary');
    runInherited(['node', 'npm/scripts/pi-extension.test.mjs'], root, { AEL_BIN: debugBin });
  }

  const aelBin = opts.specOnly
    ? process.env.AEL_BIN || path.join(root, 'target', 'debug', 'ael')
    : path.join(root, 'target', 'debug', 'ael');

  const { base, reason } = resolveBase(root, opts.base);
  if (reason) {
    console.log(`==> base: ${base} (${reason})`);
  } else {
    console.log(
      '==> semantic diff skipped: AEL_BASE unset and no upstream/main, origin/main, or main resolves; checking against HEAD',
    );
  }

  const baseOid = capture(['git', 'rev-parse', `${base}^{commit}`], root).stdout.trim();
  const headOid = capture(['git', 'rev-parse', 'HEAD^{commit}'], root).stdout.trim();

  let diffExit = 0;
  const artifact = process.env.AEL_DIFF_OUT;
  if (artifact || baseOid !== headOid) {
    console.log(`==> semantic & pin diff (${base}..HEAD)`);
    const projection = path.join(os.tmpdir(), `ael-review-${crypto.randomUUID()}.md`);
    const { stdout, stderr, exitCode } = capture(
      [
        aelBin,
        'diff',
        '--base',
        base,
        'HEAD',
        '--fail-on=breaking',
        '--pr-comment-out',
        projection,
      ],
      root,
    );
    diffExit = exitCode;
    const diffOut = stdout.trimEnd();
    if (diffOut) {
      console.log(diffOut);
    }
    if (stderr.trim()) {
      console.error(stderr.trimEnd());
    }

    const body = fs.existsSync(projection) ? fs.readFileSync(projection, 'utf8') : undefined;
    if (body !== undefined) {
      fs.unlinkSync(projection);
    }
    const result = diffArtifact(exitCode, body, stderr.trim() || diffOut);
    if (artifact) {
      fs.mkdirSync(path.dirname(artifact), { recursive: true });
      fs.writeFileSync(artifact, JSON.stringify(result));
    }
    if (result.status === 'review') {
      console.log('::warning::AEL diff requires review');
    }
    if (process.env.GITHUB_STEP_SUMMARY && diffOut) {
      fs.appendFileSync(process.env.GITHUB_STEP_SUMMARY, `${diffOut}\n`);
    }
  }

  console.log(`==> self-spec check & pin verification (base: ${base})`);
  // `--allow-spec-edit` accepts a pull request's `.ael/` change. Code owners review those changes separately.
  runInherited([aelBin, 'check', '--allow-spec-edit', '--strict', '--base', base], root);

  if (diffExit !== 0 && process.env.AEL_DIFF_NONFATAL !== '1') {
    process.exit(diffExit);
  }
  if (opts.specOnly || !opts.ui) {
    return;
  }

  console.log('==> ui typecheck, lint & live-engine tests');
  runInherited(['bun', 'run', '--cwd', 'ui', 'typecheck'], root);
  runInherited(['bun', 'run', '--cwd', 'ui', 'lint'], root);
  runInherited(['bun', 'run', '--cwd', 'ui', 'test:discovery'], root);
  runInherited(['bun', 'run', '--cwd', 'ui', 'check:dead'], root, { AEL_BIN: aelBin });
  runInherited(['bun', 'run', '--cwd', 'ui', 'test:unit'], root, {
    AEL_LIVE_CAPTURES: undefined,
    AEL_BIN: '/absent',
  });
  runInherited(
    ['bun', 'run', '--cwd', 'ui', 'test', '--', '--project', 'live', '--project', 'wasi'],
    root,
  );
  runInherited(['bun', 'run', '--cwd', 'ui', 'test:browser'], root);

  if (opts.e2e) {
    console.log('==> ui playwright e2e');
    runInherited(['bun', 'run', '--cwd', 'ui', 'e2e'], root);
  }
}

if (import.meta.main) {
  const program = new Command()
    .name('ci')
    .description('Run the Rust, script, AEL and browser checks')
    .option('--no-ui', 'Skip the UI and browser checks')
    .option('--no-e2e', 'Skip the Playwright e2e suite while iterating')
    .option('--spec-only', 'Run only the spec, pin, and semantic-diff checks', false)
    .option(
      '--worktree',
      'Snapshot uncommitted changes into a throwaway commit in a detached worktree',
      false,
    )
    .option(
      '--base <rev>',
      'Base revision for the semantic diff (default: AEL_BASE or merge-base with main)',
    )
    .parse(process.argv);

  const opts = program.opts<CiOptions>();
  const root = process.env.AEL_GATE_ROOT || path.resolve(import.meta.dir, '..');

  if (opts.worktree) {
    runInWorktree(root, opts);
  } else {
    runCi(root, opts);
  }
}
