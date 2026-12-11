// Runs the pi extension (npm/ael/pi/ael.ts) against the real `ael` binary in $AEL_BIN, on a
// committed fixture repository in a temp folder. Only pi itself is a stub: `on`, `exec` and the
// context. Run: AEL_BIN=target/debug/ael node npm/scripts/pi-extension.test.mjs
import assert from 'node:assert/strict';
import { execFile, execFileSync } from 'node:child_process';
import { chmodSync, existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join, resolve } from 'node:path';
import { after, test } from 'node:test';

import { createAelExtension } from '../ael/pi/ael.ts';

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
const exec = (timeoutCapMs) => (command, args, options) => {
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
function load({ install = { bin, base: null }, session, cwd = repo, timeoutCapMs = Infinity, signal } = {}) {
  const handlers = new Map();
  const notices = [];
  createAelExtension(install)({ on: (name, handler) => handlers.set(name, handler), exec: exec(timeoutCapMs) });
  const ctx = {
    cwd,
    hasUI: true,
    signal,
    ui: { notify: (message, level) => notices.push({ message, level }) },
    sessionManager: { getSessionId: () => session },
  };
  const fire = (name, event) => handlers.get(name)?.({ type: name, ...event }, ctx);
  return { fire, notices };
}

function runStart(pi) {
  const event = { messageType: 'user', prompt: 'go', systemPrompt: '', systemPromptOptions: { sections: {} } };
  return pi.fire('before_agent_start', event).then(() => event.systemPromptOptions.sections);
}

const result = (toolName, toolCallId, extra = {}) =>
  ({ toolName, toolCallId, input: {}, content: [{ type: 'text', text: 'tool output' }], isError: false, ...extra });

// As in pi: the run ends on an assistant message, so only an added entry makes it continuable.
const settle = { entries: [], continue: false, outcome: 'completed', context: { canContinue: false } };

function lastText(response) {
  assert.ok(response?.content, 'expected AEL text in the tool result');
  assert.deepEqual(response.content[0], { type: 'text', text: 'tool output' });
  return response.content.at(-1).text;
}

async function session(name) {
  const pi = load({ session: name });
  await pi.fire('session_start', { reason: 'startup' });
  return pi;
}

test('each run start puts the system map in a system prompt section', async () => {
  write(repo, CALLER, CLEAN);
  const pi = await session('map');
  const sections = await runStart(pi);
  assert.match(sections.ael_system_map, /# System map/);
  assert.deepEqual(pi.notices, []);
});

test('a write that adds a forbidden import gets the error in its tool result', async () => {
  write(repo, CALLER, CLEAN);
  const pi = await session('write');
  assert.equal(await pi.fire('tool_result', result('write', 'w1')), undefined);
  write(repo, CALLER, FORBIDDEN);
  const text = lastText(await pi.fire('tool_result', result('write', 'w2')));
  assert.match(text, /^ael check: 1 new error\./);
  assert.match(text, /arch\/forbidden-dep/);
  assert.equal(await pi.fire('tool_result', result('read', 'r1')), undefined, 'a read runs no check');

  write(repo, CALLER, CLEAN);
  assert.match(lastText(await pi.fire('tool_result', result('edit', 'e1'))), /resolved arch\/forbidden-dep/);
});

test('a codemode script gets one check in its own result, not in its nested calls', async () => {
  write(repo, CALLER, CLEAN);
  const pi = await session('codemode');
  write(repo, CALLER, FORBIDDEN);
  const nested = { parentToolCallId: 'script' };
  assert.equal(await pi.fire('tool_result', result('edit', 'script/1', nested)), undefined);
  assert.equal(await pi.fire('tool_result', result('bash', 'script/2', nested)), undefined);
  assert.match(lastText(await pi.fire('tool_result', result('codemode', 'script'))), /arch\/forbidden-dep/);
});

test('a call two levels down marks its top-level caller', async () => {
  write(repo, CALLER, CLEAN);
  const pi = await session('nested-twice');
  write(repo, CALLER, FORBIDDEN);
  assert.equal(await pi.fire('tool_result', result('edit', 'outer/1/1', { parentToolCallId: 'outer/1' })), undefined);
  assert.equal(await pi.fire('tool_result', result('subagent', 'outer/1', { parentToolCallId: 'outer' })), undefined);
  assert.match(lastText(await pi.fire('tool_result', result('codemode', 'outer'))), /arch\/forbidden-dep/);
  write(repo, CALLER, CLEAN);
});

test('parallel edits report a new error once', async () => {
  write(repo, CALLER, CLEAN);
  const pi = await session('parallel');
  write(repo, CALLER, FORBIDDEN);
  const responses = await Promise.all(['p1', 'p2', 'p3'].map((id) => pi.fire('tool_result', result('edit', id))));
  assert.equal(responses.filter((response) => response !== undefined).length, 1, 'the session lock serializes them');
  write(repo, CALLER, CLEAN);
});

test('the feedback keeps a structured tool result', async () => {
  write(repo, CALLER, FORBIDDEN);
  const pi = await session('structured');
  const structuredContent = { files: ['src/caller/index.ts'] };
  const response = await pi.fire('tool_result', result('edit', 's1', { structuredContent }));
  assert.match(lastText(response), /arch\/forbidden-dep/);
  assert.deepEqual(response.structuredContent, structuredContent);
  write(repo, CALLER, CLEAN);
});

test('a failed edit, write or bash still runs a check', async () => {
  write(repo, CALLER, FORBIDDEN);
  for (const tool of ['edit', 'write', 'bash']) {
    const pi = await session(`failed-${tool}`);
    const response = await pi.fire('tool_result', result(tool, 'c1', { isError: true }));
    assert.match(lastText(response), /arch\/forbidden-dep/, tool);
  }
  write(repo, CALLER, CLEAN);
});

test('open errors continue the run once, then only notify until the next run', async () => {
  write(repo, CALLER, FORBIDDEN);
  const pi = await session('stop');
  await runStart(pi);
  const blocked = await pi.fire('agent_before_settle', settle);
  assert.equal(blocked.continue, true);
  assert.equal(blocked.entries.length, 1);
  assert.equal(blocked.entries[0].type, 'custom_message');
  assert.equal(blocked.entries[0].display, true);
  assert.match(blocked.entries[0].content, /^ael check: 1 error remains\./);

  assert.equal(await pi.fire('agent_before_settle', settle), undefined);
  assert.equal(pi.notices.length, 1);
  assert.match(pi.notices[0].message, /not blocking again/);

  await runStart(pi);
  assert.equal((await pi.fire('agent_before_settle', settle)).continue, true, 'a new run blocks again');
  assert.equal(await pi.fire('agent_before_settle', { ...settle, outcome: 'error' }), undefined);
  write(repo, CALLER, CLEAN);
});

test('a hook that cannot run fails open with one warning', async () => {
  const pi = load({ install: { bin: join(scratch, 'missing-ael'), base: null }, session: 'broken' });
  await pi.fire('session_start', { reason: 'startup' });
  assert.equal((await runStart(pi)).ael_system_map, undefined);
  assert.equal(await pi.fire('tool_result', result('write', 'w1')), undefined);
  assert.equal(await pi.fire('agent_before_settle', settle), undefined);
  assert.equal(pi.notices.length, 1);
  assert.equal(pi.notices[0].level, 'warning');
  assert.ok(
    pi.notices[0].message.startsWith(`AEL: \`${join(scratch, 'missing-ael')} hook pi session-start\` exited 1:`),
    pi.notices[0].message,
  );
});

/** A stand-in for `ael` that runs `body` as a shell script. */
function fakeAel(name, body) {
  const path = join(scratch, name);
  writeFileSync(path, `#!/bin/sh\n${body}\n`);
  chmodSync(path, 0o755);
  return { bin: path, base: null };
}

test('a hook that prints invalid output fails open with one warning', async () => {
  const pi = load({ install: fakeAel('garbled-ael', "echo 'not json'"), session: 'garbled' });
  await pi.fire('session_start', { reason: 'startup' });
  assert.equal((await runStart(pi)).ael_system_map, undefined);
  assert.equal(await pi.fire('tool_result', result('write', 'w1')), undefined);
  assert.equal(pi.notices.length, 1);
  assert.match(pi.notices[0].message, /^AEL: unexpected `ael hook pi` output: not json/);
});

test('a hook that does not finish in time fails open with one warning', async () => {
  const pi = load({ install: fakeAel('slow-ael', 'exec sleep 5'), session: 'slow', timeoutCapMs: 200 });
  await pi.fire('session_start', { reason: 'startup' });
  assert.equal(await pi.fire('tool_result', result('write', 'w1')), undefined);
  assert.equal(await pi.fire('agent_before_settle', settle), undefined);
  assert.equal(pi.notices.length, 1);
  assert.match(pi.notices[0].message, /hook pi post-tool-use` did not finish$/);
});

test('the warning comes back after a hook succeeds again', async () => {
  write(repo, CALLER, CLEAN);
  const healthy = join(scratch, 'healthy');
  const flaky = fakeAel('flaky-ael', `[ -e '${healthy}' ] && exec '${bin}' "$@"\necho broken >&2; exit 3`);
  const pi = load({ install: flaky, session: 'flaky' });
  await pi.fire('session_start', { reason: 'startup' });
  await runStart(pi);
  await runStart(pi);
  assert.equal(pi.notices.length, 1, 'one warning while the hook stays broken');

  writeFileSync(healthy, '');
  assert.match((await runStart(pi)).ael_system_map, /# System map/);
  rmSync(healthy);
  assert.ok(!existsSync(healthy));
  await runStart(pi);
  assert.equal(pi.notices.length, 2, 'a new failure after a success warns again');
  assert.match(pi.notices[1].message, /exited 3: broken$/);
});

test('an aborted check shows no warning', async () => {
  const abort = new AbortController();
  const pi = load({ install: fakeAel('stuck-ael', 'exec sleep 5'), session: 'aborted', signal: abort.signal });
  await pi.fire('session_start', { reason: 'startup' });
  const pending = pi.fire('tool_result', result('edit', 'e1'));
  setTimeout(() => abort.abort(), 100);
  assert.equal(await pending, undefined);
  assert.deepEqual(pi.notices, []);
});

test('a second instance in the same session stays silent until the first one shuts down', async () => {
  write(repo, CALLER, FORBIDDEN);
  const first = await session('twice');
  const second = await session('twice');
  assert.match(lastText(await first.fire('tool_result', result('write', 'w1'))), /arch\/forbidden-dep/);
  assert.equal(await second.fire('tool_result', result('write', 'w2')), undefined);
  assert.equal((await runStart(second)).ael_system_map, undefined);

  await first.fire('session_shutdown', { reason: 'reload' });
  await second.fire('session_start', { reason: 'reload' });
  assert.match((await runStart(second)).ael_system_map, /# System map/);
  write(repo, CALLER, CLEAN);
});

test('a repository without a committed spec gets nothing', async () => {
  const plain = repository('plain', { spec: false });
  const pi = load({ session: 'plain', cwd: plain });
  await pi.fire('session_start', { reason: 'startup' });
  assert.equal((await runStart(pi)).ael_system_map, undefined);
  write(plain, CALLER, FORBIDDEN);
  assert.equal(await pi.fire('tool_result', result('write', 'w1')), undefined);
  assert.equal(await pi.fire('agent_before_settle', settle), undefined);
  assert.deepEqual(pi.notices, []);
});

test('the npm package entry loads and registers the hooks', async () => {
  const { default: entry } = await import('../ael/pi/package.ts');
  const events = [];
  entry({ on: (name) => events.push(name), exec: exec(Infinity) });
  for (const name of ['session_start', 'before_agent_start', 'tool_result', 'agent_before_settle']) {
    assert.ok(events.includes(name), `${name}: ${events}`);
  }
});

test('release staging ships the pi extension in @0xff-ai/ael', () => {
  const work = join(scratch, 'staging');
  const binaries = join(work, 'binaries');
  for (const target of ['aarch64-apple-darwin', 'x86_64-apple-darwin', 'x86_64-unknown-linux-gnu', 'aarch64-unknown-linux-gnu']) {
    write(binaries, `${target}/ael`, '#!/bin/sh\n');
  }
  const stage = join(dirname(new URL(import.meta.url).pathname), 'stage-packages.mjs');
  execFileSync(process.execPath, [stage, '--version', '1.2.3', '--binaries-dir', binaries], { cwd: work });
  const wrapper = join(work, 'dist', 'npm', 'ael');
  const manifest = JSON.parse(readFileSync(join(wrapper, 'package.json'), 'utf8'));
  assert.ok(manifest.files.includes('pi'), `files: ${manifest.files}`);
  for (const entry of manifest.pi.extensions) {
    assert.ok(existsSync(join(wrapper, entry)), `pi.extensions entry ${entry} is not staged`);
  }
  assert.ok(existsSync(join(wrapper, 'pi', 'ael.ts')), 'package.ts imports ./ael.ts');
});
