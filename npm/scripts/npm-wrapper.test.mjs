import assert from 'node:assert/strict';
import { execFileSync, spawn, spawnSync } from 'node:child_process';
import {
  chmodSync,
  existsSync,
  mkdirSync,
  mkdtempSync,
  readFileSync,
  renameSync,
  rmSync,
  statSync,
  writeFileSync,
} from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { rewriteReadme } from './stage-packages.mjs';

const root = mkdtempSync(join(tmpdir(), 'ael-npm-'));
const binaries = join(root, 'binaries');
const env = { ...process.env, AEL_NO_DAEMON: '1' };
const platforms = [
  ['aarch64-apple-darwin', 'darwin-arm64', 'darwin', 'arm64'],
  ['x86_64-apple-darwin', 'darwin-x64', 'darwin', 'x64'],
  ['x86_64-unknown-linux-gnu', 'linux-x64-gnu', 'linux', 'x64', 'glibc'],
  ['aarch64-unknown-linux-gnu', 'linux-arm64-gnu', 'linux', 'arm64', 'glibc'],
  ['x86_64-pc-windows-msvc', 'win32-x64', 'win32', 'x64'],
];
const binaryName = (os) => (os === 'win32' ? 'ael.exe' : 'ael');

const delay = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

async function waitForPid(path) {
  for (let attempt = 0; attempt < 200; attempt++) {
    if (existsSync(path)) {
      const pid = Number(readFileSync(path, 'utf8').trim());
      if (Number.isInteger(pid) && pid > 0) {
        return pid;
      }
    }
    await delay(25);
  }
  throw new Error(`timed out waiting for ${path}`);
}

function isAlive(pid) {
  try {
    process.kill(pid, 0);
    return true;
  } catch {
    return false;
  }
}

