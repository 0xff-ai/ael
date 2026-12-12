import { chmod, copyFile, mkdir, readFile, stat, writeFile } from 'node:fs/promises';
import { join } from 'node:path';
import { parseArgs } from 'node:util';

// Each target artifact is unpacked as <binaries-dir>/<rust-target>/ael.
const platforms = [
  ['darwin-arm64', 'aarch64-apple-darwin', 'darwin', 'arm64'],
  ['darwin-x64', 'x86_64-apple-darwin', 'darwin', 'x64'],
  ['linux-x64-gnu', 'x86_64-unknown-linux-gnu', 'linux', 'x64', 'glibc'],
  ['linux-arm64-gnu', 'aarch64-unknown-linux-gnu', 'linux', 'arm64', 'glibc'],
];

const { values: { version, 'binaries-dir': binariesDir } } = parseArgs({
  options: { version: { type: 'string' }, 'binaries-dir': { type: 'string' } },
});
const numeric = '(?:0|[1-9]\\d*)';
const identifier = `(?:${numeric}|\\d*[a-zA-Z-][0-9a-zA-Z-]*)`;
const semver = new RegExp(
  `^${numeric}\\.${numeric}\\.${numeric}(?:-${identifier}(?:\\.${identifier})*)?(?:\\+[0-9a-zA-Z-]+(?:\\.[0-9a-zA-Z-]+)*)?$`,
);
if (!binariesDir || !semver.test(version ?? '')) {
  console.error('Usage: node npm/scripts/stage-packages.mjs --version <semver> --binaries-dir <dir>');
  process.exit(1);
}

const wrapperDir = new URL('../ael/', import.meta.url);
const wrapper = JSON.parse(await readFile(new URL('package.json', wrapperDir), 'utf8'));
// Repo-root docs shipped in every staged package so npm renders README and exposes the license.
const repoRoot = new URL('../../', import.meta.url);
const sharedFiles = ['README.md', 'LICENSE'];
const rawAssetsBase = `https://raw.githubusercontent.com/0xff-ai/ael/v${version}/assets/`;
const readme = (await readFile(new URL('README.md', repoRoot), 'utf8'))
  .replaceAll(/(src(?:set)?=")assets\//g, `$1${rawAssetsBase}`)
  .replaceAll('(LICENSE)', `(https://github.com/0xff-ai/ael/blob/v${version}/LICENSE)`);
const output = join('dist', 'npm');
const optionalDependencies = {};
const binaries = platforms.map(([, target]) => join(binariesDir, target, 'ael'));
for (const binary of binaries) {
  if (!(await stat(binary)).isFile()) throw new Error(`Expected a binary file at ${binary}`);
}

async function stage(dir, manifest, filename, source) {
  const packageDir = join(output, dir);
  await mkdir(join(packageDir, 'bin'), { recursive: true });
  const binary = join(packageDir, 'bin', filename);
  await copyFile(source, binary);
  await chmod(binary, 0o755);
  await writeFile(join(packageDir, 'README.md'), readme);
  await copyFile(new URL('LICENSE', repoRoot), join(packageDir, 'LICENSE'));
  await writeFile(join(packageDir, 'package.json'), `${JSON.stringify(manifest, null, 2)}\n`);
}

for (const [platform, target, os, cpu, libc] of platforms) {
  const dir = `ael-${platform}`;
  const name = `@0xff-ai/${dir}`;
  optionalDependencies[name] = version;
  await stage(dir, {
    name,
    version,
    description: `AEL binary for ${target}`,
    license: wrapper.license,
    repository: wrapper.repository,
    os: [os],
    cpu: [cpu],
    ...(libc && { libc: [libc] }),
    files: ['bin', ...sharedFiles],
  }, 'ael', join(binariesDir, target, 'ael'));
}
await stage('ael', { ...wrapper, version, optionalDependencies }, 'ael.js',
  new URL(wrapper.bin.ael, wrapperDir));

// The pi extension is its own package, loaded by `pi install npm:@0xff-ai/ael-pi`, and runs the
// `ael` binary from PATH. It takes the release version, like the wrapper.
const piDir = new URL('../ael-pi/', import.meta.url);
const piPackage = JSON.parse(await readFile(new URL('package.json', piDir), 'utf8'));
await mkdir(join(output, 'ael-pi'), { recursive: true });
await copyFile(new URL('ael.ts', piDir), join(output, 'ael-pi', 'ael.ts'));
await copyFile(new URL('README.md', piDir), join(output, 'ael-pi', 'README.md'));
await copyFile(new URL('LICENSE', repoRoot), join(output, 'ael-pi', 'LICENSE'));
await writeFile(join(output, 'ael-pi', 'package.json'),
  `${JSON.stringify({ ...piPackage, version }, null, 2)}\n`);
