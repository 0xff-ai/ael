// Runs the pi extension (npm/ael-pi/ael.ts) against the real `ael` binary in $AEL_BIN, on a
// committed fixture repository in a temp folder. Only pi itself is a stub: `on`, `exec` and the
// context. Run: AEL_BIN=target/debug/ael node npm/scripts/pi-extension.test.mjs
import assert from 'node:assert/strict';
import { execFile, execFileSync } from 'node:child_process';
import { chmodSync, existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { after, test } from 'node:test';

import { createAelExtension } from '../ael-pi/ael.ts';

if (!process.env.AEL_BIN) throw new Error('Set AEL_BIN to an ael binary (cargo build --bin ael).');
const bin = resolve(process.env.AEL_BIN);

const CALLER = 'src/caller/index.ts';
const CLEAN = 'export const caller = true;\n';
const FORBIDDEN = "import { legacy } from '../legacy/index';\nexport const caller = legacy;\n";
const SPEC = `import ael
import ael.impl
import ael.ref

ael.Component("caller") {
    title = "Fixture", statement = "Independent caller."
    forbids = [ael.Forbid(ref.component("legacy")) {
        per = [ref.constraint("standalone")]
        reason = "Keep the caller independent."
    }]
}
ael.Component("legacy") { title = "Fixture", statement = "Legacy services." }
ael.Constraint("standalone") {
    category = "platform"
    title = "Fixture", statement = "Use standalone services."
    scope = [ref.component("caller")]
}
impl.Bind(ref.component("caller")) { owns = [impl.glob("src/caller/**")] }
impl.Bind(ref.component("legacy")) { owns = [impl.glob("src/legacy/**")] }
`;

const scratch = mkdtempSync(join(tmpdir(), 'ael-pi-extension-'));
after(() => rmSync(scratch, { recursive: true, force: true }));

const gitEnv = {
  ...process.env,
  GIT_CONFIG_NOSYSTEM: '1',
  GIT_CONFIG_GLOBAL: '/dev/null',
  GIT_AUTHOR_NAME: 'AEL Test',
  GIT_AUTHOR_EMAIL: 'test@ael.dev',
  GIT_COMMITTER_NAME: 'AEL Test',
  GIT_COMMITTER_EMAIL: 'test@ael.dev',
};
// Hooks run in process (no daemon) and keep their session state outside the repository.
const aelEnv = { ...gitEnv, AEL_NO_DAEMON: '1', XDG_STATE_HOME: join(scratch, 'state') };
delete aelEnv.AEL_BASE;
delete aelEnv.AEL_ARCHITECT;

function write(root, rel, text) {
  mkdirSync(dirname(join(root, rel)), { recursive: true });
  writeFileSync(join(root, rel), text);
}

/** A committed fixture repository, with or without the spec the hooks need. */
function repository(name, { spec }) {
  const root = join(scratch, name);
  mkdirSync(root);
  execFileSync('git', ['init', '--quiet', root], { env: gitEnv });
  write(root, CALLER, CLEAN);
  write(root, 'src/legacy/index.ts', 'export const legacy = true;\n');
  if (spec) {
    write(root, '.ael/kcl.mod', '[package]\nname = "fixture"\nedition = "v0.13.3"\nversion = "0.1.0"\n\n'
      + '[dependencies]\nael = { path = ".gen/ael" }\npacks = { path = ".gen/packs" }\n');
    write(root, '.ael/.gitignore', '.gen/\n');
    write(root, '.ael/system.k', SPEC);
  }
  execFileSync('git', ['add', '-A'], { cwd: root, env: gitEnv });
  execFileSync('git', ['commit', '--quiet', '-m', 'fixture'], { cwd: root, env: gitEnv });
  return root;
}

const repo = repository('spec', { spec: true });

// pi.exec reports a process that cannot start as a failed run (exit 1, the error in stderr), and
// a process it killed at its timeout or on abort as `killed`. `timeoutCapMs` shortens the timeout.
const exec = (timeoutCapMs = Infinity) => (command, args, options) => {
  const timeout = Math.min(options.timeout, timeoutCapMs);
  const { signal } = options;
  return new Promise((done) => {
    execFile(command, args, { cwd: options.cwd, timeout, signal, env: aelEnv }, (error, stdout, stderr) => {
      if (error === null) done({ stdout, stderr, code: 0, killed: false, truncated: false });
      else if (typeof error.code === 'number') done({ stdout, stderr, code: error.code, killed: false, truncated: false });
      else if (error.killed || signal?.aborted) done({ stdout, stderr, code: 143, killed: true, truncated: false });
      else done({ stdout, stderr: error.message, code: 1, killed: false, truncated: false });
    });
  });
};

/** One loaded extension: its handlers, and the notices it showed. */
function load({ install = { bin }, session, cwd = repo, timeoutCapMs = Infinity } = {}) {
  const handlers = new Map();
  const notices = [];
  const handler = (name, callback) => handlers.set(name, callback);
  createAelExtension(install.bin)({ on: handler, exec: exec(timeoutCapMs) });
  const ctx = {
    cwd,
    hasUI: true,
    ui: { notify: (message, level) => notices.push({ message, level }) },
    sessionManager: { getSessionId: () => session },
  };
  const fire = (name, event) => handlers.get(name)?.({ type: name, ...event }, ctx);
  return { fire, notices };
}

async function session(name, options = {}) {
  const pi = load({ session: name, ...options });
  await pi.fire('session_start', { reason: 'startup' });
  return pi;
}

function start(pi) {
  const event = { messageType: 'user', prompt: 'go', systemPrompt: '', systemPromptOptions: { sections: {} } };
  return pi.fire('before_agent_start', event).then(() => event.systemPromptOptions.sections);
}

function finalText(response) {
  assert.ok(response?.content, 'expected AEL text in the tool result');
  assert.deepEqual(response.content[0], { type: 'text', text: 'tool output' });
  return response.content.at(-1).text;
}

const result = (toolName, toolCallId, extra = {}) =>
  ({ toolName, toolCallId, input: {}, content: [{ type: 'text', text: 'tool output' }], isError: false, ...extra });

// As in pi: the run ends on an assistant message, so only an added entry makes it continuable.
const settle = { entries: [], continue: false, outcome: 'completed', context: { canContinue: false } };

test('each run start puts the system map in a system prompt section', async () => {
  write(repo, CALLER, CLEAN);
  const pi = await session('map');
  assert.match(await start(pi).then((sections) => sections.ael_system_map), /# System map/);
  assert.deepEqual(pi.notices, []);
});

test('a write that adds a forbidden import gets the error in its tool result', async () => {
  write(repo, CALLER, CLEAN);
  const pi = await session('write');
  assert.equal(await pi.fire('tool_result', result('write', 'w1')), undefined);
  write(repo, CALLER, FORBIDDEN);
  const text = finalText(await pi.fire('tool_result', result('write', 'w2')));
  assert.match(text, /^ael check: 1 new error\./);
  assert.match(text, /arch\/forbidden-dep/);
  assert.equal(await pi.fire('tool_result', result('read', 'r1')), undefined, 'a read runs no check');

  write(repo, CALLER, CLEAN);
  assert.match(finalText(await pi.fire('tool_result', result('edit', 'e1'))), /resolved arch\/forbidden-dep/);
});

test('a codemode script gets one check in its own result, not in its nested calls', async () => {
  write(repo, CALLER, CLEAN);
  const pi = await session('codemode');
  write(repo, CALLER, FORBIDDEN);
  const nested = { parentToolCallId: 'script' };
  assert.equal(await pi.fire('tool_result', result('edit', 'script/1', nested)), undefined);
  assert.match(finalText(await pi.fire('tool_result', result('codemode', 'script'))), /arch\/forbidden-dep/);
  write(repo, CALLER, CLEAN);
});

test('open errors continue the run once, then only notify until the next run', async () => {
  write(repo, CALLER, FORBIDDEN);
  const pi = await session('stop');
  await start(pi);
  const blocked = await pi.fire('agent_before_settle', settle);
  assert.equal(blocked.continue, true);
  assert.equal(blocked.entries.at(-1).type, 'custom_message');
  assert.match(blocked.entries.at(-1).content, /^ael check: 1 error remains\./);

  assert.equal(await pi.fire('agent_before_settle', settle), undefined);
  assert.equal(pi.notices.length, 1);
  assert.match(pi.notices[0].message, /not blocking again/);

  await start(pi);
  assert.equal((await pi.fire('agent_before_settle', settle)).continue, true, 'a new run blocks again');
  write(repo, CALLER, CLEAN);
});

test('a hook that cannot run fails open with one warning, and again after it recovers', async () => {
  const missing = load({ install: { bin: join(scratch, 'missing-ael') }, session: 'broken' });
  await missing.fire('session_start', { reason: 'startup' });
  assert.equal((await start(missing)).ael_system_map, undefined);
  assert.equal(await missing.fire('tool_result', result('write', 'w1')), undefined);
  assert.equal(await missing.fire('agent_before_settle', settle), undefined);
  assert.equal(missing.notices.length, 1);
  assert.equal(missing.notices[0].level, 'warning');

  write(repo, CALLER, CLEAN);
  const healthy = join(scratch, 'healthy');
  const flaky = join(scratch, 'flaky-ael');
  writeFileSync(flaky, `#!/bin/sh\n[ -e '${healthy}' ] && exec '${bin}' "$@"\necho broken >&2; exit 3\n`);
  chmodSync(flaky, 0o755);
  const recovering = await session('flaky', { install: { bin: flaky } });
  await start(recovering);
  assert.equal(recovering.notices.length, 1, 'one warning while the hook stays broken');
  writeFileSync(healthy, '');
  assert.match((await start(recovering)).ael_system_map, /# System map/);
  rmSync(healthy);
  await start(recovering);
  assert.equal(recovering.notices.length, 2, 'a new failure after a success warns again');
  assert.match(recovering.notices[1].message, /exited 3: broken$/);
});

test('a hook that does not finish in time fails open', async () => {
  const slow = join(scratch, 'slow-ael');
  writeFileSync(slow, '#!/bin/sh\nexec sleep 5\n');
  chmodSync(slow, 0o755);
  const pi = await session('slow', { install: { bin: slow }, timeoutCapMs: 200 });
  assert.equal(await pi.fire('tool_result', result('edit', 'e1')), undefined);
  assert.equal(pi.notices.length, 1);
  assert.match(pi.notices[0].message, /hook pi post-tool-use` did not finish$/);
});

test('a second instance in the same session stays silent until the first one shuts down', async () => {
  write(repo, CALLER, FORBIDDEN);
  const first = await session('twice');
  const second = await session('twice');
  assert.match(finalText(await first.fire('tool_result', result('write', 'w1'))), /arch\/forbidden-dep/);
  assert.equal(await second.fire('tool_result', result('write', 'w2')), undefined);
  assert.equal((await start(second)).ael_system_map, undefined);

  await first.fire('session_shutdown', { reason: 'reload' });
  await second.fire('session_start', { reason: 'reload' });
  assert.match((await start(second)).ael_system_map, /# System map/);
  write(repo, CALLER, CLEAN);
});

test('a repository without a committed spec gets nothing', async () => {
  const plain = repository('plain', { spec: false });
  const pi = await session('plain', { cwd: plain });
  assert.equal((await start(pi)).ael_system_map, undefined);
  write(plain, CALLER, FORBIDDEN);
  assert.equal(await pi.fire('tool_result', result('write', 'w1')), undefined);
  assert.equal(await pi.fire('agent_before_settle', settle), undefined);
  assert.deepEqual(pi.notices, []);
});

test('release staging ships the extension as its own package', () => {
  const work = join(scratch, 'staging');
  const binaries = join(work, 'binaries');
  for (const target of ['aarch64-apple-darwin', 'x86_64-apple-darwin', 'x86_64-unknown-linux-gnu', 'aarch64-unknown-linux-gnu']) {
    write(binaries, `${target}/ael`, '#!/bin/sh\n');
  }
  const stage = fileURLToPath(new URL('./stage-packages.mjs', import.meta.url));
  execFileSync(process.execPath, [stage, '--version', '1.2.3', '--binaries-dir', binaries], { cwd: work });
  const dir = join(work, 'dist', 'npm', 'ael-pi');
  const manifest = JSON.parse(readFileSync(join(dir, 'package.json'), 'utf8'));
  assert.equal(manifest.name, '@0xff-ai/ael-pi');
  assert.equal(manifest.version, '1.2.3');
  for (const entry of manifest.pi.extensions) {
    assert.ok(existsSync(join(dir, entry)), `pi.extensions entry ${entry} is not staged`);
  }
  assert.ok(manifest.files.includes('README.md'), `files: ${manifest.files}`);
});