try {
  for (const [target, platform, os] of platforms) {
    mkdirSync(join(binaries, target), { recursive: true });
    writeFileSync(
      join(binaries, target, binaryName(os)),
      `#!/bin/sh
printf '%s:%s\\n' '${platform}' "$1"
exit "$2"
`,
    );
  }
  const stage = fileURLToPath(new URL('./stage-packages.mjs', import.meta.url));
  const args = [stage, '--version', '2.3.4', '--binaries-dir', binaries];
  execFileSync(process.execPath, args, { cwd: root, env });

  const scope = join(root, 'node_modules', '@0xff-ai');
  mkdirSync(join(root, 'node_modules'));
  renameSync(join(root, 'dist', 'npm'), scope);
  const manifest = (name) => JSON.parse(readFileSync(join(scope, name, 'package.json')));
  const wrapper = manifest('ael');
  assert.equal(wrapper.name, '@0xff-ai/ael');
  assert.equal(wrapper.version, '2.3.4');
  assert.deepEqual(wrapper.bin, { ael: 'bin/ael.js' });
  assert.equal(wrapper.scripts?.postinstall, undefined);
  assert.equal(Object.keys(wrapper.optionalDependencies).length, platforms.length);
  for (const [, platform, os, cpu, libc] of platforms) {
    const pkg = manifest(`ael-${platform}`);
    assert.equal(pkg.name, `@0xff-ai/ael-${platform}`);
    assert.equal(pkg.version, '2.3.4');
    assert.equal(wrapper.optionalDependencies[pkg.name], pkg.version);
    assert.deepEqual(pkg.os, [os]);
    assert.deepEqual(pkg.cpu, [cpu]);
    assert.deepEqual(pkg.libc, libc ? [libc] : undefined);
  }

  // (a) Every staged package ships README and LICENSE and lists them for publishing.
  const staged = ['ael', 'pi-ael', ...platforms.map(([, platform]) => `ael-${platform}`)];
  for (const name of staged) {
    for (const file of ['README.md', 'LICENSE']) {
      assert.ok(statSync(join(scope, name, file)).isFile(), `${name} is missing ${file}`);
      assert.ok(manifest(name).files.includes(file), `${name}/package.json files omits ${file}`);
    }
  }
  const piExtension = manifest('pi-ael');
  assert.equal(piExtension.name, '@0xff-ai/pi-ael');
  assert.equal(piExtension.version, '2.3.4');
  assert.equal(piExtension.peerDependencies?.['@earendil-works/pi-coding-agent'], '*');
  assert.ok(statSync(join(scope, 'pi-ael', 'ael.ts')).isFile(), 'pi-ael is missing ael.ts');
  assert.ok(piExtension.files.includes('ael.ts'), 'pi-ael/package.json files omits ael.ts');
  assert.deepEqual(piExtension.pi?.extensions, ['./ael.ts']);
  assert.equal(manifest('ael').homepage, 'https://ael.sh');
  const stagedReadme = readFileSync(join(scope, 'ael', 'README.md'), 'utf8');
  assert.ok(
    stagedReadme.includes(
      'https://raw.githubusercontent.com/0xff-ai/ael/v2.3.4/assets/og-light.png',
    ),
    'staged README should rewrite relative asset URLs to tag-pinned GitHub raw URLs',
  );
  assert.doesNotMatch(stagedReadme, /src(?:set)?="assets\//);
  // npm has no repository to resolve relative links against.
  assert.deepEqual(stagedReadme.match(/\]\((?!https?:|#|mailto:)[^)]+\)/g), null);
  assert.deepEqual(stagedReadme.match(/href="(?!https?:|#|mailto:)[^"]+"/g), null);
  assert.ok(
    stagedReadme.includes('https://github.com/0xff-ai/ael/blob/v2.3.4/EVOLUTION.md'),
    'staged README should rewrite relative Markdown links to tag-pinned GitHub blob URLs',
  );
  assert.ok(
    stagedReadme.includes('https://github.com/0xff-ai/ael/blob/v2.3.4/LICENSE'),
    'staged README should rewrite LICENSE link to tag-pinned GitHub blob URL',
  );

  // Fixture check: any new relative Markdown link or HTML href is rewritten automatically,
  // while absolute URLs, fragments, and mailto: stay intact.
  const fixture = [
    '[Guide](docs/NEW_GUIDE.md#intro)',
    '[DotRel](./CONTRIBUTING.md)',
    '[Abs](https://ael.sh)',
    '[Http](http://example.com)',
    '[Frag](#section)',
    '[Mail](mailto:hi@example.com)',
    '<a href="docs/API.md#top">API</a>',
    '<a href="./SECURITY.md">Security</a>',
    '<a href="https://ael.sh/docs">Docs</a>',
    '<a href="#top">Top</a>',
    '<a href="mailto:hi@example.com">Mail</a>',
    '<a href="assets/diagram.png">Asset</a>',
    '<img src="assets/og.png" srcset="assets/og-dark.png">',
    '<img src="./assets/og-rel.png">',
    '![Diagram](assets/diagram.png)',
    '[DotAsset](./assets/diagram.png)',
  ].join('\n');
  const rewritten = rewriteReadme(fixture, '9.8.7');
  assert.equal(
    rewritten,
    [
      '[Guide](https://github.com/0xff-ai/ael/blob/v9.8.7/docs/NEW_GUIDE.md#intro)',
      '[DotRel](https://github.com/0xff-ai/ael/blob/v9.8.7/CONTRIBUTING.md)',
      '[Abs](https://ael.sh)',
      '[Http](http://example.com)',
      '[Frag](#section)',
      '[Mail](mailto:hi@example.com)',
      '<a href="https://github.com/0xff-ai/ael/blob/v9.8.7/docs/API.md#top">API</a>',
      '<a href="https://github.com/0xff-ai/ael/blob/v9.8.7/SECURITY.md">Security</a>',
      '<a href="https://ael.sh/docs">Docs</a>',
      '<a href="#top">Top</a>',
      '<a href="mailto:hi@example.com">Mail</a>',
      '<a href="https://raw.githubusercontent.com/0xff-ai/ael/v9.8.7/assets/diagram.png">Asset</a>',
      '<img src="https://raw.githubusercontent.com/0xff-ai/ael/v9.8.7/assets/og.png" srcset="https://raw.githubusercontent.com/0xff-ai/ael/v9.8.7/assets/og-dark.png">',
      '<img src="https://raw.githubusercontent.com/0xff-ai/ael/v9.8.7/assets/og-rel.png">',
      '![Diagram](https://raw.githubusercontent.com/0xff-ai/ael/v9.8.7/assets/diagram.png)',
      '[DotAsset](https://raw.githubusercontent.com/0xff-ai/ael/v9.8.7/assets/diagram.png)',
    ].join('\n'),
  );

  const [, host] = platforms.find(
    ([, , os, cpu]) => os === process.platform && cpu === process.arch,
  );
  const shim = join(scope, 'ael', wrapper.bin.ael);
  for (const code of [0, 37]) {
    const run = spawnSync(process.execPath, [shim, 'argument with spaces', String(code)], {
      cwd: root,
      env,
      encoding: 'utf8',
    });
    assert.equal(run.status, code, run.stderr);
    assert.equal(run.stdout, `${host}:argument with spaces\n`);
  }

  // (b) SIGTERM to the wrapper must reach the child and terminate both, orphaning nothing.
  const pidfile = join(root, 'child.pid');
  const hostBinary = join(scope, `ael-${host}`, 'bin', 'ael');
  writeFileSync(
    hostBinary,
    `#!/bin/sh
echo $$ > '${pidfile}'
while :; do sleep 0.05; done
`,
  );
  chmodSync(hostBinary, 0o755);
  const wrapperProcess = spawn(process.execPath, [shim], { cwd: root, env, stdio: 'ignore' });
  const exited = new Promise((resolve) =>
    wrapperProcess.on('exit', (code, signal) => resolve({ code, signal })),
  );
  const childPid = await waitForPid(pidfile);
  assert.ok(isAlive(childPid), 'child should be running before SIGTERM');
  wrapperProcess.kill('SIGTERM');
  const result = await exited;
  assert.equal(
    result.signal,
    'SIGTERM',
    `wrapper should die of SIGTERM, got ${JSON.stringify(result)}`,
  );
  await delay(100);
  assert.ok(!isAlive(childPid), `wrapper SIGTERM orphaned child ${childPid}`);

  // (c) Windows x64 resolves bin/ael.exe; unsupported Windows arm64 fails cleanly.
  if (process.platform !== 'win32') {
    const preload = (os, cpu) =>
      `data:text/javascript,${encodeURIComponent(
        `Object.defineProperty(process,'platform',{value:'${os}'});Object.defineProperty(process,'arch',{value:'${cpu}'});`,
      )}`;
    const winRun = spawnSync(
      process.execPath,
      ['--import', preload('win32', 'x64'), shim, 'win-arg', '0'],
      { cwd: root, env, encoding: 'utf8' },
    );
    assert.equal(winRun.status, 0, winRun.stderr);
    assert.equal(winRun.stdout, 'win32-x64:win-arg\n');

    const winArm = spawnSync(
      process.execPath,
      ['--import', preload('win32', 'arm64'), shim, '--version'],
      { cwd: root, env, encoding: 'utf8' },
    );
    assert.equal(winArm.status, 1);
    assert.match(winArm.stderr, /unsupported platform \(win32\/arm64\)/);
  }

  rmSync(join(scope, `ael-${host}`), { recursive: true });
  const missing = spawnSync(process.execPath, [shim, '--version'], {
    cwd: root,
    env,
    encoding: 'utf8',
  });
  assert.equal(missing.status, 1);
  assert.match(missing.stderr, new RegExp(`@0xff-ai/ael-${host}`));
  console.log(
    'npm staging, docs, binary resolution, argument forwarding, exit status, and signal forwarding passed',
  );
} finally {
  rmSync(root, { recursive: true, force: true });
}
